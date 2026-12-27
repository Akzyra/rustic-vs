use crate::core::install::{Install, State};
use eframe::egui::{Button, Color32, Response, RichText, Ui, Visuals};
use egui_phosphor::regular as icon;
use std::path::Path;

const PLAY_FILL: Color32 = Color32::from_rgb(160, 0, 143);
const PLAY_TEXT: Color32 = Color32::WHITE;
const DELETE_TEXT: Color32 = Color32::WHITE;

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
pub fn open_button(ui: &mut Ui, label: &str, path: Option<&Path>) -> Response {
    let path = path.filter(|path| path.exists());
    let response = ui.add_enabled(path.is_some(), Button::new(label));
    if response.clicked()
        && let Some(path) = path
        && let Err(e) = open::that(path)
    {
        log::error!("opening `{}` failed: {e}", path.display());
    }
    response
}

/// Link showing `path`, opens it in the system file browser. Full path on hover.
pub fn path_link(ui: &mut Ui, path: &Path) -> Response {
    let response = ui
        .link(icon_text(icon::FOLDER_OPEN, &path.display().to_string()))
        .on_hover_text(path.display().to_string());
    if response.clicked()
        && let Err(e) = open::that(path)
    {
        log::error!("opening `{}` failed: {e}", path.display());
    }
    response
}

/// Icon button for destructive actions, filled with the error color.
pub fn delete_button(ui: &mut Ui) -> Response {
    let text = RichText::new(icon::TRASH).color(DELETE_TEXT);
    ui.add(Button::new(text).fill(ui.visuals().error_fg_color))
}

pub fn game_version(install: &Install) -> Option<&str> {
    match &install.state {
        State::Valid { game_version } => Some(game_version),
        _ => None,
    }
}

/// Status text and color of an install state.
pub fn install_status(visuals: &Visuals, state: &State) -> (&'static str, Color32) {
    match state {
        State::Valid { .. } => ("ok", visuals.text_color()),
        State::UnknownVersion => ("unknown version", visuals.warn_fg_color),
        State::MissingExecutable => ("missing executable", visuals.error_fg_color),
    }
}

/// Install id colored by install state, details on hover.
/// `show_version` display game version as small text if not part of id.
pub fn install_label(ui: &mut Ui, install: &Install, show_version: bool) -> Response {
    let (status, color) = install_status(ui.visuals(), &install.state);
    let version = game_version(install);
    let detail = version.map_or(status.to_string(), |version| format!("v{version}"));
    let response = ui.colored_label(color, &install.id).on_hover_text(&detail);
    if show_version && version.is_some_and(|version| !install.id.contains(version)) {
        ui.small(detail);
    }
    response
}

/// Install of an instance, distinguishes a missing install from none set.
pub fn instance_install_label(ui: &mut Ui, install_id: Option<&str>, install: Option<&Install>) {
    match (install_id, install) {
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
}
