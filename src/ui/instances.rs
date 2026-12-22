use crate::core::instance::Instance;
use crate::ui::components::*;
use crate::ui::state::AppChannel;
use freya::i18n::tid;
use freya::icons::lucide;
use freya::prelude::*;
use freya::radio::use_radio;
use freya::router::RouterContext;

#[derive(PartialEq)]
pub struct Instances;

impl Component for Instances {
    fn render(&self) -> impl IntoElement {
        let radio = use_radio(AppChannel::Instances);
        let mut show_add = use_state(|| false);

        let on_add = move |_: Event<PressEventData>| show_add.set(true);

        let state = radio.read();

        flex_rect(Direction::Vertical, SPACING_MD)
            .theme_background()
            .padding(SPACING_SM)
            .child(
                rect()
                    .content(Content::Flex)
                    .horizontal()
                    .spacing(SPACING_SM)
                    .child(
                        label()
                            .font_weight(FontWeight::BOLD)
                            .title()
                            .text(tid!("instances_header")),
                    )
                    .child(rect().width(Size::flex(1.0)))
                    .child(Button::new().on_press(on_add).child(tid!("add_instance"))),
            )
            .child(
                Table::new()
                    .column_widths([
                        Size::flex(1.3),
                        Size::flex(1.0),
                        Size::px(110.0),
                        Size::px(110.0),
                    ])
                    .child(
                        TableRow::new()
                            .child(
                                cell_fix(Alignment::Center).child(
                                    label()
                                        .font_weight(FontWeight::BOLD)
                                        .text(tid!("instance_name")),
                                ),
                            )
                            .child(
                                cell_fix(Alignment::Center).child(
                                    label()
                                        .font_weight(FontWeight::BOLD)
                                        .text(tid!("install_id")),
                                ),
                            )
                            .child(
                                cell_fix(Alignment::Center).child(
                                    label().font_weight(FontWeight::BOLD).text(tid!("size")),
                                ),
                            )
                            .child(cell_fix(Alignment::Center).child(
                                label().font_weight(FontWeight::BOLD).text(tid!("actions")),
                            )),
                    )
                    .child(
                        ScrollView::new().children(state.instances.iter().map(|instance| {
                            let on_open_folder = {
                                let instance_path = instance.path.clone();
                                move |_: Event<PressEventData>| {
                                    if let Err(e) = open::that(&instance_path) {
                                        log::error!("failed open path: {}", e)
                                    };
                                }
                            };
                            let on_manage = {
                                let instance_id = instance.id.clone();
                                let mut radio = radio;
                                move |_: Event<PressEventData>| {
                                    radio.write().selected_instance = Some(instance_id.clone());
                                    let _ = RouterContext::get().push(
                                        super::app::Route::InstanceEdit {
                                            instance_id: instance_id.clone(),
                                        },
                                    );
                                }
                            };

                            let install_elem = state.install_of(instance).map_or_else(
                                || "—".into_element(),
                                |install| install_widget(install).into_element(),
                            );

                            TableRow::new()
                                .key(&instance.id)
                                .child(cell_fix(Alignment::Center).child(instance.name.clone()))
                                .child(cell_fix(Alignment::Center).child(install_elem))
                                .child(cell_fix(Alignment::Center).child(
                                    instance.size.clone().unwrap_or_else(|| "—".to_string()),
                                ))
                                .child(
                                    cell_fix(Alignment::Center)
                                        .spacing(SPACING_XS)
                                        .child(
                                            icon_button(Size::px(16.0), lucide::folder_open())
                                                .flat()
                                                .on_press(on_open_folder),
                                        )
                                        .child(
                                            icon_button(Size::px(16.0), lucide::bolt())
                                                .flat()
                                                .on_press(on_manage),
                                        )
                                        .child("todo"),
                                )
                        })),
                    ),
            )
            .child(AddInstancePopup { show: show_add })
    }
}

#[derive(PartialEq)]
struct AddInstancePopup {
    show: State<bool>,
}

impl Component for AddInstancePopup {
    fn render(&self) -> impl IntoElement {
        let mut open = self.show;
        let mut name = use_state(String::new);
        let mut radio = use_radio(AppChannel::Instances);
        let mut selected_install = use_state(|| None::<String>);

        let on_close: EventHandler<()> = (move |_| {
            open.set(false);
            name.set(String::new());
            selected_install.set(None);
        })
        .into();

        let on_submit: EventHandler<(String, Option<String>)> =
            (move |(raw_name, install_id): (String, Option<String>)| {
                //TODO: display error in UI, show if name cannot be used -> input on_validation
                let new_name = raw_name.trim().to_string();
                if new_name.is_empty() {
                    return;
                }

                let Ok(cwd) = std::env::current_dir() else {
                    log::error!("failed to get current dir, cannot save instance");
                    return;
                };

                let mut instance = Instance::create(&cwd, new_name, install_id);
                if radio.read().instance(&instance.id).is_some() {
                    log::warn!(
                        "instance `{}` already exists, not adding a duplicate",
                        instance.id
                    );
                    return;
                }

                if let Err(e) = instance.save() {
                    log::error!("failed to save instance `{}`: {}", instance.id, e);
                    return;
                }

                instance.reload();
                radio.write().instances.push(instance);

                // reset
                open.set(false);
                name.set(String::new());
                selected_install.set(None);
            })
            .into();
        let on_clear_install = move |_: Event<PressEventData>| selected_install.set(None);
        let on_cancel = {
            let on_close = on_close.clone();
            move |_: Event<PressEventData>| on_close.call(())
        };
        let on_create = move |_: Event<PressEventData>| {
            let current_name = name.peek().clone();
            let install_id = selected_install.peek().clone();
            on_submit.call((current_name, install_id));
        };

        let label_width = Size::px(100.0);
        let state = radio.read();
        let selected_install_id = selected_install.read().clone();

        Popup::new()
            .width(Size::px(450.0))
            .on_close_request(on_close.clone())
            .maybe(open(), |popup| {
                popup
                    .child(PopupTitle::new(tid!("add_instance_title")))
                    .child(
                        PopupContent::new().child(
                            flex_rect(Direction::Vertical, SPACING_MD)
                                .child(form_row(
                                    &label_width,
                                    tid!("instance_name"),
                                    Input::new(name)
                                        .width(Size::flex(1.0))
                                        .auto_focus(true)
                                        .placeholder(tid!("instance_name")),
                                ))
                                .child(form_row(
                                    &label_width,
                                    tid!("install_id"),
                                    flex_rect(Direction::Horizontal, SPACING_SM)
                                        .width(Size::flex(1.0))
                                        .child(
                                            // need a proper flex that shinks for the X button
                                            rect().width(Size::flex(1.0)).child(
                                                Select::new()
                                                    // fill the parent fully
                                                    .width(Size::fill())
                                                    .selected_item(
                                                        selected_install_id
                                                            .as_deref()
                                                            .and_then(|id| state.install(id))
                                                            .map_or_else(
                                                                || "--".into_element(),
                                                                |install| {
                                                                    install_widget(install)
                                                                        .into_element()
                                                                },
                                                            ),
                                                    )
                                                    .children(state.installs.iter().map(
                                                        |install| {
                                                            let on_select_install = {
                                                                let install_id = install.id.clone();
                                                                move |_: Event<PressEventData>| {
                                                                    selected_install.set(Some(
                                                                        install_id.clone(),
                                                                    ))
                                                                }
                                                            };

                                                            MenuItem::new()
                                                                .key(&install.id)
                                                                .selected(
                                                                    selected_install_id.as_ref()
                                                                        == Some(&install.id),
                                                                )
                                                                .on_press(on_select_install)
                                                                .child(install_widget(install))
                                                        },
                                                    )),
                                            ),
                                        )
                                        .child(
                                            icon_button(Size::px(24.0), lucide::x())
                                                .on_press(on_clear_install),
                                        ),
                                )),
                        ),
                    )
                    .child(
                        PopupButtons::new()
                            .child(Button::new().on_press(on_cancel).child(tid!("cancel")))
                            .child(
                                Button::new()
                                    .filled()
                                    .on_press(on_create)
                                    .child(tid!("create")),
                            ),
                    )
            })
    }
}
