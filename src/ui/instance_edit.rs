use crate::ui::components::*;
use crate::ui::state::AppChannel;
use freya::i18n::tid;
use freya::icons::lucide;
use freya::prelude::*;
use freya::radio::use_radio;
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(PartialEq)]
pub struct InstanceEdit {
    pub instance_id: String,
}

impl Component for InstanceEdit {
    fn render(&self) -> impl IntoElement {
        let radio = use_radio(AppChannel::Instances);

        let state = radio.read();
        if state.instance(&self.instance_id).is_none() {
            // TODO: better error, not main_rect
            return main_rect(tid!("instance_not_found", id: self.instance_id.clone()));
        };

        flex_rect(Direction::Vertical, SPACING_MD)
            .theme_background()
            .padding(SPACING_SM)
            .height(Size::fill())
            .child(InstanceSummary::new(self.instance_id.clone()))
            .child(
                // placeholder for the mod table
                Card::new()
                    .width(Size::fill())
                    .height(Size::flex(1.0))
                    .outline()
                    .center()
                    .child("todo: mods"),
            )
    }
}

#[derive(PartialEq)]
struct InstanceSummary {
    instance_id: String,
    key: DiffKey,
}

impl InstanceSummary {
    fn new(instance_id: String) -> Self {
        Self {
            instance_id,
            key: DiffKey::None,
        }
    }
}

impl KeyExt for InstanceSummary {
    fn key_mut(&mut self) -> &mut DiffKey {
        &mut self.key
    }
}

impl Component for InstanceSummary {
    fn render(&self) -> impl IntoElement {
        let mut radio = use_radio(AppChannel::Instances);
        let mut is_edit = use_state(|| false);
        let mut draft_name = use_state(String::new);
        let mut draft_install_id = use_state(|| None::<String>);

        let (saved_name, saved_install_id) = radio
            .read()
            .instance(&self.instance_id)
            .map(|instance| (instance.name.clone(), instance.install_id.clone()))
            .unwrap_or_default();

        let on_edit = {
            let saved_name = saved_name.clone();
            let saved_install_id = saved_install_id.clone();
            move |_: Event<PressEventData>| {
                draft_name.set(saved_name.clone());
                draft_install_id.set(saved_install_id.clone());
                is_edit.set(true);
            }
        };
        let on_cancel = move |_: Event<PressEventData>| is_edit.set(false);
        let on_save = {
            let instance_id = self.instance_id.clone();
            move |_: Event<PressEventData>| {
                //TODO: show validation/save errors in UI
                let name = draft_name.peek().trim().to_string();
                if name.is_empty() {
                    return;
                }
                let install_id = draft_install_id.peek().clone();

                let mut state = radio.write();
                let Some(instance) = state.instance_mut(&instance_id) else {
                    log::error!("instance `{instance_id}` vanished while editing");
                    return;
                };
                let mut updated = instance.clone();
                updated.name = name;
                updated.install_id = install_id;
                if let Err(e) = updated.save() {
                    log::error!("failed to save instance `{instance_id}`: {e}");
                    return;
                }
                *instance = updated;
                drop(state);

                is_edit.set(false);
            }
        };

        let editing = is_edit();
        let state = radio.read();

        // show info for selected in edit mode
        let install_id = if editing {
            draft_install_id.read().clone()
        } else {
            saved_install_id
        };
        let install = install_id.as_deref().and_then(|id| state.install(id));

        let name_elem = if editing {
            Input::new(draft_name)
                .placeholder(tid!("instance_name"))
                .width(Size::flex(1.0))
                .into_element()
        } else {
            label()
                .title()
                .font_weight(FontWeight::BOLD)
                .text(saved_name)
                .into_element()
        };

        let install_elem = if editing {
            install_select(&state.installs, draft_install_id).into_element()
        } else {
            install.map_or_else(
                || "—".into_element(),
                |install| install_widget(install).into_element(),
            )
        };

        let buttons = if editing {
            let can_save = !draft_name.read().trim().is_empty();
            flex_rect(Direction::Horizontal, SPACING_XS)
                .child(
                    icon_button(Size::px(21.0), lucide::check())
                        .filled()
                        .enabled(can_save)
                        .on_press(on_save),
                )
                .child(icon_button(Size::px(21.0), lucide::x()).on_press(on_cancel))
        } else {
            flex_rect(Direction::Horizontal, SPACING_XS)
                .child(icon_button(Size::px(21.0), lucide::pencil()).on_press(on_edit))
        };

        flex_rect(Direction::Vertical, SPACING_MD)
            .width(Size::fill())
            .child(
                flex_rect(Direction::Horizontal, SPACING_MD)
                    .cross_align(Alignment::Center)
                    .width(Size::flex(1.0))
                    .child(rect().width(Size::flex(1.0)).child(name_elem))
                    .child(rect().width(Size::px(200.)).child(install_elem))
                    .child(buttons),
            )
            .child(
                //TODO: two column of key-value displays
                Card::new()
                    .width(Size::fill())
                    .outline()
                    .child(
                        flex_rect(Direction::Horizontal, SPACING_XS)
                            .width(Size::flex(1.0))
                            .child("TODO: Mod Count"),
                    )
                    .child(
                        flex_rect(Direction::Horizontal, SPACING_XS)
                            .width(Size::flex(1.0))
                            .child("TODO: who knowns"),
                    )
                    .child(
                        flex_rect(Direction::Horizontal, SPACING_XS)
                            .width(Size::flex(1.0))
                            .child("TODO: ..."),
                    ),
            )
    }

    fn render_key(&self) -> DiffKey {
        // reset view/render on instance switch
        let key = self.key.clone().or(self.default_key());
        let mut hasher = DefaultHasher::new();
        (&key, &self.instance_id).hash(&mut hasher);
        let combined = hasher.finish();

        match key {
            DiffKey::DefaultU64(_) => DiffKey::DefaultU64(combined),
            _ => DiffKey::U64(combined),
        }
    }
}
