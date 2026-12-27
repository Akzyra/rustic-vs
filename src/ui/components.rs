use super::state::Action;
use crate::core::install::{Install, State};
use eframe::egui::{AsIdSalt, Button, Color32, Response, RichText, Ui, Visuals};
use egui_phosphor::regular as icon;
use std::path::Path;
use std::time::Duration;

const PLAY_FILL: Color32 = Color32::from_rgb(160, 0, 143);
const PLAY_TEXT: Color32 = Color32::WHITE;
const DELETE_TEXT: Color32 = Color32::WHITE;
/// time to click delete a second time
const DELETE_CONFIRM_SECS: f64 = 3.0;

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

/// Play button, shows "Running" and is disabled while the instance runs.
pub fn play_button(ui: &mut Ui, can_launch: bool, running: bool) -> Response {
    let (icon, label) = if running {
        (icon::GAME_CONTROLLER, "Running")
    } else {
        (icon::PLAY, "Play")
    };
    let text = RichText::new(icon_text(icon, label))
        .strong()
        .color(PLAY_TEXT);
    let response = ui.add_enabled(can_launch && !running, Button::new(text).fill(PLAY_FILL));
    if running {
        response.on_disabled_hover_text("the game of this instance is already running")
    } else {
        response
    }
}

/// Marker for an instance whose game is running.
pub fn running_marker(ui: &mut Ui) {
    ui.colored_label(PLAY_FILL, icon::GAME_CONTROLLER)
        .on_hover_text("running");
}

/// Opens `target` (path or URL) with the system default app, a failure is reported.
pub fn open_target(target: impl AsRef<std::ffi::OsStr>, actions: &mut Vec<Action>) {
    let target = target.as_ref();
    if let Err(e) = open::that(target) {
        actions.push(Action::ReportError(format!(
            "opening `{}` failed: {e}",
            target.display()
        )));
    }
}

/// What [`open_button`] does when its folder does not exist.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum IfMissing {
    Disable,
    Create,
}

/// Button that opens the folder `path` in the system file browser, disabled without a path.
/// A missing folder disables it or is created on click, see [`IfMissing`].
pub fn open_button(
    ui: &mut Ui,
    label: &str,
    path: Option<&Path>,
    if_missing: IfMissing,
    actions: &mut Vec<Action>,
) -> Response {
    let path = path.filter(|path| if_missing == IfMissing::Create || path.exists());
    let response = ui.add_enabled(path.is_some(), Button::new(label));
    if response.clicked()
        && let Some(path) = path
    {
        match std::fs::create_dir_all(path) {
            Ok(()) => open_target(path, actions),
            Err(e) => actions.push(Action::ReportError(format!(
                "creating `{}` failed: {e}",
                path.display()
            ))),
        }
    }
    response
}

/// Link showing `path`, opens it in the system file browser. Full path on hover.
pub fn path_link(ui: &mut Ui, path: &Path, actions: &mut Vec<Action>) -> Response {
    let response = ui
        .link(icon_text(icon::FOLDER_OPEN, &path.display().to_string()))
        .on_hover_text(path.display().to_string());
    if response.clicked() {
        open_target(path, actions);
    }
    response
}

/// Red button with a trash icon for deleting user data.
pub fn danger_button(ui: &mut Ui, enabled: bool, label: &str) -> Response {
    let text = RichText::new(icon_text(icon::TRASH, label)).color(DELETE_TEXT);
    ui.add_enabled(enabled, Button::new(text).fill(ui.visuals().error_fg_color))
}

/// Red delete button that asks for a second click within [`DELETE_CONFIRM_SECS`].
/// `id_salt` identifies what is deleted, returns true on the confirming click.
pub fn delete_button(ui: &mut Ui, id_salt: impl AsIdSalt, what: &str) -> bool {
    let id = ui.make_persistent_id(id_salt);
    let now = ui.input(|input| input.time);
    // time of the first click, kept in egui memory
    let remaining = ui
        .data(|data| data.get_temp::<f64>(id))
        .map(|armed_at| DELETE_CONFIRM_SECS - (now - armed_at))
        .filter(|remaining| *remaining > 0.0);
    if let Some(remaining) = remaining {
        // revert the button when the time is up
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(remaining));
    }
    let (label, hover) = match remaining {
        Some(_) => ("Confirm delete", format!("click again to {what}")),
        None => ("Delete", what.to_string()),
    };
    let clicked = danger_button(ui, true, label)
        .on_hover_text(hover)
        .clicked();
    match (clicked, remaining) {
        (true, Some(_)) => {
            ui.data_mut(|data| data.remove::<f64>(id));
            true
        }
        (true, None) => {
            ui.data_mut(|data| data.insert_temp(id, now));
            false
        }
        (false, _) => false,
    }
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
