use crate::core::settings::Theme;
use eframe::egui::{self, Color32, CornerRadius, Stroke, Visuals};

/// panels and windows
const VINTAGE_PANEL: Color32 = Color32::from_rgb(66, 53, 40);
/// text edits, tab bar, scroll tracks
const VINTAGE_INSET: Color32 = Color32::from_rgb(46, 37, 28);
/// striped table rows, a step off the panel
const VINTAGE_FAINT: Color32 = Color32::from_rgb(82, 67, 51);
const VINTAGE_WIDGET: Color32 = Color32::from_rgb(72, 59, 46);
const VINTAGE_HOVER: Color32 = Color32::from_rgb(106, 88, 68);
const VINTAGE_ACTIVE: Color32 = Color32::from_rgb(120, 99, 76);
const VINTAGE_BORDER: Color32 = Color32::from_rgb(33, 26, 18);
const VINTAGE_BORDER_HOVER: Color32 = Color32::from_rgb(150, 125, 95);
const VINTAGE_TEXT: Color32 = Color32::from_rgb(212, 204, 188);
const VINTAGE_TEXT_STRONG: Color32 = Color32::WHITE;
const VINTAGE_SELECTION: Color32 = Color32::from_rgb(140, 105, 60);
const VINTAGE_SELECTION_STROKE: Color32 = Color32::from_rgb(255, 225, 175);
const VINTAGE_RADIUS: CornerRadius = CornerRadius::same(2);

/// Sets the egui theme. Vintage is the dark slot with replaced visuals,
/// so the dark slot is reset for the plain dark theme.
pub fn apply(ctx: &egui::Context, theme: &Theme) {
    let (egui_theme, dark_visuals) = match theme {
        Theme::Light => (egui::Theme::Light, Visuals::dark()),
        Theme::Dark => (egui::Theme::Dark, Visuals::dark()),
        Theme::Vintage => (egui::Theme::Dark, vintage_visuals()),
    };
    ctx.set_visuals_of(egui::Theme::Dark, dark_visuals);
    ctx.set_theme(egui_theme);
}

fn vintage_visuals() -> Visuals {
    let mut visuals = Visuals::dark();
    visuals.panel_fill = VINTAGE_PANEL;
    visuals.window_fill = VINTAGE_PANEL;
    visuals.extreme_bg_color = VINTAGE_INSET;
    visuals.faint_bg_color = VINTAGE_FAINT;
    visuals.code.bg_color = VINTAGE_INSET;
    visuals.window_stroke = Stroke::new(1.0, VINTAGE_BORDER);
    visuals.window_corner_radius = VINTAGE_RADIUS;
    visuals.menu_corner_radius = VINTAGE_RADIUS;
    visuals.selection.bg_fill = VINTAGE_SELECTION;
    visuals.selection.stroke = Stroke::new(1.0, VINTAGE_SELECTION_STROKE);

    let widgets = &mut visuals.widgets;
    let states = [
        (
            &mut widgets.noninteractive,
            VINTAGE_PANEL,
            VINTAGE_BORDER,
            VINTAGE_TEXT,
        ),
        (
            &mut widgets.inactive,
            VINTAGE_WIDGET,
            VINTAGE_BORDER,
            VINTAGE_TEXT,
        ),
        (
            &mut widgets.hovered,
            VINTAGE_HOVER,
            VINTAGE_BORDER_HOVER,
            VINTAGE_TEXT_STRONG,
        ),
        (
            &mut widgets.active,
            VINTAGE_ACTIVE,
            VINTAGE_BORDER_HOVER,
            VINTAGE_TEXT_STRONG,
        ),
        (
            &mut widgets.open,
            VINTAGE_WIDGET,
            VINTAGE_BORDER,
            VINTAGE_TEXT,
        ),
    ];
    states.into_iter().for_each(|(state, fill, border, text)| {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke.color = border;
        state.fg_stroke.color = text;
        state.corner_radius = VINTAGE_RADIUS;
    });
    visuals
}
