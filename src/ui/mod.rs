mod components;
mod state;

use crate::core::install::Install;
use crate::core::instance::Instance;
use crate::core::settings::{THEMES, Theme};
use components::{icon_text, install_label, open_button, play_button, scale_ui};
use eframe::egui::collapsing_header::CollapsingState;
use eframe::egui::{self, Align, Layout, RichText, Ui, WidgetText};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use egui_dock::{DockArea, DockState, TabViewer};
use egui_phosphor::regular as icon;
use state::{Action, AppState, NewsFeed, Tab, default_layout};
use std::path::Path;
use std::time::Duration;

const WINDOW_TITLE: &str = "Rustic VS";
const WINDOW_SIZE: [f32; 2] = [750.0, 500.0];
const WINDOW_MIN_SIZE: [f32; 2] = [750.0, 500.0];
const TOOLBAR_FONT_SCALE: f32 = 1.2;
const TOOLBAR_SPACING_SCALE: f32 = 1.3;
const TOOLBAR_MARGIN: egui::Margin = egui::Margin::symmetric(8, 6);
const TAB_BAR_TOP_PADDING: i8 = 4;
const TAB_EXTRA_HEIGHT: f32 = 6.0;
const NEWS_DATE_FORMAT: &str = "%Y-%m-%d";
const BACKGROUND_POLL_INTERVAL: Duration = Duration::from_millis(100);

pub fn run(cwd: &Path) -> eframe::Result {
    let mut state = AppState::load(cwd);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(state.settings.ui.window_size.unwrap_or(WINDOW_SIZE))
            .with_min_inner_size(WINDOW_MIN_SIZE)
            .with_maximized(state.settings.ui.window_maximized)
            .with_title(WINDOW_TITLE),
        ..Default::default()
    };
    eframe::run_native(
        crate::NAME,
        options,
        Box::new(move |cc| {
            let mut fonts = egui::FontDefinitions::default();
            egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);

            cc.egui_ctx.set_fonts(fonts);
            egui_extras::install_image_loaders(&cc.egui_ctx);
            // keep only the GPU texture of loaded images, not the file and decoded pixels
            cc.egui_ctx
                .options_mut(|options| options.reduce_texture_memory = true);
            cc.egui_ctx.set_theme(egui_theme(&state.settings.theme));
            state.apply(Action::LoadNews);
            Ok(Box::new(RusticApp {
                layout: state.settings.ui.layout.clone(),
                state,
                markdown: CommonMarkCache::default(),
            }))
        }),
    )
}

fn egui_theme(theme: &Theme) -> egui::Theme {
    match theme {
        Theme::Light => egui::Theme::Light,
        Theme::Dark => egui::Theme::Dark,
    }
}

struct RusticApp {
    state: AppState,
    /// owned here so the tabs can borrow `state`, copied into the settings on save
    layout: DockState<Tab>,
    markdown: CommonMarkCache,
}

impl RusticApp {
    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        let save = matches!(
            action,
            Action::SetTheme(_) | Action::ResetLayout | Action::SelectInstance(_)
        );
        match action {
            Action::ResetLayout => self.layout = default_layout(),
            Action::FocusTab(tab) => {
                if let Some(path) = self.layout.find_tab(&tab)
                    && self.layout.set_active_tab(path).is_ok()
                {
                    self.layout.set_focused_node_and_surface(path.node_path());
                }
            }
            Action::SetTheme(theme) => {
                ctx.set_theme(egui_theme(&theme));
                self.state.apply(Action::SetTheme(theme));
            }
            action => self.state.apply(action),
        }
        if save {
            self.save();
        }
    }

    fn save(&mut self) {
        self.state.settings.ui.layout = self.layout.clone();
        self.state.settings.save();
    }
}

impl eframe::App for RusticApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.state.poll();
        if self.state.is_busy() {
            ui.ctx().request_repaint_after(BACKGROUND_POLL_INTERVAL);
        }
        let mut actions = Vec::new();
        egui::Panel::top("toolbar")
            .frame(egui::Frame::side_top_panel(ui.style()).inner_margin(TOOLBAR_MARGIN))
            .show(ui, |ui| toolbar(ui, &self.state, &mut actions));

        egui::Panel::bottom("status_bar").show(ui, |ui| status_bar(ui, &self.state, &mut actions));

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(ui.visuals().panel_fill))
            .show(ui, |ui| {
                DockArea::new(&mut self.layout)
                    .style(dock_style(ui.style()))
                    .show_close_buttons(false)
                    .show_leaf_close_all_buttons(false)
                    .show_leaf_collapse_buttons(false)
                    .show_inside(
                        ui,
                        &mut Tabs {
                            state: &self.state,
                            actions: &mut actions,
                            markdown: &mut self.markdown,
                        },
                    );
            });

        actions
            .into_iter()
            .for_each(|action| self.apply(ui.ctx(), action));

        // maximized state is unreliable while minimized
        let viewport = ui.input(|input| input.viewport().clone());
        if viewport.minimized != Some(true) {
            let maximized = viewport.maximized == Some(true);
            let ui_settings = &mut self.state.settings.ui;
            ui_settings.window_maximized = maximized;
            if !maximized && let Some(rect) = viewport.inner_rect {
                ui_settings.window_size = Some(rect.size().into());
            }
        }
    }

    fn on_exit(&mut self) {
        self.save();
    }
}

fn dock_style(style: &egui::Style) -> egui_dock::Style {
    let mut dock = egui_dock::Style::from_egui(style);
    dock.tab_bar.bg_fill = style.visuals.extreme_bg_color;
    dock.tab_bar.corner_radius = egui::CornerRadius::ZERO;
    dock.tab_bar.height += f32::from(TAB_BAR_TOP_PADDING) + TAB_EXTRA_HEIGHT;
    dock.tab_bar.inner_margin.top += TAB_BAR_TOP_PADDING;
    dock.tab.tab_body.bg_fill = style.visuals.panel_fill;
    dock.tab.tab_body.stroke = egui::Stroke::NONE;
    dock
}

struct Tabs<'a> {
    state: &'a AppState,
    actions: &'a mut Vec<Action>,
    markdown: &'a mut CommonMarkCache,
}

impl TabViewer for Tabs<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::unique(*tab)
    }

    fn title(&mut self, tab: &mut Tab) -> WidgetText {
        match tab {
            Tab::Instances => icon_text(
                icon::STACK,
                &format!("Instances ({})", self.state.instances.len()),
            ),
            Tab::Installs => icon_text(
                icon::CUBE,
                &format!("Installs ({})", self.state.installs.len()),
            ),
            Tab::News => icon_text(icon::NEWSPAPER, "News"),
            Tab::Settings => icon_text(icon::GEAR, "Settings"),
        }
        .into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        match tab {
            Tab::Instances => instance_list(ui, self.state, self.actions),
            Tab::Installs => install_list(ui, self.state),
            Tab::News => news(ui, self.state, self.actions, self.markdown),
            Tab::Settings => settings(ui, self.state, self.actions),
        }
    }

    fn is_closeable(&self, _tab: &Tab) -> bool {
        false
    }

    fn allowed_in_windows(&self, _tab: &mut Tab) -> bool {
        false
    }
}

fn toolbar(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>) {
    scale_ui(ui, TOOLBAR_FONT_SCALE, TOOLBAR_SPACING_SCALE);

    ui.horizontal(|ui| {
        let instance = state.active();
        let install = instance.and_then(|instance| state.install_of(instance));
        let can_launch = install.is_some_and(Install::can_launch);

        if play_button(ui, can_launch).clicked()
            && let Some(instance) = instance
        {
            actions.push(Action::Launch(instance.id.clone()));
        }

        ui.strong(instance.map_or("no instance", |instance| instance.name.as_str()));
        match (
            instance.and_then(|instance| instance.install_id.as_ref()),
            install,
        ) {
            (_, Some(install)) => {
                install_label(ui, install, true);
            }
            (Some(id), None) => {
                ui.colored_label(ui.visuals().error_fg_color, id)
                    .on_hover_text("install not found");
            }
            (None, None) => {
                ui.label(RichText::new("no install set").italics().weak());
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .button(icon_text(icon::ARROWS_CLOCKWISE, "Refresh"))
                .clicked()
            {
                actions.push(Action::Refresh);
            }
            ui.separator();
            open_button(ui, "Mods", instance.map(Instance::mods_path).as_deref());
            open_button(
                ui,
                "Folder",
                instance.map(|instance| instance.path.as_path()),
            );
        });
    });
}

fn status_bar(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let news = match &state.news {
            NewsFeed::Loading(_) => {
                RichText::new(icon_text(icon::NEWSPAPER, "loading news...")).weak()
            }
            NewsFeed::Failed(e) => {
                RichText::new(icon_text(icon::WARNING, &format!("news failed: {e}")))
                    .color(ui.visuals().warn_fg_color)
            }
            NewsFeed::Loaded(entries) => match entries.first() {
                Some(entry) => {
                    let date = entry.date.format(NEWS_DATE_FORMAT);
                    RichText::new(icon_text(
                        icon::NEWSPAPER,
                        &format!("{date}  {}", entry.title),
                    ))
                }
                None => RichText::new(icon_text(icon::NEWSPAPER, "no news")).weak(),
            },
        };
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(icon_text(
                icon::STACK,
                &format!("{} instances", state.instances.len()),
            ));
            ui.separator();
            ui.label(icon_text(
                icon::CUBE,
                &format!("{} installs", state.installs.len()),
            ));
            ui.separator();
            // remaining width, so a long title is truncated instead of pushing the counts out
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let label = egui::Label::new(news)
                    .sense(egui::Sense::click())
                    .truncate();
                if ui.add(label).on_hover_text("open news").clicked() {
                    actions.push(Action::FocusTab(Tab::News));
                }
            });
        });
    });
}

fn install_list(ui: &mut Ui, state: &AppState) {
    egui::ScrollArea::vertical().show(ui, |ui| {
        state.installs.values().for_each(|install| {
            ui.horizontal(|ui| {
                install_label(ui, install, false);
                ui.weak(install.size());
            });
        });
    });
}

fn instance_list(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>) {
    let active_id = state.active().map(|instance| &instance.id);
    egui::ScrollArea::vertical().show(ui, |ui| {
        state.instances.iter().for_each(|(id, instance)| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(active_id == Some(id), &instance.name)
                    .clicked()
                {
                    actions.push(Action::SelectInstance(id.clone()));
                }
                ui.weak(instance.install_id.as_deref().unwrap_or("no install"));
            });
        });
    });
}

fn news(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>, markdown: &mut CommonMarkCache) {
    let entries = match &state.news {
        NewsFeed::Loading(_) => {
            ui.spinner();
            return;
        }
        NewsFeed::Failed(e) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            if ui
                .button(icon_text(icon::ARROWS_CLOCKWISE, "Retry"))
                .clicked()
            {
                actions.push(Action::LoadNews);
            }
            return;
        }
        NewsFeed::Loaded(entries) => entries,
    };

    egui::ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| {
            entries.iter().for_each(|entry| {
                let id = ui.make_persistent_id(&entry.link);
                let mut collapsing = CollapsingState::load_with_default_open(ui.ctx(), id, false);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let date = entry.date.format(NEWS_DATE_FORMAT).to_string();
                        if ui.link(date).on_hover_text(&entry.link).clicked()
                            && let Err(e) = open::that(&entry.link)
                        {
                            log::error!("opening `{}` failed: {e}", entry.link);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            let title = egui::Label::new(RichText::new(&entry.title).strong())
                                .sense(egui::Sense::click())
                                .truncate();
                            if ui.add(title).clicked() {
                                if collapsing.is_open() {
                                    forget_images(ui.ctx(), &entry.images);
                                }
                                collapsing.toggle(ui);
                                collapsing.store(ui.ctx());
                            }
                        });
                    });
                });
                // no close animation, it would draw and reload the forgotten images
                if collapsing.is_open() {
                    ui.indent(id, |ui| {
                        CommonMarkViewer::new()
                            .max_image_width(Some(ui.available_width() as usize))
                            .show(ui, markdown, &entry.description);
                    });
                }
                ui.separator();
            });
        });
}

/// Free the memory of images, they load again when shown.
fn forget_images(ctx: &egui::Context, urls: &[String]) {
    urls.iter().for_each(|url| {
        ctx.forget_image(url);
        // animated images are loaded per frame
        ctx.forget_image(&format!("{url}#0"));
    });
}

fn settings(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>) {
    egui::Grid::new("settings").num_columns(2).show(ui, |ui| {
        ui.label("Theme");
        ui.horizontal(|ui| {
            THEMES.iter().for_each(|theme| {
                if ui
                    .selectable_label(state.settings.theme == *theme, format!("{theme:?}"))
                    .clicked()
                {
                    actions.push(Action::SetTheme(theme.clone()));
                }
            });
        });
        ui.end_row();

        ui.label("Layout");
        if ui.button("Reset tabs").clicked() {
            actions.push(Action::ResetLayout);
        }
        ui.end_row();
    });
}
