use crate::core::install::load_installs;
use crate::core::instance::load_instances;
use crate::core::settings::load_settings;
use crate::core::utils::launch_game;
use crate::ui::components::*;
use crate::ui::get_theme;
use crate::ui::state::{AppChannel, AppState};
use crate::vs::api::load_versions;
use freya::i18n::*;
use freya::icons::lucide;
use freya::prelude::*;
use freya::radio::*;
use freya::router::*;

pub fn app() -> impl IntoElement {
    use_init_i18n(|| {
        I18nConfig::new(langid!("en-US")).with_locale(Locale::new_static(
            langid!("en-US"),
            include_str!("../../i18n/en-US.ftl"),
        ))
    });
    let cwd = std::env::current_dir().expect("CWD must exist");
    let settings = load_settings(&cwd);

    use_init_theme(|| get_theme(&settings.theme));

    let mut station = use_init_radio_station::<AppState, AppChannel>(|| {
        AppState::new(settings, load_installs(&cwd), load_instances(&cwd))
    });

    use_future(move || async move {
        match load_versions().await {
            Ok(dl) => {
                station.write_channel(AppChannel::Downloads).downloads = dl;
            }
            Err(e) => {
                log::error!("Failed to load versions: {}", e);
            }
        }
    });

    Router::<Route>::new(|| RouterConfig::default().with_initial_path(Route::News))
}

#[derive(Routable, Clone, PartialEq, Hash)]
pub(super) enum Route {
    #[layout(Layout)]
    #[route("/")]
    News,
    #[route("/versions")]
    Installs,
    #[route("/instances")]
    Instances,
    #[route("/settings")]
    Settings,
    #[route("/edit/:instance_id")]
    InstanceEdit { instance_id: String },
}

// implementations for Route enum
use crate::ui::installs::Installs;
use crate::ui::instance_edit::InstanceEdit;
use crate::ui::instances::Instances;
use crate::ui::news::News;
use crate::ui::settings::Settings;

#[derive(PartialEq)]
struct Layout;

impl Component for Layout {
    fn render(&self) -> impl IntoElement {
        let radio = use_radio(AppChannel::Instances);

        let on_launch = move |_: Event<PressEventData>| {
            let state = radio.read();
            let Some(instance) = state.selected() else {
                log::warn!("launch failed: no instance selected");
                return;
            };
            let Some(install) = state.install_of(instance) else {
                log::warn!(
                    "launch failed: instance `{}` install `{:?}` not found",
                    instance.id,
                    instance.install_id
                );
                return;
            };

            match launch_game(&install.path, &instance.path) {
                Ok(pid) => log::info!("started game process {}", pid),
                Err(e) => log::error!("failed to launch: {}", e),
            }
        };

        let state = radio.read();
        let selected_instance = state.selected();
        let selected_id = selected_instance.map(|inst| inst.id.clone());

        rect()
            .theme_color()
            .theme_background()
            .native_router()
            .content(Content::Flex)
            .horizontal()
            .child(
                rect()
                    .content(Content::Flex)
                    .spacing(SPACING_SM)
                    .padding(SPACING_SM)
                    .vertical()
                    .width(Size::px(240.0))
                    .height(Size::fill())
                    .background(get_theme_or_default().read().colors.surface_tertiary)
                    .child(sidebar_link(
                        Route::News,
                        lucide::rss(),
                        tid!("menu_news"),
                        tid!("menu_news_tt"),
                    ))
                    .child(sidebar_link(
                        Route::Installs,
                        lucide::boxes(),
                        tid!("menu_installs"),
                        tid!("menu_installs_tt"),
                    ))
                    .child(sidebar_link(
                        Route::Instances,
                        lucide::folder_cog(),
                        tid!("menu_instances"),
                        tid!("menu_instances_tt"),
                    ))
                    .child(sidebar_link(
                        Route::Settings,
                        lucide::settings(),
                        tid!("menu_settings"),
                        tid!("menu_settings_tt"),
                    ))
                    .child(rect().height(Size::flex(1.)))
                    .child(
                        Select::new()
                            .width(Size::flex(1.0))
                            // TODO: custom element for instance in menu and selected
                            .selected_item(
                                selected_instance
                                    .as_ref()
                                    .map_or_else(|| "—".to_string(), |inst| inst.name.clone()),
                            )
                            .children(state.instances.iter().map(|inst| {
                                let on_select_instance = {
                                    let instance_id = inst.id.clone();
                                    let mut radio = radio;
                                    move |_: Event<PressEventData>| {
                                        radio.write().selected_instance = Some(instance_id.clone());

                                        // update edit view if active
                                        let rc = RouterContext::get();
                                        if let Route::InstanceEdit { .. } = rc.current() {
                                            let _ = rc.push(Route::InstanceEdit {
                                                instance_id: instance_id.clone(),
                                            });
                                        };
                                    }
                                };

                                MenuItem::new()
                                    .key(&inst.id)
                                    .selected(selected_id.as_ref() == Some(&inst.id))
                                    .on_press(on_select_instance)
                                    .child(inst.name.clone())
                            })),
                    )
                    .maybe_child(selected_instance.as_ref().map(|inst| {
                        sidebar_link(
                            Route::InstanceEdit {
                                instance_id: inst.id.clone(),
                            },
                            lucide::bolt(),
                            tid!("menu_instance_edit"),
                            tid!("menu_instance_edit_tt"),
                        )
                    }))
                    .child(
                        Button::new()
                            .height(Size::px(56.0))
                            .width(Size::Fill)
                            .filled()
                            .enabled(selected_instance.is_some())
                            .on_press(on_launch)
                            .child(if let Some(selected_instance) = selected_instance {
                                tid!("play", name: selected_instance.name.clone())
                            } else {
                                tid!("no_instance_selected")
                            }),
                    ),
            )
            .child(
                rect()
                    .theme_background()
                    .theme_color()
                    .content(Content::Flex)
                    .vertical()
                    .padding(SPACING_SM)
                    .spacing(SPACING_SM)
                    .width(Size::fill())
                    .height(Size::fill())
                    .child(Outlet::<Route>::new()),
            )
    }
}
