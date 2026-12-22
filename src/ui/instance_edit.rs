use crate::ui::components::*;
use crate::ui::state::AppChannel;
use freya::i18n::tid;
use freya::prelude::*;
use freya::radio::use_radio;

#[derive(PartialEq)]
pub struct InstanceEdit {
    pub instance_id: String,
}

impl Component for InstanceEdit {
    fn render(&self) -> impl IntoElement {
        let radio = use_radio(AppChannel::Instances);

        let state = radio.read();
        let Some(instance) = state.instance(&self.instance_id) else {
            return main_rect(tid!("instance_not_found", id: self.instance_id.clone()));
        };
        let install = state
            .install_of(instance)
            .map_or_else(|| "—".to_string(), |install| install.id.clone());

        main_rect(tid!("instance_edit_header", name: instance.name.clone()))
            .child(format!("install: {install}"))
            .child("todo: add this..")
    }
}
