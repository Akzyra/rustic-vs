use crate::core::install::{Install, State};
use eframe::egui::{Button, Color32, Response, RichText, Ui};
use egui_phosphor::regular as icon;
use std::path::Path;

const PLAY_FILL: Color32 = Color32::from_rgb(160, 0, 143);
const PLAY_TEXT: Color32 = Color32::WHITE;

pub fn icon_text(icon: &str, text: &str) -> String {
    format!("{icon} {text}")
}

pub fn scale_ui(ui: &mut Ui, font_scale: f32, spacing_scale: f32) {
    let style = ui.style_mut();
    style
        .text_styles
        .values_mut()
        .for_each(|font| font.size *= font_scale);
    style.spacing.button_padding *= spacing_scale;
    style.spacing.item_spacing *= spacing_scale;
    style.spacing.interact_size *= font_scale;
}

pub fn play_button(ui: &mut Ui, enabled: bool) -> Response {
    let text = RichText::new(icon_text(icon::PLAY, "Play"))
        .strong()
        .color(PLAY_TEXT);
    ui.add_enabled(enabled, Button::new(text).fill(PLAY_FILL))
}

/// Button that opens `path` in the system file browser, disabled if it does not exist.
pub fn open_button(ui: &mut Ui, text: &str, path: Option<&Path>) -> Response {
    let path = path.filter(|path| path.exists());
    let response = ui.add_enabled(
        path.is_some(),
        Button::new(icon_text(icon::FOLDER_OPEN, text)),
    );
    if response.clicked()
        && let Some(path) = path
        && let Err(e) = open::that(path)
    {
        log::error!("opening `{}` failed: {e}", path.display());
    }
    response
}

/// Install id colored by install state, details on hover.
/// `show_version` display game version as small text if not part of id.
pub fn install_label(ui: &mut Ui, install: &Install, show_version: bool) -> Response {
    let visuals = ui.visuals();
    let (detail, color, version) = match &install.state {
        State::Valid { game_version } => (
            format!("v{game_version}"),
            visuals.text_color(),
            Some(game_version.as_str()),
        ),
        State::UnknownVersion => ("unknown version".to_string(), visuals.warn_fg_color, None),
        State::MissingExecutable => (
            "missing executable".to_string(),
            visuals.error_fg_color,
            None,
        ),
    };
    let response = ui.colored_label(color, &install.id).on_hover_text(&detail);
    if show_version && version.is_some_and(|version| !install.id.contains(version)) {
        ui.small(detail);
    }
    response
}
