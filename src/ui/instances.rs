use crate::core::install::Install;
use crate::core::instance::Instance;
use crate::ui::components::*;
use freya::i18n::tid;
use freya::icons::lucide;
use freya::prelude::*;
use freya::router::RouterContext;

#[derive(PartialEq)]
pub struct Instances;

impl Component for Instances {
    fn render(&self) -> impl IntoElement {
        let instances = use_consume::<State<Vec<Instance>>>();
        let mut selected_instance_idx = use_consume::<State<usize>>();
        let mut show_add = use_state(|| false);

        let on_add = move |_: Event<PressEventData>| show_add.set(true);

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
                        ScrollView::new().children(instances.read().iter().enumerate().map(
                            |(i, instance)| {
                                let on_open_folder = {
                                    let instance_path = instance.path.clone();
                                    move |_: Event<PressEventData>| {
                                        if let Err(e) = open::that(&instance_path) {
                                            log::error!("failed open path: {}", e)
                                        };
                                    }
                                };
                                let on_manage = {
                                    let edit_target = super::app::Route::InstanceEdit {
                                        instance_id: instance.id.clone(),
                                    };
                                    move |_: Event<PressEventData>| {
                                        selected_instance_idx.set(i);
                                        let _ = RouterContext::get().push(edit_target.clone());
                                    }
                                };

                                TableRow::new()
                                    .key(&instance.id)
                                    .child(cell_fix(Alignment::Center).child(instance.name.clone()))
                                    .child(
                                        cell_fix(Alignment::Center).child(
                                            instance
                                                .install_id
                                                .clone()
                                                .unwrap_or_else(|| "—".to_string()),
                                        ),
                                    )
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
                            },
                        )),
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
        let mut instances = use_consume::<State<Vec<Instance>>>();

        let installs = use_consume::<State<Vec<Install>>>();
        let mut selected_install_idx: State<Option<usize>> = use_state(|| None);

        let on_close: EventHandler<()> = (move |_| {
            open.set(false);
            name.set(String::new());
            selected_install_idx.set(None);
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
                if instances.peek().iter().any(|i| i.id == instance.id) {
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
                instances.write().push(instance);

                // reset
                open.set(false);
                name.set(String::new());
                selected_install_idx.set(None);
            })
            .into();
        let on_clear_install = move |_: Event<PressEventData>| selected_install_idx.set(None);
        let on_cancel = {
            let on_close = on_close.clone();
            move |_: Event<PressEventData>| on_close.call(())
        };
        let on_create = move |_: Event<PressEventData>| {
            let current_name = name.peek().clone();
            let install_id = selected_install_idx
                .peek()
                .and_then(|i| installs.peek().get(i).map(|install| install.id.clone()));
            on_submit.call((current_name, install_id));
        };

        let label_width = Size::px(100.0);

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
                                                        selected_install_idx.read().map_or(
                                                            "--".into_element(),
                                                            |i| {
                                                                installs.peek().get(i).map_or(
                                                                    "---".into_element(),
                                                                    |si| {
                                                                        install_widget(si)
                                                                            .into_element()
                                                                    },
                                                                )
                                                            },
                                                        ),
                                                    )
                                                    .children(
                                                        installs.read().iter().enumerate().map(
                                                            |(i, install)| {
                                                                let on_select_install =
                                                                    move |_: Event<PressEventData>| {
                                                                        selected_install_idx
                                                                            .set(Some(i))
                                                                    };

                                                                MenuItem::new()
                                                                    .key(&install.id)
                                                                    .selected(
                                                                        selected_install_idx()
                                                                            == Some(i),
                                                                    )
                                                                    .on_press(on_select_install)
                                                                    .child(install_widget(install))
                                                            },
                                                        ),
                                                    ),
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
                            .child(
                                Button::new()
                                    .on_press(on_cancel)
                                    .child(tid!("cancel")),
                            )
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
