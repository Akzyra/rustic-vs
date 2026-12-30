mod components;
mod moddb;
mod state;
mod theme;

use crate::core::client_settings::{
    self, ClientFile, ClientSettings, ClientValues, GAME_GUI_SCALE_OFFSCREEN, GAME_GUI_SCALE_RANGE,
    GUI_SCALE_GAME_FACTOR, SCREEN_SIZE_RANGE, WINDOW_MODES, is_mod_disabled,
};
use crate::core::install::Install;
use crate::core::instance::{BROKEN_CONFIG_NAME, Instance};
use crate::core::mods::Mod;
use crate::core::settings::THEMES;
use crate::core::utils::{ensure_data_dirs, format_size};
use crate::vs::{archive_version, is_archive};
use components::{
    IfMissing, danger_button, delete_button, elide_start, game_version, icon_text, install_label,
    install_status, instance_install_label, open_button, open_target, path_link, play_button,
    running_marker, scale_ui,
};
use eframe::egui::collapsing_header::CollapsingState;
use eframe::egui::{self, Align, Layout, RichText, Ui, WidgetText};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use egui_dock::{DockArea, DockState, Node, NodeIndex, TabViewer, Tree};
use egui_extras::{Column, TableBuilder};
use egui_phosphor::regular as icon;
use moddb::{ModDbTab, ReleasePicker, moddb, release_modal};
use state::{
    Action, AppState, Fetch, InstallStage, InstallTask, InstanceDraft, NewsFeed,
    RUNNING_SCAN_INTERVAL, Tab, cmp_names, default_layout,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// window properties
const WINDOW_TITLE: &str = "Rustic VS";
const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/temp.png");
const WINDOW_SIZE: [f32; 2] = [750.0, 500.0];
const WINDOW_MIN_SIZE: [f32; 2] = [750.0, 500.0];
const DEFAULT_ZOOM: f32 = 1.0;
/// tab properties
const TAB_BAR_TOP_PADDING: i8 = 4;
const TAB_EXTRA_HEIGHT: f32 = 6.0;
const DEFAULT_MIN_SIZE: egui::Vec2 = egui::vec2(250.0, 200.0);
const INSTALLS_MIN_SIZE: egui::Vec2 = egui::vec2(250.0, 400.0);
const INSTANCES_MIN_SIZE: egui::Vec2 = egui::vec2(400.0, 400.0);
const SETTINGS_MIN_SIZE: egui::Vec2 = egui::vec2(300.0, 200.0);
const MODS_MIN_SIZE: egui::Vec2 = egui::vec2(400.0, 300.0);
const MODDB_MIN_SIZE: egui::Vec2 = egui::vec2(510.0, 300.0);
/// table properties
const INSTALL_COLUMN_WIDTH: f32 = 130.0;
const AUTHORS_COLUMN_WIDTH: f32 = 120.0;
const TABLE_MIN_SCROLL_HEIGHT: f32 = 0.0;
const PERCENT: f32 = 100.0;
const EMPTY_CELL: &str = "\u{2014}";
const PICK_VERSION_HINT: &str = "click to change version";
/// toolbar properties
const TOOLBAR_FONT_SCALE: f32 = 1.2;
const TOOLBAR_SPACING_SCALE: f32 = 1.3;
const TOOLBAR_MARGIN: egui::Margin = egui::Margin::symmetric(8, 6);
/// filter properties
const FILTER_GAP: f32 = 16.0;
const FILTER_CLEAR_SPACING: f32 = 2.0;
/// details box properties
const DETAILS_KEY_MIN_WIDTH: f32 = 60.0;
const DETAILS_MARGIN: egui::Margin = egui::Margin::same(4);
const USED_BY_MAX_ROWS: usize = 4;
/// other
const LATEST_VERSION: &str = "latest";
const DROP_HINT: &str = "Drop to add an install";
const DROP_UNSUPPORTED: &str = "only .exe installers and .tar.gz archives";
const DROP_BUSY: &str = "an install is running";
const DROP_OVERLAY_OPACITY: f32 = 0.85;
const NO_INSTALL: &str = "no install";
const NEWS_DATE_FORMAT: &str = "%Y-%m-%d";
const ERROR_TIME_FORMAT: &str = "%H:%M:%S";
const RAM_REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const BACKGROUND_POLL_INTERVAL: Duration = Duration::from_millis(100);
const CACHE_DEFAULT_MAX_AGE_DAYS: u64 = 30;
const CACHE_MAX_AGE_RANGE: std::ops::RangeInclusive<u64> = 1..=365;
const ERROR_WINDOW_SIZE: [f32; 2] = [480.0, 160.0];
const DELETE_MODAL_WIDTH: f32 = 420.0;

pub fn run(cwd: &Path) -> eframe::Result {
    let mut state = AppState::load(cwd);
    // all data lives next to the app, without write access it cannot work
    let writable = ensure_data_dirs(cwd)
        .map_err(|e| e.to_string())
        .and_then(|()| state.settings.save().map_err(|e| e.to_string()));
    if let Err(e) = writable {
        log::error!("cannot write to {}: {e}", cwd.display());
        return run_startup_error(format!("Cannot write to {}\n\n{e}", cwd.display()));
    }
    let options = eframe::NativeOptions {
        viewport: base_viewport()
            .with_inner_size(state.settings.ui.window_size.unwrap_or(WINDOW_SIZE))
            .with_min_inner_size(WINDOW_MIN_SIZE)
            .with_maximized(state.settings.ui.window_maximized),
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
            cc.egui_ctx
                .options_mut(|options| options.reduce_texture_memory = true);
            theme::apply(&cc.egui_ctx, &state.settings.theme);
            // a hand-edited zero or negative zoom would hide the UI
            if let Some(zoom) = state
                .settings
                .ui
                .zoom
                .filter(|zoom| zoom.is_finite() && *zoom > 0.0)
            {
                cc.egui_ctx.set_zoom_factor(zoom);
            }
            state.apply(Action::LoadNews);
            state.apply(Action::LoadVersions);
            Ok(Box::new(RusticApp {
                layout: state.settings.ui.layout.clone(),
                state,
                markdown: CommonMarkCache::default(),
                instances_tab: InstancesTab::default(),
                installs_tab: InstallsTab::default(),
                cache_max_age_days: CACHE_DEFAULT_MAX_AGE_DAYS,
                mods_filter: String::new(),
                moddb_tab: ModDbTab::default(),
                release_picker: None,
                window_min_size: (WINDOW_MIN_SIZE.into(), DEFAULT_ZOOM),
            }))
        }),
    )
}

fn base_viewport() -> egui::ViewportBuilder {
    let viewport = egui::ViewportBuilder::default()
        .with_title(WINDOW_TITLE)
        .with_app_id(crate::NAME);
    match eframe::icon_data::from_png_bytes(APP_ICON_PNG) {
        Ok(icon) => viewport.with_icon(icon),
        Err(e) => {
            log::warn!("loading the app icon failed: {e}");
            viewport
        }
    }
}

/// Shows only an error message, instead of the app.
fn run_startup_error(message: String) -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: base_viewport()
            .with_inner_size(ERROR_WINDOW_SIZE)
            .with_resizable(false),
        ..Default::default()
    };
    eframe::run_native(
        crate::NAME,
        options,
        Box::new(|_| Ok(Box::new(StartupError { message }))),
    )
}

struct StartupError {
    message: String,
}

impl eframe::App for StartupError {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            ui.strong("Rustic VS cannot start");
            ui.separator();
            ui.label(&self.message);
            ui.with_layout(Layout::bottom_up(Align::Max), |ui| {
                if ui.button("Close").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }
}

struct RusticApp {
    state: AppState,
    /// owned here so the tabs can borrow `state`, copied into the settings on save
    layout: DockState<Tab>,
    markdown: CommonMarkCache,
    instances_tab: InstancesTab,
    installs_tab: InstallsTab,
    /// input of "delete older than" in the settings tab
    cache_max_age_days: u64,
    mods_filter: String,
    moddb_tab: ModDbTab,
    /// release modal opened from the ModDB or the Mods tab
    release_picker: Option<ReleasePicker>,
    /// last minimum window size sent and the zoom it was sent at, it follows the layout
    window_min_size: (egui::Vec2, f32),
}

impl RusticApp {
    fn apply(&mut self, ctx: &egui::Context, action: Action) {
        let save = matches!(
            action,
            Action::SetTheme(_)
                | Action::SetLogLevel(_)
                | Action::ResetLayout
                | Action::SetActiveInstance(_)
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
                theme::apply(ctx, &theme);
                self.state.apply(Action::SetTheme(theme));
            }
            Action::CreateInstance { name, install_id } => {
                // a failure is reported, the form stays open
                if let Some(id) = self.state.create_instance(name, install_id) {
                    self.apply(ctx, Action::ShowInstance(id));
                }
            }
            Action::PickRelease { lookup, name } => {
                self.release_picker = Some(ReleasePicker::new(lookup.clone(), name.clone()));
                self.state.apply(Action::PickRelease { lookup, name });
            }
            Action::ShowInstance(id) => {
                let tab = &mut self.instances_tab;
                // a filter hiding the row would also hide its card
                let hidden = self.state.instances.get(&id).is_some_and(|instance| {
                    !matches_filter(&instance.name, &tab.filter.to_lowercase())
                });
                if hidden {
                    tab.filter.clear();
                }
                tab.view = InstancesView::List;
                tab.scroll_to = Some(id.clone());
                self.state.apply(Action::ShowInstance(id));
                self.apply(ctx, Action::FocusTab(Tab::Instances));
            }
            action => self.state.apply(action),
        }
        if save {
            self.save();
        }
    }

    fn save(&mut self) {
        self.state.settings.ui.layout = self.layout.clone();
        if let Err(e) = self.state.settings.save() {
            self.state.report_error(e.to_string());
        }
    }
}

impl eframe::App for RusticApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.state.poll();
        // keeps the running state current while idle
        ui.ctx().request_repaint_after(RUNNING_SCAN_INTERVAL);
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
                let tree = self.layout.main_surface_mut();
                clamp_splits(tree);
                // the window cannot get smaller than the tab areas need
                let chrome = ui.ctx().viewport_rect().size() - ui.max_rect().size();
                let min_size = (min_node_size(tree, NodeIndex::root()) + chrome)
                    .max(WINDOW_MIN_SIZE.into())
                    .ceil();
                // in points, which change size with the zoom
                let sent = (min_size, ui.ctx().zoom_factor());
                if sent != self.window_min_size {
                    self.window_min_size = sent;
                    ui.ctx()
                        .send_viewport_cmd(egui::ViewportCommand::MinInnerSize(min_size));
                }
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
                            instances_tab: &mut self.instances_tab,
                            installs_tab: &mut self.installs_tab,
                            cache_max_age_days: &mut self.cache_max_age_days,
                            mods_filter: &mut self.mods_filter,
                            moddb_tab: &mut self.moddb_tab,
                        },
                    );
            });

        let closed = self
            .release_picker
            .as_mut()
            .is_some_and(|picker| release_modal(ui, &self.state, picker, &mut actions));
        if closed {
            self.release_picker = None;
        }

        actions
            .into_iter()
            .for_each(|action| self.apply(ui.ctx(), action));

        // maximized state is unreliable while minimized
        let viewport = ui.input(|input| input.viewport().clone());
        if viewport.minimized != Some(true) {
            let maximized = viewport.maximized == Some(true);
            let ui_settings = &mut self.state.settings.ui;
            ui_settings.window_maximized = maximized;
            // saved with the window size, on exit or a settings change
            let zoom = ui.ctx().zoom_factor();
            ui_settings.zoom = Some(zoom);
            // the rect is in zoomed points, the startup size is unzoomed
            if !maximized && let Some(rect) = viewport.inner_rect {
                ui_settings.window_size = Some((rect.size() * zoom).into());
            }
        }
    }

    fn on_exit(&mut self) {
        // the runtime waits for the task on drop, cancel it so exit does not hang
        self.state.cancel_install();
        self.save();
    }
}

/// Smallest size of a tab before its content gets clipped.
fn tab_min_size(tab: &Tab) -> egui::Vec2 {
    match tab {
        Tab::Installs => INSTALLS_MIN_SIZE,
        Tab::Instances => INSTANCES_MIN_SIZE,
        Tab::Mods => MODS_MIN_SIZE,
        Tab::ModDb => MODDB_MIN_SIZE,
        Tab::Settings => SETTINGS_MIN_SIZE,
        _ => DEFAULT_MIN_SIZE,
    }
}

/// Keeps every tab area at its [`tab_min_size`] after dragging a separator. The window's
/// minimum size follows the layout, should it still lack room the space is shared by the
/// minimum sizes.
fn clamp_splits(tree: &mut Tree<Tab>) {
    (0..tree.len()).map(NodeIndex).for_each(|index| {
        let left = min_node_size(tree, index.left());
        let right = min_node_size(tree, index.right());
        let (split, left_min, right_min, range) = match &mut tree[index] {
            Node::Horizontal(split) => {
                let range = split.rect.width();
                (split, left.x, right.x, range)
            }
            Node::Vertical(split) => {
                let range = split.rect.height();
                (split, left.y, right.y, range)
            }
            Node::Empty | Node::Leaf(_) => return,
        };
        let total = left_min + right_min;
        // the rect is from the last frame, zero before the first one
        if range <= 0.0 || total <= 0.0 {
            return;
        }
        let lowest = left_min / range;
        // rounding can put it just below `lowest` when the range equals the total
        let highest = (1.0 - right_min / range).max(lowest);
        split.fraction = match range < total {
            true => left_min / total,
            false => split.fraction.clamp(lowest, highest),
        };
    });
}

/// Minimum size of a node with all tab areas below it.
fn min_node_size(tree: &Tree<Tab>, index: NodeIndex) -> egui::Vec2 {
    if index.0 >= tree.len() {
        return egui::Vec2::ZERO;
    }
    let children = || {
        (
            min_node_size(tree, index.left()),
            min_node_size(tree, index.right()),
        )
    };
    match &tree[index] {
        Node::Empty => egui::Vec2::ZERO,
        // tabs of one area share its space
        Node::Leaf(leaf) => leaf
            .tabs()
            .iter()
            .map(tab_min_size)
            .fold(egui::Vec2::ZERO, egui::Vec2::max),
        // side by side
        Node::Horizontal(_) => {
            let (left, right) = children();
            egui::vec2(left.x + right.x, left.y.max(right.y))
        }
        // stacked
        Node::Vertical(_) => {
            let (top, bottom) = children();
            egui::vec2(top.x.max(bottom.x), top.y + bottom.y)
        }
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
    instances_tab: &'a mut InstancesTab,
    installs_tab: &'a mut InstallsTab,
    cache_max_age_days: &'a mut u64,
    mods_filter: &'a mut String,
    moddb_tab: &'a mut ModDbTab,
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
            Tab::Mods => match self.state.active() {
                Some(instance) => icon_text(
                    icon::PUZZLE_PIECE,
                    &format!("Mods ({})", instance.mods.len()),
                ),
                None => icon_text(icon::PUZZLE_PIECE, "Mods"),
            },
            Tab::ModDb => icon_text(icon::STOREFRONT, "ModDB"),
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
            Tab::Instances => instances(ui, self.state, self.actions, self.instances_tab),
            Tab::Mods => mods(ui, self.state, self.actions, self.mods_filter),
            Tab::ModDb => moddb(ui, self.state, self.actions, self.moddb_tab),
            Tab::Installs => installs(ui, self.state, self.actions, self.installs_tab),
            Tab::News => news(ui, self.state, self.actions, self.markdown),
            Tab::Settings => settings(ui, self.state, self.actions, self.cache_max_age_days),
        }
    }

    /// Tables and the news scroll themselves, the dock's scroll area would give them unlimited
    /// height. Horizontal scrolling would stop wrapping and eliding.
    fn scroll_bars(&self, tab: &Tab) -> [bool; 2] {
        match tab {
            Tab::Settings => [false, true],
            Tab::Instances | Tab::Mods | Tab::ModDb | Tab::Installs | Tab::News => [false, false],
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

        let running = instance.is_some_and(|instance| state.is_running(&instance.id));
        if play_button(ui, can_launch, running).clicked()
            && let Some(instance) = instance
        {
            actions.push(Action::Launch(instance.id.clone()));
        }

        if let Some(instance) = instance {
            ui.strong(&instance.name);
            instance_install_label(ui, instance.install_id.as_deref(), install);
        } else {
            let label = egui::Label::new(RichText::new("no active instance").italics().weak())
                .sense(egui::Sense::click());
            if ui
                .add(label)
                .on_hover_text("set one in the Instances tab")
                .clicked()
            {
                actions.push(Action::FocusTab(Tab::Instances));
            }
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            // a refresh would list the half-unpacked install
            if ui
                .add_enabled(
                    !state.is_installing(),
                    egui::Button::new(icon_text(icon::ARROWS_CLOCKWISE, "Refresh")),
                )
                .on_disabled_hover_text("disabled while an install runs")
                .clicked()
            {
                actions.push(Action::Refresh);
            }
            ui.separator();
            // the game creates Mods on first start, users add mods before that
            open_button(
                ui,
                &icon_text(icon::FOLDER_OPEN, "Mods"),
                instance.map(Instance::mods_path).as_deref(),
                IfMissing::Create,
                actions,
            );
            open_button(
                ui,
                &icon_text(icon::FOLDER_OPEN, "Folder"),
                instance.map(|instance| instance.path.as_path()),
                IfMissing::Disable,
                actions,
            );
        });
    });
}

/// Latest error with a count, all recent errors on hover.
fn error_line(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>) {
    if ui
        .small_button(icon::X)
        .on_hover_text("dismiss errors")
        .clicked()
    {
        actions.push(Action::ClearErrors);
    }
    if ui
        .small_button(icon::FILE_TEXT)
        .on_hover_text("open log")
        .clicked()
    {
        open_target(state.cwd.join(crate::LOG_FILE), actions);
    }
    let Some(latest) = state.errors.last() else {
        return;
    };
    let count = match state.errors.len() {
        1 => String::new(),
        n => format!("[{n}] "),
    };
    let text = RichText::new(icon_text(
        icon::WARNING,
        &format!("{count}{}", latest.message),
    ))
    .color(ui.visuals().error_fg_color);
    let history = state
        .errors
        .iter()
        .rev()
        .map(|entry| {
            format!(
                "{}  {}",
                entry.time.format(ERROR_TIME_FORMAT),
                entry.message
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    ui.add(egui::Label::new(text).truncate())
        .on_hover_text(history);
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
            // eframe zooms with Ctrl + / Ctrl - / Ctrl 0
            let zoom = ui.ctx().zoom_factor();
            let percent = (zoom * PERCENT).round();
            let label = egui::Label::new(icon_text(icon::MAGNIFYING_GLASS, &format!("{percent}%")))
                .sense(egui::Sense::click());
            if ui
                .add(label)
                .on_hover_text("zoom, Ctrl + / Ctrl - to change, click to reset")
                .clicked()
            {
                ui.ctx().set_zoom_factor(DEFAULT_ZOOM);
            }
            ui.separator();
            let ram = memory_stats::memory_stats().map_or(EMPTY_CELL.to_string(), |stats| {
                format_size(stats.physical_mem as u64)
            });
            ui.label(icon_text(icon::MEMORY, &ram))
                .on_hover_text("RAM used by this app");
            // keep the RAM display current while idle
            ui.ctx().request_repaint_after(RAM_REFRESH_INTERVAL);
            ui.separator();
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
            // remaining width, so a long text is truncated instead of pushing the counts out
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                // errors replace the news until dismissed
                if !state.errors.is_empty() {
                    error_line(ui, state, actions);
                    return;
                }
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

/// Left column label of a details grid, never truncated.
fn detail_key(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(text).extend());
}

/// Key/value grid, the key column has a minimum width so stacked grids line up.
fn details_grid(id: &str) -> egui::Grid {
    egui::Grid::new(id)
        .num_columns(2)
        .min_col_width(DETAILS_KEY_MIN_WIDTH)
}

/// Filter field with clear button and an add button, returns the add button.
/// `id` keeps the focus while the details card above it appears or disappears.
fn filter_row(ui: &mut Ui, id: &str, filter: &mut String) -> egui::Response {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let add = ui.button(icon_text(icon::PLUS, "Add"));
            ui.add_space(FILTER_GAP);
            filter_edit(ui, id, filter);
            add
        })
        .inner
    })
    .inner
}

/// Filter field with its clear button, fills the width left in a right-to-left layout.
fn filter_edit(ui: &mut Ui, id: &str, filter: &mut String) {
    // one group with less spacing
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = FILTER_CLEAR_SPACING;
        let square = egui::Vec2::splat(ui.spacing().interact_size.y);
        if ui
            .add_enabled(
                !filter.is_empty(),
                egui::Button::new(icon::X).min_size(square),
            )
            .on_hover_text("clear filter")
            .clicked()
        {
            filter.clear();
        }
        ui.add(
            egui::TextEdit::singleline(filter)
                .id(egui::Id::unique(id))
                .hint_text("filter by name")
                .desired_width(f32::INFINITY),
        );
    });
}

/// Bordered box below the tab content.
fn details_panel(ui: &mut Ui, id: &str, add_contents: impl FnOnce(&mut Ui)) {
    egui::Panel::bottom(id)
        .frame(egui::Frame::NONE)
        .show_separator_line(false)
        .show(ui, |ui| {
            egui::Frame::group(ui.style())
                .outer_margin(DETAILS_MARGIN)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    // long values like paths would widen the panel past the tab
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    add_contents(ui);
                });
        });
}

/// UI state of the installs tab, kept while the app runs.
#[derive(Default)]
struct InstallsTab {
    filter: String,
    view: InstallsView,
}

#[derive(Default)]
enum InstallsView {
    #[default]
    List,
    Add(AddInstallDraft),
}

/// Inputs of the add install form.
struct AddInstallDraft {
    id: String,
    /// id follows the selected version until the user types one
    auto_id: bool,
    /// `None` is the latest version
    version: Option<String>,
    show_unstable: bool,
    /// download was started from this form
    started: bool,
    /// dropped installer or game archive, unpacked instead of a download
    archive: Option<PathBuf>,
}

impl Default for AddInstallDraft {
    fn default() -> Self {
        Self {
            id: String::new(),
            auto_id: true,
            version: None,
            show_unstable: false,
            started: false,
            archive: None,
        }
    }
}

fn installs(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>, tab: &mut InstallsTab) {
    let rect = ui.max_rect();
    // the cursor position is not reported while dragging, any drop on the shown tab counts
    let (hovered, dropped) = ui.input(|i| {
        (
            i.raw.hovered_files.first().map(|file| file.path.clone()),
            i.raw
                .dropped_files
                .first()
                .map(|file| file.path().to_path_buf()),
        )
    });
    if let Some(dropped) = dropped {
        match drop_refusal(state, Some(&dropped)) {
            None => {
                tab.view = InstallsView::Add(AddInstallDraft {
                    archive: Some(dropped),
                    ..Default::default()
                });
            }
            Some(refusal) => actions.push(Action::ReportError(format!(
                "dropped {} refused: {refusal}",
                dropped.display()
            ))),
        }
    }

    match &mut tab.view {
        InstallsView::List => install_list(ui, state, actions, tab),
        InstallsView::Add(draft) => {
            if add_install_form(ui, state, actions, draft) {
                tab.view = InstallsView::List;
            }
        }
    }

    if let Some(hovered) = hovered {
        drop_overlay(ui, rect, drop_refusal(state, hovered.as_deref()));
    }
}

/// Why a file cannot be dropped on the installs tab, `None` if it is unpacked.
fn drop_refusal(state: &AppState, path: Option<&Path>) -> Option<&'static str> {
    if state.is_installing() {
        Some(DROP_BUSY)
    } else if !path.is_some_and(is_archive) {
        Some(DROP_UNSUPPORTED)
    } else {
        None
    }
}

/// Covers the tab while files are dragged over the window.
fn drop_overlay(ui: &Ui, rect: egui::Rect, refusal: Option<&str>) {
    let visuals = ui.visuals();
    let (text, color) = match refusal {
        Some(refusal) => (refusal, visuals.warn_fg_color),
        None => (DROP_HINT, visuals.strong_text_color()),
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(
        rect,
        0.0,
        visuals
            .extreme_bg_color
            .gamma_multiply(DROP_OVERLAY_OPACITY),
    );
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon_text(icon::PACKAGE, text),
        egui::TextStyle::Heading.resolve(ui.style()),
        color,
    );
}

/// Case-insensitive name filter of the tables, `filter` is lowercase.
fn matches_filter(name: &str, filter: &str) -> bool {
    name.to_lowercase().contains(filter)
}

fn install_list(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>, tab: &mut InstallsTab) {
    // the card is hidden while the filter hides its row
    let filter = tab.filter.to_lowercase();
    let selected = state.selected_install(|install| matches_filter(&install.id, &filter));
    if let Some(install) = selected {
        details_panel(ui, "install_details", |ui| {
            install_details(ui, state, install, actions)
        });
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            if filter_row(ui, "install_filter", &mut tab.filter).clicked() {
                tab.view = InstallsView::Add(AddInstallDraft::default());
            }
            egui::ScrollArea::horizontal()
                .auto_shrink(false)
                .show(ui, |ui| {
                    install_table(ui, state, selected, &tab.filter, actions);
                });
        });
}

/// Add install form, returns true to go back to the list.
fn add_install_form(
    ui: &mut Ui,
    state: &AppState,
    actions: &mut Vec<Action>,
    draft: &mut AddInstallDraft,
) -> bool {
    let task = state.install_task.as_ref().filter(|_| draft.started);
    if draft.started && task.is_none() {
        // finished, the new install is selected in the list
        return true;
    }
    let running = task.is_some_and(|task| task.result.is_loading());

    // "latest" resolves to the version the API flags as latest
    let latest = match &state.versions {
        Fetch::Loaded(downloads) => downloads
            .get_latest_info(crate::PLATFORM)
            .map(|(version, _)| version),
        _ => None,
    };
    let version = draft.version.clone().or_else(|| latest.clone());
    // an archive is named after the version in its file name
    let name_version = match &draft.archive {
        Some(archive) => archive_version(archive).map(String::from),
        None => version.clone(),
    };
    if draft.auto_id
        && let Some(version) = &name_version
    {
        draft.id.clone_from(version);
    }
    // compare the folder name `Install::create` will use
    let folder_name = filenamify::filenamify(&draft.id);
    let id_error = state
        .installs
        .keys()
        .any(|id| id.eq_ignore_ascii_case(&folder_name))
        .then_some("install name already used");

    let mut back = false;
    ui.horizontal(|ui| {
        back |= ui
            .add_enabled(
                !running,
                egui::Button::new(icon_text(icon::ARROW_LEFT, "Back")),
            )
            .clicked();
        ui.strong("Add install");
    });
    ui.separator();
    ui.add_enabled_ui(!running, |ui| {
        add_install_inputs(ui, state, actions, draft, latest.as_deref())
    });
    if let Some(task) = task {
        install_progress(ui, task);
    }
    // the started install creates the folder, its own name is no error
    form_warning(ui, id_error.filter(|_| !running));
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let id = draft.id.trim().to_string();
            let (start_icon, start_text, start) = match (&draft.archive, version) {
                (Some(archive), _) => (
                    icon::PACKAGE,
                    "Unpack",
                    Some(Action::UnpackInstall {
                        id,
                        archive: archive.clone(),
                    }),
                ),
                (None, version) => (
                    icon::DOWNLOAD_SIMPLE,
                    "Download",
                    version.map(|version| Action::DownloadInstall { id, version }),
                ),
            };
            let can_start =
                !running && !draft.id.trim().is_empty() && id_error.is_none() && start.is_some();
            if ui
                .add_enabled(
                    can_start,
                    egui::Button::new(icon_text(start_icon, start_text)),
                )
                .clicked()
                && let Some(start) = start
            {
                draft.started = true;
                actions.push(start);
            }
            let cancelling = task.is_some_and(InstallTask::is_cancelled);
            if ui
                .add_enabled(!cancelling, egui::Button::new("Cancel"))
                .clicked()
            {
                if running {
                    actions.push(Action::CancelInstall);
                } else {
                    back = true;
                }
            }
        });
    });
    back
}

/// Warning line of a form above its buttons, empty without a warning so nothing shifts.
fn form_warning(ui: &mut Ui, warning: Option<&str>) {
    match warning {
        Some(warning) => {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                icon_text(icon::WARNING, warning),
            );
        }
        None => {
            ui.label("");
        }
    }
}

/// Progress of a running install task, or its error.
fn install_progress(ui: &mut Ui, task: &InstallTask) {
    if let Fetch::Failed(e) = &task.result {
        ui.colored_label(
            ui.visuals().error_fg_color,
            icon_text(icon::WARNING, &format!("install failed: {e}")),
        );
        return;
    }
    if task.is_cancelled() {
        ui.label("Cancelling, removing unfinished files...");
        ui.add(egui::Spinner::new());
        return;
    }
    let (stage, progress) = &*task.progress.borrow();
    let fraction = match progress.bytes_total {
        0 => 0.0,
        total => progress.bytes_written as f32 / total as f32,
    };
    let stage = match stage {
        InstallStage::Verifying => "Verifying",
        InstallStage::Downloading => "Downloading",
        InstallStage::Unpacking => "Unpacking",
    };
    ui.label(format!(
        "{stage} {} / {}",
        format_size(progress.bytes_written),
        format_size(progress.bytes_total),
    ));
    ui.add(
        egui::ProgressBar::new(fraction)
            .show_percentage()
            .animate(true),
    );
    let file = elide_start(ui, &progress.current_file, ui.available_width());
    ui.add(egui::Label::new(RichText::new(file).weak()).truncate());
}

fn add_install_inputs(
    ui: &mut Ui,
    state: &AppState,
    actions: &mut Vec<Action>,
    draft: &mut AddInstallDraft,
    latest: Option<&str>,
) {
    let latest_text = latest.map_or(LATEST_VERSION.to_string(), |latest| {
        format!("{LATEST_VERSION} ({latest})")
    });
    details_grid("add_install_grid").show(ui, |ui| {
        detail_key(ui, "Name");
        let id_input = ui.add(
            egui::TextEdit::singleline(&mut draft.id)
                .hint_text("folder name")
                .desired_width(f32::INFINITY),
        );
        if id_input.changed() {
            draft.auto_id = draft.id.is_empty();
        }
        ui.end_row();
        if let Some(archive) = &draft.archive {
            detail_key(ui, "Archive");
            let full = archive.display().to_string();
            let shown = elide_start(ui, &full, ui.available_width());
            ui.add(egui::Label::new(shown).truncate())
                .on_hover_text(full);
            ui.end_row();
            return;
        }
        detail_key(ui, "Version");
        ui.horizontal(|ui| match &state.versions {
            Fetch::Loading(_) => {
                ui.spinner();
                ui.weak("loading versions...");
            }
            Fetch::Failed(e) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
                if ui
                    .button(icon_text(icon::ARROWS_CLOCKWISE, "Retry"))
                    .clicked()
                {
                    actions.push(Action::LoadVersions);
                }
            }
            Fetch::Loaded(downloads) => {
                egui::ComboBox::from_id_salt("add_install_version")
                    .selected_text(draft.version.as_deref().unwrap_or(&latest_text))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut draft.version, None, &latest_text);
                        downloads
                            .get_versions(draft.show_unstable)
                            .into_iter()
                            .for_each(|version| {
                                let text = version.clone();
                                ui.selectable_value(&mut draft.version, Some(version), text);
                            });
                    });
            }
        });
        ui.end_row();
        ui.label("");
        ui.checkbox(&mut draft.show_unstable, "Unstable");
        ui.end_row();
    });
}

fn install_table(
    ui: &mut Ui,
    state: &AppState,
    selected: Option<&Install>,
    filter: &str,
    actions: &mut Vec<Action>,
) {
    let filter = filter.to_lowercase();
    let mut installs: Vec<&Install> = state
        .installs
        .values()
        .filter(|install| matches_filter(&install.id, &filter))
        .collect();
    installs.sort_by(|a, b| cmp_names(&a.id, &b.id));
    let row_height = ui.spacing().interact_size.y;
    // selectable labels take the click, rows would not get selected
    ui.style_mut().interaction.selectable_labels = false;
    TableBuilder::new(ui)
        .min_scrolled_height(TABLE_MIN_SCROLL_HEIGHT)
        .striped(true)
        .sense(egui::Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::remainder())
        .columns(Column::auto().resizable(false), 3)
        .header(row_height, |mut header| {
            ["Install", "Version", "Size", ""]
                .into_iter()
                .for_each(|title| {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                });
        })
        // every row is laid out, so the auto columns fit all rows, not only the visible ones
        .body(|mut body| {
            installs.iter().for_each(|&install| {
                body.row(row_height, |mut row| {
                    row.set_selected(selected.is_some_and(|selected| selected.id == install.id));
                    row.col(|ui| {
                        install_label(ui, install, false);
                    });
                    row.col(|ui| {
                        ui.weak(game_version(install).unwrap_or(EMPTY_CELL));
                    });
                    row.col(|ui| {
                        ui.weak(install.size.as_deref().unwrap_or(EMPTY_CELL));
                    });
                    row.col(|ui| {
                        // square icon button
                        ui.spacing_mut().button_padding.x = ui.spacing().button_padding.y;
                        open_button(
                            ui,
                            icon::FOLDER_OPEN,
                            Some(&install.path),
                            IfMissing::Disable,
                            actions,
                        )
                        .on_hover_text("open folder");
                    });
                    if row.response().clicked() {
                        actions.push(Action::SelectInstall(install.id.clone()));
                    }
                });
            });
        });
}

fn install_details(ui: &mut Ui, state: &AppState, install: &Install, actions: &mut Vec<Action>) {
    ui.label(RichText::new(&install.id).heading().strong());
    let (status, color) = install_status(ui.visuals(), &install.state);
    let used_by: Vec<&Instance> = state
        .instances
        .values()
        .filter(|instance| instance.install_id.as_ref() == Some(&install.id))
        .collect();
    details_grid("install_details_grid").show(ui, |ui| {
        detail_key(ui, "Path");
        path_link(ui, &install.path, actions);
        ui.end_row();
        detail_key(ui, "Size");
        ui.label(install.size.as_deref().unwrap_or(EMPTY_CELL));
        ui.end_row();
        detail_key(ui, "Version");
        ui.label(game_version(install).unwrap_or(EMPTY_CELL));
        ui.end_row();
        detail_key(ui, "Status");
        ui.colored_label(color, status);
        ui.end_row();
        // one grid row per instance, grid cells are always centered vertically
        detail_key(ui, &format!("Used by ({})", used_by.len()));
        if used_by.is_empty() {
            ui.label(EMPTY_CELL);
            ui.end_row();
        }
        let (shown, hidden) = used_by.split_at(used_by.len().min(USED_BY_MAX_ROWS));
        shown.iter().enumerate().for_each(|(i, instance)| {
            if i > 0 {
                ui.label("");
            }
            // selects it in the Instances tab, the active instance stays
            if ui
                .link(icon_text(icon::STACK, &instance.name))
                .on_hover_text("show in Instances")
                .clicked()
            {
                actions.push(Action::ShowInstance(instance.id.clone()));
            }
            ui.end_row();
        });
        if !hidden.is_empty() {
            let names: Vec<&str> = hidden
                .iter()
                .map(|instance| instance.name.as_str())
                .collect();
            ui.label("");
            ui.weak(format!("+{} more", hidden.len()))
                .on_hover_text(names.join("\n"));
            ui.end_row();
        }
    });
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if delete_button(ui, &install.id, "delete the install folder") {
                actions.push(Action::DeleteInstall(install.id.clone()));
            }
        });
    });
}

/// UI state of the instances tab, kept while the app runs.
#[derive(Default)]
struct InstancesTab {
    filter: String,
    /// editable copy of the selected instance
    draft: InstanceDraft,
    client_draft: ClientDraft,
    view: InstancesView,
    /// row to scroll to on the next frame, set by [`Action::ShowInstance`]
    scroll_to: Option<String>,
    /// open delete confirmation
    delete: Option<DeleteConfirm>,
}

/// Editable copy of the game settings of the selected instance.
#[derive(Default)]
struct ClientDraft {
    id: String,
    /// file values the edit started from, an untouched draft follows file changes
    base: Option<ClientValues>,
    /// `None` without a readable file
    edit: Option<ClientValues>,
}

/// Delete confirmation of an instance, the user types its name.
struct DeleteConfirm {
    id: String,
    typed: String,
}

#[derive(Default)]
enum InstancesView {
    #[default]
    List,
    /// only name and install, the rest is edited in the details afterwards
    Add(InstanceDraft),
}

fn instances(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>, tab: &mut InstancesTab) {
    let draft = match &mut tab.view {
        InstancesView::Add(draft) => draft,
        InstancesView::List => {
            instance_list(ui, state, actions, tab);
            return;
        }
    };
    if add_instance_form(ui, state, actions, draft) {
        tab.view = InstancesView::List;
    }
}

fn instance_list(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>, tab: &mut InstancesTab) {
    // the card is hidden while the filter hides its row
    let filter = tab.filter.to_lowercase();
    let selected = state.selected_instance(|instance| matches_filter(&instance.name, &filter));
    if let Some(instance) = selected {
        details_panel(ui, "instance_details", |ui| {
            instance_details(
                ui,
                state,
                instance,
                actions,
                &mut tab.draft,
                &mut tab.client_draft,
                &mut tab.delete,
            )
        });
    }
    if let Some(confirm) = &mut tab.delete
        && delete_instance_modal(ui, state, actions, confirm)
    {
        tab.delete = None;
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            // TODO: import an existing instance
            if filter_row(ui, "instance_filter", &mut tab.filter).clicked() {
                tab.view = InstancesView::Add(InstanceDraft::default());
            }
            let scroll_to = tab.scroll_to.take();
            egui::ScrollArea::horizontal()
                .auto_shrink(false)
                .show(ui, |ui| {
                    instance_table(ui, state, selected, &tab.filter, scroll_to, actions);
                });
        });
}

/// Add instance form, returns true to go back to the list.
/// The list is shown by [`Action::CreateInstance`] once the instance exists.
fn add_instance_form(
    ui: &mut Ui,
    state: &AppState,
    actions: &mut Vec<Action>,
    draft: &mut InstanceDraft,
) -> bool {
    let name = draft.name.trim();
    // compare the folder name `Instance::create` will use as well
    let folder_name = filenamify::filenamify(name);
    let name_error = state
        .instances
        .values()
        .any(|instance| {
            instance.name.trim().eq_ignore_ascii_case(name)
                || instance.id.eq_ignore_ascii_case(&folder_name)
        })
        .then_some("instance name already used");
    let can_create = !name.is_empty() && name_error.is_none();

    let mut back = false;
    ui.horizontal(|ui| {
        back |= ui.button(icon_text(icon::ARROW_LEFT, "Back")).clicked();
        ui.strong("Add instance");
    });
    ui.separator();
    let mut create = false;
    details_grid("add_instance_grid").show(ui, |ui| {
        detail_key(ui, "Name");
        let name_input = ui.add(
            egui::TextEdit::singleline(&mut draft.name)
                .hint_text("instance name")
                .desired_width(f32::INFINITY),
        );
        create |= name_input.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
        ui.end_row();
        detail_key(ui, "Install");
        ui.horizontal(|ui| install_select(ui, state, draft));
        ui.end_row();
    });
    form_warning(ui, name_error);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            create |= ui
                .add_enabled(
                    can_create,
                    egui::Button::new(icon_text(icon::PLUS, "Create")),
                )
                .clicked();
            back |= ui.button("Cancel").clicked();
        });
    });
    if create && can_create {
        actions.push(Action::CreateInstance {
            name: draft.name.trim().to_string(),
            install_id: draft.install_id.clone(),
        });
    }
    back
}

fn instance_table(
    ui: &mut Ui,
    state: &AppState,
    selected: Option<&Instance>,
    filter: &str,
    scroll_to: Option<String>,
    actions: &mut Vec<Action>,
) {
    let filter = filter.to_lowercase();
    let mut instances: Vec<&Instance> = state
        .instances
        .values()
        .filter(|instance| matches_filter(&instance.name, &filter))
        .collect();
    instances.sort_by(|a, b| cmp_names(&a.name, &b.name));
    let active_id = state.active().map(|instance| &instance.id);
    let row_height = ui.spacing().interact_size.y;
    let scroll_row = scroll_to.and_then(|id| instances.iter().position(|i| i.id == id));
    // selectable labels take the click, rows would not get selected
    ui.style_mut().interaction.selectable_labels = false;
    let mut table = TableBuilder::new(ui).min_scrolled_height(TABLE_MIN_SCROLL_HEIGHT);
    if let Some(row) = scroll_row {
        table = table.scroll_to_row(row, Some(Align::Center));
    }
    table
        .striped(true)
        .sense(egui::Sense::click())
        .cell_layout(Layout::left_to_right(Align::Center))
        .column(Column::auto().resizable(false))
        .column(Column::remainder())
        .column(Column::exact(INSTALL_COLUMN_WIDTH).clip(true))
        .columns(Column::auto().resizable(false), 3)
        .header(row_height, |mut header| {
            ["", "Instance", "Install", "Mods", "Size", ""]
                .into_iter()
                .for_each(|title| {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                });
        })
        // every row is laid out, so the auto columns fit all rows, not only the visible ones
        .body(|mut body| {
            instances.iter().for_each(|&instance| {
                body.row(row_height, |mut row| {
                    row.set_selected(selected.is_some_and(|selected| selected.id == instance.id));
                    row.col(|ui| {
                        if ui
                            .radio(active_id == Some(&instance.id), "")
                            .on_hover_text("set active")
                            .clicked()
                        {
                            actions.push(Action::SetActiveInstance(instance.id.clone()));
                            actions.push(Action::SelectInstance(instance.id.clone()));
                        }
                    });
                    row.col(|ui| {
                        ui.label(&instance.name);
                        if state.is_running(&instance.id) {
                            running_marker(ui);
                        }
                    });
                    row.col(|ui| {
                        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                        instance_install_label(
                            ui,
                            instance.install_id.as_deref(),
                            state.install_of(instance),
                        );
                    });
                    row.col(|ui| {
                        ui.weak(instance.mods.len().to_string());
                    });
                    row.col(|ui| {
                        ui.weak(instance.size.as_deref().unwrap_or(EMPTY_CELL));
                    });
                    row.col(|ui| {
                        // square icon button
                        ui.spacing_mut().button_padding.x = ui.spacing().button_padding.y;
                        open_button(
                            ui,
                            icon::FOLDER_OPEN,
                            Some(&instance.path),
                            IfMissing::Disable,
                            actions,
                        )
                        .on_hover_text("open folder");
                    });
                    if row.response().clicked() {
                        actions.push(Action::SelectInstance(instance.id.clone()));
                    }
                });
            });
        });
}

fn mods(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>, filter: &mut String) {
    let Some(instance) = state.active() else {
        ui.weak("No active instance, set one in the Instances tab");
        return;
    };
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            open_button(
                ui,
                &icon_text(icon::FOLDER_OPEN, "Folder"),
                Some(&instance.mods_path()),
                IfMissing::Create,
                actions,
            )
            .on_hover_text("open mods folder");
            let checking = state
                .active_mod_updates()
                .is_some_and(|updates| updates.result.is_loading());
            let reason = match (checking, state.can_check_mod_updates()) {
                (true, _) => Some("checking"),
                (false, false) => Some("needs an install with a known game version"),
                (false, true) => None,
            };
            let check = ui.add_enabled(
                reason.is_none(),
                egui::Button::new(icon_text(icon::ARROW_CLOCKWISE, "Check updates")),
            );
            if check.clicked() {
                actions.push(Action::CheckModUpdates);
            }
            hover_reason(check, reason);
            ui.add_space(FILTER_GAP);
            filter_edit(ui, "mods_filter", filter);
        });
    });
    // the game overwrites the file when it exits
    let locked = match state.is_running(&instance.id) {
        true => Some("the game is running, close it first".to_string()),
        false => client_locked_reason(&instance.client),
    };
    let disabled = instance
        .client
        .settings()
        .map(ClientSettings::disabled_mods)
        .unwrap_or_default();
    let filter = filter.to_lowercase();
    let mut mods: Vec<&Mod> = instance
        .mods
        .iter()
        .filter(|m| matches_filter(m.name(), &filter))
        .collect();
    mods.sort_by(|a, b| cmp_names(a.name(), b.name()));
    let row_height = ui.spacing().interact_size.y;
    egui::ScrollArea::horizontal()
        .auto_shrink(false)
        .show(ui, |ui| {
            TableBuilder::new(ui)
                .min_scrolled_height(TABLE_MIN_SCROLL_HEIGHT)
                .striped(true)
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::auto().resizable(false))
                .column(Column::remainder())
                .column(Column::auto().resizable(false))
                .column(Column::exact(AUTHORS_COLUMN_WIDTH))
                .header(row_height, |mut header| {
                    header.col(|_| {});
                    header.col(|ui| {
                        ui.strong("Mod");
                    });
                    header.col(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.strong("Version");
                            // the check runs in the background, a failure only hides the markers
                            if let Some(Fetch::Failed(e)) =
                                state.active_mod_updates().map(|u| &u.result)
                            {
                                ui.label(
                                    RichText::new(icon::WARNING).color(ui.visuals().warn_fg_color),
                                )
                                .on_hover_text(format!("update check failed: {e}"));
                            }
                        });
                    });
                    header.col(|ui| {
                        ui.strong("Authors");
                    });
                })
                .body(|mut body| {
                    mods.iter().for_each(|&m| {
                        let info = m.info.as_ref().ok();
                        // `disabledMods` needs both
                        let toggle_key = info
                            .and_then(|info| info.mod_id.as_deref().zip(info.version.as_deref()))
                            .ok_or_else(|| match &m.info {
                                Err(e) => e.to_string(),
                                Ok(_) => "modinfo.json has no mod id or version".to_string(),
                            });
                        let mut enabled = toggle_key.as_ref().map_or(true, |(mod_id, version)| {
                            !is_mod_disabled(&disabled, mod_id, version)
                        });
                        body.row(row_height, |mut row| {
                            row.col(|ui| {
                                let reason = locked.clone().or(toggle_key.clone().err());
                                let checkbox = ui.add_enabled(
                                    reason.is_none(),
                                    egui::Checkbox::without_text(&mut enabled),
                                );
                                if checkbox.changed()
                                    && let Ok((mod_id, version)) = toggle_key
                                {
                                    actions.push(Action::SetModEnabled {
                                        id: instance.id.clone(),
                                        mod_id: mod_id.to_string(),
                                        version: version.to_string(),
                                        enabled,
                                    });
                                }
                                hover_reason(checkbox, reason.as_deref());
                            });
                            row.col(|ui| {
                                let name = match (&m.info, enabled) {
                                    (Err(_), _) => {
                                        RichText::new(icon_text(icon::WARNING, m.name()))
                                            .color(ui.visuals().warn_fg_color)
                                    }
                                    (Ok(_), true) => RichText::new(m.name()),
                                    (Ok(_), false) => RichText::new(m.name()).weak(),
                                };
                                let hover = [
                                    info.and_then(|info| info.mod_id.as_deref()),
                                    Some(m.file_name.as_str()),
                                    info.and_then(|info| info.description.as_deref()),
                                ]
                                .into_iter()
                                .flatten()
                                .collect::<Vec<_>>()
                                .join("\n\n");
                                ui.label(name).on_hover_text(hover);
                            });
                            row.col(|ui| {
                                let version = info.and_then(|info| info.version.as_deref());
                                let newer = state.active_mod_updates().zip(info).and_then(
                                    |(updates, info)| {
                                        updates.newer_version(info.mod_id.as_deref()?, version?)
                                    },
                                );
                                let mod_id = info.and_then(|info| info.mod_id.as_deref());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let (text, hover) = match (version, newer) {
                                        (Some(version), Some(newer)) => (
                                            RichText::new(icon_text(
                                                icon::ARROW_CIRCLE_UP,
                                                version,
                                            ))
                                            .color(ui.visuals().hyperlink_color),
                                            format!(
                                                "update available: {newer}\n{PICK_VERSION_HINT}"
                                            ),
                                        ),
                                        _ => (
                                            RichText::new(version.unwrap_or(EMPTY_CELL)).weak(),
                                            PICK_VERSION_HINT.to_string(),
                                        ),
                                    };
                                    // without an id the ModDB cannot be asked
                                    let Some(mod_id) = mod_id else {
                                        ui.label(text);
                                        return;
                                    };
                                    let label = egui::Label::new(text).sense(egui::Sense::click());
                                    let response = ui
                                        .add(label)
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(hover);
                                    if response.clicked() {
                                        actions.push(Action::PickRelease {
                                            lookup: mod_id.to_string(),
                                            name: m.name().to_string(),
                                        });
                                    }
                                });
                            });
                            row.col(|ui| {
                                let authors =
                                    info.map(|info| info.authors.as_slice()).unwrap_or_default();
                                if authors.is_empty() {
                                    ui.weak(EMPTY_CELL);
                                } else {
                                    let label = egui::Label::new(authors.join(", "))
                                        .truncate()
                                        .show_tooltip_when_elided(false);
                                    ui.add(label).on_hover_text(authors.join("\n"));
                                }
                            });
                        });
                    });
                });
        });
}

fn instance_details(
    ui: &mut Ui,
    state: &AppState,
    instance: &Instance,
    actions: &mut Vec<Action>,
    draft: &mut InstanceDraft,
    client_draft: &mut ClientDraft,
    delete: &mut Option<DeleteConfirm>,
) {
    if draft.id != instance.id {
        *draft = InstanceDraft::from_instance(instance);
    }
    let saved = InstanceDraft::from_instance(instance);
    let saved_client = sync_client_draft(client_draft, instance);
    let install = state.install_of(instance);
    let is_active = state
        .active()
        .is_some_and(|active| active.id == instance.id);
    // the game writes its settings on exit, edits while it runs would be lost or half saved
    let running = state.is_running(&instance.id);
    let changed = *draft != saved;
    let client_changed = client_draft.edit != saved_client;

    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if running {
                ui.weak(icon_text(icon::GAME_CONTROLLER, "running"))
                    .on_hover_text("close the game to edit");
            } else {
                if ui
                    .add_enabled(
                        (changed || client_changed) && !draft.name.trim().is_empty(),
                        egui::Button::new(icon_text(icon::FLOPPY_DISK, "Save")),
                    )
                    .clicked()
                {
                    if changed {
                        actions.push(Action::SaveInstance {
                            id: instance.id.clone(),
                            name: draft.name.trim().to_string(),
                            install_id: draft.install_id.clone(),
                        });
                    }
                    if client_changed && let Some(values) = client_draft.edit {
                        actions.push(Action::SaveClientSettings {
                            id: instance.id.clone(),
                            values,
                        });
                    }
                }
                if ui
                    .add_enabled(
                        changed || client_changed,
                        egui::Button::new(icon_text(icon::ARROW_COUNTER_CLOCKWISE, "Reset")),
                    )
                    .clicked()
                {
                    *draft = saved;
                    client_draft.edit = saved_client;
                }
            }
            ui.add_enabled(
                !running,
                egui::TextEdit::singleline(&mut draft.name)
                    .font(egui::TextStyle::Heading)
                    .hint_text("instance name")
                    .desired_width(f32::INFINITY),
            );
        });
    });
    ui.add_enabled_ui(!running, |ui| {
        details_grid("instance_form_grid").show(ui, |ui| {
            detail_key(ui, "Install");
            ui.horizontal(|ui| install_select(ui, state, draft));
            ui.end_row();
            client_settings_rows(ui, instance, client_draft);
        });
        client_settings_warnings(ui, instance, actions);
    });
    // shown until the user deletes the kept file
    if instance.has_broken_config {
        ui.horizontal(|ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                icon_text(icon::WARNING, "settings were unreadable and reset"),
            )
            .on_hover_text(format!(
                "the old file is kept as {BROKEN_CONFIG_NAME} in the instance folder"
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                // the user marks the reset as resolved, the kept file is no longer needed
                if ui
                    .button(icon_text(icon::CHECK, "Remove broken json"))
                    .on_hover_text(format!("delete {BROKEN_CONFIG_NAME} and hide this warning"))
                    .clicked()
                {
                    actions.push(Action::DeleteBrokenConfig(instance.id.clone()));
                }
            });
        });
    }
    ui.separator();
    ui.horizontal(|ui| {
        ui.label(format!(
            "{} in",
            instance.size.as_deref().unwrap_or(EMPTY_CELL)
        ));
        path_link(ui, &instance.path, actions);
    });
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let can_launch = install.is_some_and(Install::can_launch);
            if play_button(ui, can_launch, running).clicked() {
                actions.push(Action::Launch(instance.id.clone()));
            }
            if ui
                .add_enabled(!is_active, egui::Button::new("Set active"))
                .on_hover_text("use in the toolbar")
                .clicked()
            {
                actions.push(Action::SetActiveInstance(instance.id.clone()));
            }
            // remaining space, keeps delete apart from the other buttons
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if danger_button(ui, !running, "Delete")
                    .on_hover_text("delete the instance with all its data")
                    .on_disabled_hover_text("close the game first")
                    .clicked()
                {
                    *delete = Some(DeleteConfirm {
                        id: instance.id.clone(),
                        typed: String::new(),
                    });
                }
            });
        });
    });
}

/// Follows the file for an untouched draft, returns the saved values.
fn sync_client_draft(draft: &mut ClientDraft, instance: &Instance) -> Option<ClientValues> {
    let current = instance.client.settings().map(ClientSettings::values);
    if draft.edit == current {
        draft.base = current;
    }
    if draft.id != instance.id || draft.edit == draft.base {
        *draft = ClientDraft {
            id: instance.id.clone(),
            base: current,
            edit: current,
        };
    }
    current
}

/// Why the game settings cannot be edited, `None` with a readable file.
fn client_locked_reason(client: &ClientFile) -> Option<String> {
    match client {
        ClientFile::Missing => Some("clientsettings.json will be created on first launch".into()),
        ClientFile::Unreadable(e) => {
            Some(format!("{} unreadable: {e}", client_settings::FILE_NAME))
        }
        ClientFile::Loaded(_) => None,
    }
}

/// Hover text of a control that may be disabled, shown in both states.
fn hover_reason(response: egui::Response, reason: Option<&str>) -> egui::Response {
    match reason {
        Some(reason) => response
            .on_hover_text(reason)
            .on_disabled_hover_text(reason),
        None => response,
    }
}

/// Rows of the game's `clientsettings.json` in the instance grid, disabled without the file.
fn client_settings_rows(ui: &mut Ui, instance: &Instance, draft: &mut ClientDraft) {
    let reason = client_locked_reason(&instance.client);
    let reason = reason.as_deref();
    let enabled = reason.is_none();
    // disabled controls show the defaults without a file
    let mut values = draft.edit.unwrap_or_default();

    detail_key(ui, "Window");
    let mode_name = WINDOW_MODES
        .iter()
        .find(|(mode, _)| *mode == values.window_mode)
        .map_or(format!("unknown ({})", values.window_mode), |(_, name)| {
            name.to_string()
        });
    let mode = ui.add_enabled_ui(enabled, |ui| {
        egui::ComboBox::from_id_salt("client_window_mode")
            .selected_text(mode_name)
            .show_ui(ui, |ui| {
                WINDOW_MODES.iter().for_each(|(mode, name)| {
                    ui.selectable_value(&mut values.window_mode, *mode, *name);
                });
            });
    });
    hover_reason(mode.response, reason);
    ui.end_row();

    detail_key(ui, "Size");
    let size = ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            ui.add(
                egui::DragValue::new(&mut values.screen_width)
                    .range(SCREEN_SIZE_RANGE)
                    .clamp_existing_to_range(false),
            );
            ui.label("\u{d7}");
            ui.add(
                egui::DragValue::new(&mut values.screen_height)
                    .range(SCREEN_SIZE_RANGE)
                    .clamp_existing_to_range(false),
            );
            ui.label("px at GUI scale");
            // in the units of the game's options, written only when changed here
            let mut game_scale = (values.gui_scale * GUI_SCALE_GAME_FACTOR).round() as i64;
            if ui
                .add(
                    egui::DragValue::new(&mut game_scale)
                        .range(GAME_GUI_SCALE_RANGE)
                        .clamp_existing_to_range(false),
                )
                .changed()
            {
                values.gui_scale = game_scale as f64 / GUI_SCALE_GAME_FACTOR;
            }
        });
    });
    hover_reason(size.response, reason);
    ui.end_row();

    detail_key(ui, "Side by side");
    // off only allows one running game in newer versions, the label carries the warning
    let label = match enabled && !values.multiple_instances {
        true => RichText::new(icon_text(icon::WARNING, "allow multiple games at once"))
            .color(ui.visuals().warn_fg_color),
        false => RichText::new("allow multiple games at once"),
    };
    let checkbox = ui.add_enabled(
        enabled,
        egui::Checkbox::new(&mut values.multiple_instances, label),
    );
    match (enabled, values.multiple_instances) {
        (true, false) => {
            checkbox.on_hover_text("multipleInstances is off, only one game can run at a time");
        }
        _ => {
            hover_reason(checkbox, reason);
        }
    }
    ui.end_row();

    if draft.edit.is_some() {
        draft.edit = Some(values);
    }
}

/// Problems of the saved game settings, each line only when it applies.
fn client_settings_warnings(ui: &mut Ui, instance: &Instance, actions: &mut Vec<Action>) {
    let Some(settings) = instance.client.settings() else {
        return;
    };
    let game_scale = (settings.values().gui_scale * GUI_SCALE_GAME_FACTOR).round() as i64;
    if game_scale > GAME_GUI_SCALE_OFFSCREEN {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            icon_text(
                icon::WARNING,
                &format!("GUI scale {game_scale} may push the game menus off screen"),
            ),
        );
    }
    let problems = settings.mod_path_problems(&instance.mods_path());
    if !problems.is_empty() {
        ui.horizontal(|ui| {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                icon_text(icon::WARNING, "modPaths does not match this instance"),
            )
            .on_hover_text(problems.join("\n"));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(icon_text(icon::WRENCH, "Fix"))
                    .on_hover_text("use the game and this instance Mods folder")
                    .clicked()
                {
                    actions.push(Action::FixModPaths(instance.id.clone()));
                }
            });
        });
    }
}

/// Confirmation window for deleting an instance, returns true to close it.
/// Delete is enabled once the typed text matches the instance name.
fn delete_instance_modal(
    ui: &Ui,
    state: &AppState,
    actions: &mut Vec<Action>,
    confirm: &mut DeleteConfirm,
) -> bool {
    let Some(instance) = state.instances.get(&confirm.id) else {
        return true;
    };
    let running = state.is_running(&instance.id);
    let can_delete = !running && confirm.typed == instance.name;
    let mut delete = false;
    let mut cancel = false;
    let modal = egui::Modal::new(egui::Id::unique("delete_instance")).show(ui.ctx(), |ui| {
        ui.set_width(DELETE_MODAL_WIDTH);
        ui.heading(icon_text(icon::TRASH, "Delete instance"));
        ui.colored_label(
            ui.visuals().error_fg_color,
            icon_text(
                icon::WARNING,
                "This permanently deletes all data of this instance: saves, mods, \
                 screenshots and settings. It cannot be undone.",
            ),
        );
        ui.separator();
        details_grid("delete_instance_grid").show(ui, |ui| {
            detail_key(ui, "Name");
            ui.strong(&instance.name);
            ui.end_row();
            detail_key(ui, "Path");
            ui.add(egui::Label::new(instance.path.display().to_string()).truncate());
            ui.end_row();
            detail_key(ui, "Size");
            ui.label(instance.size.as_deref().unwrap_or(EMPTY_CELL));
            ui.end_row();
        });
        if running {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                icon_text(icon::GAME_CONTROLLER, "the game is running, close it first"),
            );
        }
        ui.separator();
        ui.label(format!("Type \"{}\" to confirm:", instance.name));
        let input = ui.add(
            egui::TextEdit::singleline(&mut confirm.typed)
                .hint_text(&instance.name)
                .desired_width(f32::INFINITY),
        );
        if ui.memory(|memory| memory.focused().is_none()) {
            input.request_focus();
        }
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                delete = danger_button(ui, can_delete, "Delete").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
    });
    if delete {
        actions.push(Action::DeleteInstance(instance.id.clone()));
    }
    delete || cancel || modal.should_close()
}

/// Install picker for the draft with the colored status of the picked install.
fn install_select(ui: &mut Ui, state: &AppState, draft: &mut InstanceDraft) {
    let mut installs: Vec<&String> = state.installs.keys().collect();
    installs.sort_by(|a, b| cmp_names(a, b));
    egui::ComboBox::from_id_salt("instance_install")
        .selected_text(draft.install_id.as_deref().unwrap_or(NO_INSTALL))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut draft.install_id, None, NO_INSTALL);
            installs.into_iter().for_each(|id| {
                ui.selectable_value(&mut draft.install_id, Some(id.clone()), id);
            });
        });
    match draft.install_id.as_ref().map(|id| state.installs.get(id)) {
        Some(Some(install)) => {
            let (status, color) = install_status(ui.visuals(), &install.state);
            ui.colored_label(color, status);
        }
        Some(None) => {
            ui.colored_label(ui.visuals().error_fg_color, "install not found");
        }
        None => {}
    }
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
                        if ui.link(date).on_hover_text(&entry.link).clicked() {
                            open_target(&entry.link, actions);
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

fn settings(
    ui: &mut Ui,
    state: &AppState,
    actions: &mut Vec<Action>,
    cache_max_age_days: &mut u64,
) {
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

        ui.label("Log level");
        let mut level = state.settings.log_level;
        egui::ComboBox::from_id_salt("log_level")
            .selected_text(level.as_str())
            .show_ui(ui, |ui| {
                log::LevelFilter::iter().for_each(|option| {
                    ui.selectable_value(&mut level, option, option.as_str());
                });
            });
        if level != state.settings.log_level {
            actions.push(Action::SetLogLevel(level));
        }
        ui.end_row();

        ui.label("Layout");
        if ui.button("Reset tabs").clicked() {
            actions.push(Action::ResetLayout);
        }
        ui.end_row();
    });

    ui.separator();
    ui.strong("Download cache");
    ui.horizontal(|ui| {
        match &state.cache_size {
            Some(size) => ui.label(format!("{size} in")),
            None => ui.weak("empty,"),
        };
        path_link(ui, &crate::vs::cache_dir(), actions);
    });
    // deleting while an install runs could remove the archive in use
    let can_clear = !state.is_installing() && state.cache_size.is_some();
    ui.add_enabled_ui(can_clear, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label("Older than");
            ui.add(
                egui::DragValue::new(cache_max_age_days)
                    .range(CACHE_MAX_AGE_RANGE)
                    .suffix(" days"),
            );
            if ui.button("Delete").clicked() {
                actions.push(Action::ClearCache(Some(*cache_max_age_days)));
            }
            ui.separator();
            if ui.button("Delete all").clicked() {
                actions.push(Action::ClearCache(None));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::client_settings::FILE_NAME;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn app_icon_decodes() {
        assert!(eframe::icon_data::from_png_bytes(APP_ICON_PNG).is_ok());
    }

    /// fraction of a split of Instances and Installs side by side, `width` wide
    fn clamped_fraction(fraction: f32, width: f32) -> Option<f32> {
        let mut tree = Tree::new(vec![Tab::Instances]);
        tree.split_right(NodeIndex::root(), fraction, vec![Tab::Installs]);
        let size = egui::vec2(width, INSTANCES_MIN_SIZE.y);
        tree[NodeIndex::root()].set_rect(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        clamp_splits(&mut tree);
        match &tree[NodeIndex::root()] {
            Node::Horizontal(split) => Some(split.fraction),
            _ => None,
        }
    }

    #[test]
    fn splits_keep_tab_min_sizes() {
        let width = 1000.0;
        let max_fraction = 1.0 - INSTALLS_MIN_SIZE.x / width;
        assert_eq!(clamped_fraction(0.95, width), Some(max_fraction));
        assert_eq!(clamped_fraction(0.7, width), Some(0.7));
        // too small for both, shared by their minimum sizes
        let shared = INSTANCES_MIN_SIZE.x / (INSTANCES_MIN_SIZE.x + INSTALLS_MIN_SIZE.x);
        assert_eq!(clamped_fraction(0.5, 100.0), Some(shared));
        // before the first frame the rect is empty
        assert_eq!(clamped_fraction(0.95, 0.0), Some(0.95));
    }

    #[test]
    fn split_at_exact_min_width_does_not_panic() {
        // with 250 and 400 the upper bound rounded below the lower one
        let (left, right) = (INSTALLS_MIN_SIZE, INSTANCES_MIN_SIZE);
        let mut tree = Tree::new(vec![Tab::Installs]);
        tree.split_right(NodeIndex::root(), 0.5, vec![Tab::Instances]);
        let size = egui::vec2(left.x + right.x, INSTANCES_MIN_SIZE.y);
        tree[NodeIndex::root()].set_rect(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        clamp_splits(&mut tree);
        let fraction = match &tree[NodeIndex::root()] {
            Node::Horizontal(split) => Some(split.fraction),
            _ => None,
        };
        assert_eq!(fraction, Some(left.x / size.x));
    }

    #[test]
    fn client_draft_follows_file_until_edited() -> TestResult {
        let cwd = tempfile::tempdir()?;
        let mut instance = Instance::create(cwd.path(), "a".to_string(), None);
        std::fs::create_dir_all(&instance.path)?;
        let mut write_width = |width: i64| -> std::io::Result<Instance> {
            let json = format!(r#"{{ "intSettings": {{ "screenWidth": {width} }} }}"#);
            std::fs::write(instance.path.join(FILE_NAME), json)?;
            instance.client = ClientFile::load(&instance.path);
            Ok(instance.clone())
        };
        let width = |values: Option<ClientValues>| values.map(|values| values.screen_width);
        let mut draft = ClientDraft::default();

        sync_client_draft(&mut draft, &write_width(1000)?);
        assert_eq!(width(draft.edit), Some(1000));

        // an edit survives changes of the file
        draft.edit = draft.edit.map(|values| ClientValues {
            screen_width: 1500,
            ..values
        });
        sync_client_draft(&mut draft, &write_width(1200)?);
        assert_eq!(
            (width(draft.base), width(draft.edit)),
            (Some(1000), Some(1500))
        );

        // saved, the draft is untouched again and follows the file
        sync_client_draft(&mut draft, &write_width(1500)?);
        assert_eq!(width(draft.base), Some(1500));
        sync_client_draft(&mut draft, &write_width(800)?);
        assert_eq!(width(draft.edit), Some(800));
        Ok(())
    }
}
