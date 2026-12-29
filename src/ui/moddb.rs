//! ModDB browser tab: filter bar and a grid of mod cards.
//!
//! The ModDB API has no paging, so the full list for the selected game versions is fetched
//! once. Name, side, tags and order are applied here, cards are added a page at a time while
//! scrolling, and only visible cards load their images.

use super::components::{icon_text, open_target};
use super::state::{Action, AppState, Fetch, ModSearch};
use super::{FILTER_CLEAR_SPACING, FILTER_GAP, matches_filter};
use crate::vs::moddb::{ModSide, ModSummary, Tag};
use eframe::egui::{
    self, Align, CornerRadius, FontId, Layout, Rect, RichText, Sense, Ui, UiBuilder, Vec2,
    text::LayoutJob,
};
use egui_phosphor::regular as icon;
use std::collections::BTreeSet;
use std::time::Instant;

/// cards grow from the min size to fill the width, up to the max size
const CARD_MIN_SIZE: f32 = 240.0;
const CARD_MAX_SIZE: f32 = 320.0;
const CARD_GAP: f32 = 8.0;
/// part of the card covered by the text overlay, from the bottom
const OVERLAY_FRACTION: f32 = 1.0 / 3.0;
const OVERLAY_OPACITY: f32 = 0.85;
const OVERLAY_MARGIN: f32 = 6.0;
/// title size relative to body text
const TITLE_SCALE: f32 = 1.2;
/// width of the downloads, follows and comments column
const STATS_WIDTH: f32 = 50.0;
const STATS_GAP: f32 = 4.0;
const STATS_SPACING: f32 = 2.0;
/// download button on the image, larger than the open button
const DOWNLOAD_BUTTON_SIZE: f32 = 28.0;
const DOWNLOAD_ICON_SCALE: f32 = 1.3;
/// size of the placeholder icon of mods without a logo, relative to the card
const NO_LOGO_ICON_FRACTION: f32 = 0.25;
/// cards added each time the end of the list is reached
const PAGE_SIZE: usize = 48;
const SIDE_COMBO_WIDTH: f32 = 90.0;
const LIST_COMBO_WIDTH: f32 = 100.0;
const ORDER_COMBO_WIDTH: f32 = 90.0;
const LIST_POPUP_HEIGHT: f32 = 320.0;
const NAME_FIELD_WIDTH: f32 = 160.0;
/// counts from here on are shortened, like `12.3k`
const COMPACT_FROM: u64 = 10_000;
const THOUSAND: f64 = 1_000.0;
const MILLION: u64 = 1_000_000;
const FULL_UV: Rect = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));

const SIDES: &[(Option<ModSide>, &str)] = &[
    (None, "Any side"),
    (Some(ModSide::Both), "Both sides"),
    (Some(ModSide::Client), "Client side"),
    (Some(ModSide::Server), "Server side"),
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ModOrder {
    Trending,
    Downloads,
    Created,
    #[default]
    Updated,
    Name,
}

const ORDERS: &[(ModOrder, &str)] = &[
    (ModOrder::Trending, "Trending"),
    (ModOrder::Downloads, "Downloads"),
    (ModOrder::Created, "Created"),
    (ModOrder::Updated, "Updated"),
    (ModOrder::Name, "Name"),
];

/// Filters and order of the browser, only `game_versions` is searched on the ModDB.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ModDbFilter {
    pub name: String,
    pub side: Option<ModSide>,
    /// tag names, all must match
    pub tags: BTreeSet<String>,
    /// version names, any must match
    pub game_versions: BTreeSet<String>,
    pub order: ModOrder,
    pub ascending: bool,
}

impl ModDbFilter {
    /// Name, side, tags or game versions are set, the order is kept by a clear.
    fn is_filtering(&self) -> bool {
        !self.name.is_empty()
            || self.side.is_some()
            || !self.tags.is_empty()
            || !self.game_versions.is_empty()
    }

    fn clear(&mut self) {
        self.name.clear();
        self.side = None;
        self.tags.clear();
        self.game_versions.clear();
    }
}

/// UI state of the ModDB tab, kept while the app runs.
#[derive(Default)]
pub struct ModDbTab {
    filter: ModDbFilter,
    /// indices into the search result, filtered and sorted
    visible: Vec<usize>,
    /// filter and search `visible` was made for
    visible_for: Option<(ModDbFilter, Instant)>,
    /// cards added to the grid so far
    shown: usize,
}

pub fn moddb(ui: &mut Ui, state: &AppState, actions: &mut Vec<Action>, tab: &mut ModDbTab) {
    let versions: Vec<String> = tab.filter.game_versions.iter().cloned().collect();
    if state
        .mod_search
        .as_ref()
        .is_none_or(|search| search.game_versions != versions)
    {
        actions.push(Action::SearchModDb(versions));
    }
    let loaded = state
        .mod_search
        .as_ref()
        .and_then(|search| match &search.result {
            Fetch::Loaded(mods) => Some((search, mods.as_slice())),
            Fetch::Loading(_) | Fetch::Failed(_) => None,
        });
    // a new filter or result starts at the top again
    let reset = loaded.is_some_and(|(search, mods)| update_visible(tab, search, mods));
    filter_bar(ui, state, actions, tab, loaded.is_some());
    ui.add_space(CARD_GAP);
    match state.mod_search.as_ref().map(|search| &search.result) {
        None | Some(Fetch::Loading(_)) => {
            ui.spinner();
        }
        Some(Fetch::Failed(e)) => {
            ui.colored_label(ui.visuals().error_fg_color, e);
            if ui
                .button(icon_text(icon::ARROWS_CLOCKWISE, "Retry"))
                .clicked()
            {
                actions.push(Action::RefreshModDb);
            }
        }
        Some(Fetch::Loaded(mods)) if tab.visible.is_empty() => {
            ui.weak(match mods.is_empty() {
                true => "no mods for these game versions",
                false => "no mods match the filters",
            });
        }
        Some(Fetch::Loaded(mods)) => card_grid(ui, actions, tab, mods, reset),
    }
}

/// Filters and sorts the result again if the filter or search changed, returns that it did.
fn update_visible(tab: &mut ModDbTab, search: &ModSearch, mods: &[ModSummary]) -> bool {
    let current = tab
        .visible_for
        .as_ref()
        .is_some_and(|(filter, started)| *filter == tab.filter && *started == search.started);
    if current {
        return false;
    }
    tab.visible = visible_mods(mods, &tab.filter);
    tab.visible_for = Some((tab.filter.clone(), search.started));
    tab.shown = PAGE_SIZE;
    true
}

/// Indices of the mods that match `filter`, in its order.
fn visible_mods(mods: &[ModSummary], filter: &ModDbFilter) -> Vec<usize> {
    let name = filter.name.to_lowercase();
    let mut visible: Vec<usize> = mods
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            matches_filter(&m.name, &name)
                && filter.side.is_none_or(|side| m.side == side)
                && filter.tags.iter().all(|tag| m.tags.contains(tag))
        })
        .map(|(index, _)| index)
        .collect();
    // ties by id, which is in order of creation
    match filter.order {
        ModOrder::Trending => visible.sort_by_key(|&i| (mods[i].trending_points, mods[i].id)),
        ModOrder::Downloads => visible.sort_by_key(|&i| (mods[i].downloads, mods[i].id)),
        ModOrder::Created => visible.sort_by_key(|&i| mods[i].id),
        ModOrder::Updated => visible.sort_by_key(|&i| (mods[i].last_released, mods[i].id)),
        ModOrder::Name => {
            visible.sort_by_cached_key(|&i| (mods[i].name.to_lowercase(), mods[i].id));
        }
    }
    if !filter.ascending {
        visible.reverse();
    }
    visible
}

fn filter_bar(
    ui: &mut Ui,
    state: &AppState,
    actions: &mut Vec<Action>,
    tab: &mut ModDbTab,
    loaded: bool,
) {
    let lists = state.moddb_lists.as_ref();
    // refresh stays top right, the filters wrap in the space left of it
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        if ui
            .button(icon_text(icon::ARROWS_CLOCKWISE, "Refresh"))
            .on_hover_text("load the ModDB lists again")
            .clicked()
        {
            actions.push(Action::RefreshModDb);
        }
        if loaded {
            ui.weak(format!("{} mods", tab.visible.len()));
        }
        ui.add_space(FILTER_GAP);
        let wrapped = Layout::left_to_right(Align::Min).with_main_wrap(true);
        ui.with_layout(wrapped, |ui| {
            let filter = &mut tab.filter;
            let square = Vec2::splat(ui.spacing().interact_size.y);
            // field and its clear button, with less spacing
            let name_width = NAME_FIELD_WIDTH + FILTER_CLEAR_SPACING + square.x;
            wrap_group(ui, name_width, |ui| {
                ui.spacing_mut().item_spacing.x = FILTER_CLEAR_SPACING;
                ui.add(
                    egui::TextEdit::singleline(&mut filter.name)
                        .id(egui::Id::unique("moddb_name"))
                        .hint_text("filter by name")
                        .desired_width(NAME_FIELD_WIDTH),
                );
                if ui
                    .add_enabled(
                        !filter.name.is_empty(),
                        egui::Button::new(icon::X).min_size(square),
                    )
                    .on_hover_text("clear name filter")
                    .clicked()
                {
                    filter.name.clear();
                }
            });
            choice_combo(ui, "moddb_side", SIDE_COMBO_WIDTH, SIDES, &mut filter.side);
            multi_select(
                ui,
                "moddb_tags",
                ("Any tag", "tags"),
                lists.map(|lists| &lists.tags),
                |tags| tags.iter().map(|tag| tag.name.as_str()).collect(),
                &mut filter.tags,
            );
            multi_select(
                ui,
                "moddb_versions",
                ("Any version", "versions"),
                lists.map(|lists| &lists.game_versions),
                // newest first
                |tags| tags.iter().rev().map(|tag| tag.name.as_str()).collect(),
                &mut filter.game_versions,
            );
            // order, its direction and clear
            let order_width = ORDER_COMBO_WIDTH + 2.0 * (ui.spacing().item_spacing.x + square.x);
            wrap_group(ui, order_width, |ui| {
                choice_combo(
                    ui,
                    "moddb_order",
                    ORDER_COMBO_WIDTH,
                    ORDERS,
                    &mut filter.order,
                );
                let (direction, hover) = match filter.ascending {
                    true => (icon::SORT_ASCENDING, "ascending"),
                    false => (icon::SORT_DESCENDING, "descending"),
                };
                if ui
                    .add(egui::Button::new(direction).min_size(square))
                    .on_hover_text(hover)
                    .clicked()
                {
                    filter.ascending = !filter.ascending;
                }
                if ui
                    .add_enabled(
                        filter.is_filtering(),
                        egui::Button::new(icon::X).min_size(square),
                    )
                    .on_hover_text("clear all filters")
                    .clicked()
                {
                    filter.clear();
                }
            });
        });
    });
}

/// Widgets that wrap to the next line together, `width` is their total width.
/// A `horizontal` would take the rest of the line and push the next widget down.
fn wrap_group(ui: &mut Ui, width: f32, add_contents: impl FnOnce(&mut Ui)) {
    let size = egui::vec2(width, ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), add_contents);
}

/// Combo box of fixed choices.
fn choice_combo<T: Copy + PartialEq>(
    ui: &mut Ui,
    id: &str,
    width: f32,
    choices: &[(T, &str)],
    selected: &mut T,
) {
    let text = choices
        .iter()
        .find(|(value, _)| value == selected)
        .map_or("", |(_, label)| label);
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .selected_text(text)
        .show_ui(ui, |ui| {
            choices.iter().for_each(|&(value, label)| {
                ui.selectable_value(selected, value, label);
            });
        });
}

/// Combo box with a checkbox per name, stays open while picking.
/// `labels` are the text without a selection and the plural for several.
fn multi_select(
    ui: &mut Ui,
    id: &str,
    (none, plural): (&str, &str),
    list: Option<&Fetch<Vec<Tag>>>,
    names: impl FnOnce(&[Tag]) -> Vec<&str>,
    selected: &mut BTreeSet<String>,
) {
    let text = match selected.len() {
        0 => none.to_string(),
        1 => selected.iter().cloned().collect(),
        count => format!("{count} {plural}"),
    };
    let response = egui::ComboBox::from_id_salt(id)
        .width(LIST_COMBO_WIDTH)
        .height(LIST_POPUP_HEIGHT)
        .selected_text(text)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| match list {
            None | Some(Fetch::Loading(_)) => {
                ui.spinner();
            }
            Some(Fetch::Failed(e)) => {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            Some(Fetch::Loaded(tags)) => names(tags).into_iter().for_each(|name| {
                let mut checked = selected.contains(name);
                if ui.checkbox(&mut checked, name).changed() {
                    match checked {
                        true => selected.insert(name.to_string()),
                        false => selected.remove(name),
                    };
                }
            }),
        })
        .response;
    if selected.len() > 1 {
        let names: Vec<&str> = selected.iter().map(String::as_str).collect();
        response.on_hover_text(names.join("\n"));
    }
}

/// Square cards filling the width, more are added when the end is reached.
fn card_grid(
    ui: &mut Ui,
    actions: &mut Vec<Action>,
    tab: &mut ModDbTab,
    mods: &[ModSummary],
    reset: bool,
) {
    let width = ui.available_width() - ui.spacing().scroll.allocated_width();
    let columns = (((width + CARD_GAP) / (CARD_MIN_SIZE + CARD_GAP)).floor() as usize).max(1);
    let gaps = CARD_GAP * (columns - 1) as f32;
    // a narrower tab than the min size shrinks the single column
    let size = ((width - gaps) / columns as f32).min(CARD_MAX_SIZE).floor();
    // centered if the max size leaves space
    let indent = ((width - gaps - size * columns as f32) / 2.0).max(0.0);
    let shown = tab.shown.min(tab.visible.len());
    let rows = shown.div_ceil(columns);
    let mut scroll = egui::ScrollArea::vertical()
        .id_salt("moddb_cards")
        .auto_shrink(false);
    if reset {
        scroll = scroll.vertical_scroll_offset(0.0);
    }
    ui.spacing_mut().item_spacing = Vec2::splat(CARD_GAP);
    let mut more = false;
    scroll.show_rows(ui, size, rows, |ui, range| {
        more = range.end >= rows && shown < tab.visible.len();
        range.for_each(|row| {
            ui.horizontal(|ui| {
                ui.add_space(indent);
                tab.visible
                    .iter()
                    .skip(row * columns)
                    .take(columns)
                    .for_each(|&index| mod_card(ui, &mods[index], size, actions));
            });
        });
    });
    if more {
        tab.shown += PAGE_SIZE;
        ui.ctx().request_repaint();
    }
}

/// Logo as background, name, author, summary and stats on an overlay at the bottom.
/// On hover buttons on the image open the mod page (top right) and download (bottom right).
fn mod_card(ui: &mut Ui, m: &ModSummary, size: f32, actions: &mut Vec<Action>) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let visuals = ui.visuals();
    let radius = visuals.widgets.noninteractive.corner_radius;
    ui.painter()
        .rect_filled(rect, radius, visuals.extreme_bg_color);
    match &m.logo {
        Some(logo) => {
            let image = egui::Image::from_uri(logo.as_str()).corner_radius(radius);
            let uv = image
                .load_for_size(ui.ctx(), rect.size())
                .ok()
                .and_then(|poll| poll.size())
                .map_or(FULL_UV, |image_size| cover_uv(image_size, rect.size()));
            image.uv(uv).paint_at(ui, rect);
        }
        None => {
            let center = rect.center_top() + egui::vec2(0.0, size * (1.0 - OVERLAY_FRACTION) / 2.0);
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                icon::PUZZLE_PIECE,
                FontId::proportional(size * NO_LOGO_ICON_FRACTION),
                visuals.weak_text_color(),
            );
        }
    }
    let overlay = Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - size * OVERLAY_FRACTION),
        rect.max,
    );
    let bottom = CornerRadius {
        nw: 0,
        ne: 0,
        ..radius
    };
    ui.painter().rect_filled(
        overlay,
        bottom,
        visuals.panel_fill.gamma_multiply(OVERLAY_OPACITY),
    );
    let inner = overlay.shrink(OVERLAY_MARGIN);
    let (text_rect, stats_rect) = inner.split_left_right_at_x(inner.right() - STATS_WIDTH);
    let text_rect = text_rect.with_max_x(text_rect.right() - STATS_GAP);
    overlay_ui(ui, stats_rect, Align::Max, |ui| {
        ui.spacing_mut().item_spacing.y = STATS_SPACING;
        stat(ui, icon::DOWNLOAD_SIMPLE, m.downloads, "downloads");
        stat(ui, icon::CHAT_TEXT, m.comments, "comments");
        stat(ui, icon::STAR, m.follows, "follows");
    });
    overlay_ui(ui, text_rect, Align::Min, |ui| {
        let title_size = egui::TextStyle::Body.resolve(ui.style()).size * TITLE_SCALE;
        ui.add(egui::Label::new(RichText::new(&m.name).strong().size(title_size)).truncate());
        ui.add(egui::Label::new(RichText::new(format!("by {}", m.author)).weak()).truncate());
        summary(ui, m.summary.as_deref().unwrap_or_default());
    });
    let border = ui.visuals().widgets.noninteractive.bg_stroke;
    ui.painter()
        .rect_stroke(rect, radius, border, egui::StrokeKind::Inside);
    // not the card response, the buttons cover it
    if ui.rect_contains_pointer(rect) {
        let image_rect = rect.with_max_y(overlay.top()).shrink(OVERLAY_MARGIN);
        let url = m.page_url();
        let mut top = ui.new_child(
            UiBuilder::new()
                .max_rect(image_rect)
                .layout(Layout::right_to_left(Align::Min)),
        );
        if top
            .button(icon::ARROW_SQUARE_OUT)
            .on_hover_text(&url)
            .clicked()
        {
            open_target(url, actions);
        }
        let mut bottom = ui.new_child(
            UiBuilder::new()
                .max_rect(image_rect)
                .layout(Layout::bottom_up(Align::Max)),
        );
        let selection = bottom.visuals().selection;
        let icon_size = egui::TextStyle::Body.resolve(bottom.style()).size * DOWNLOAD_ICON_SCALE;
        let icon = RichText::new(icon::DOWNLOAD_SIMPLE)
            .size(icon_size)
            .color(selection.stroke.color);
        // TODO: download the mod into the active instance
        bottom
            .add(
                egui::Button::new(icon)
                    .fill(selection.bg_fill)
                    .min_size(Vec2::splat(DOWNLOAD_BUTTON_SIZE)),
            )
            .on_hover_text("download into the active instance, not implemented yet");
    }
}

/// Column inside the card overlay, content past its rect is cut off.
fn overlay_ui(ui: &mut Ui, rect: Rect, align: Align, add_contents: impl FnOnce(&mut Ui)) {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(align)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.spacing_mut().item_spacing.y = 0.0;
    add_contents(&mut child);
}

/// Summary in the rows left in the overlay, ends with an ellipsis if cut.
fn summary(ui: &mut Ui, text: &str) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let row_height = ui.fonts_mut(|fonts| fonts.row_height(&font));
    let rows = (ui.available_height() / row_height).floor() as usize;
    if rows == 0 || text.is_empty() {
        return;
    }
    let mut job = LayoutJob::simple(
        text.to_string(),
        font,
        ui.visuals().text_color(),
        ui.available_width(),
    );
    job.wrap.max_rows = rows;
    ui.add(egui::Label::new(job).wrap());
}

/// Count with its icon on the right.
fn stat(ui: &mut Ui, glyph: &str, count: u64, hover: &str) {
    ui.label(format!("{} {glyph}", compact_count(count)))
        .on_hover_text(format!("{count} {hover}"));
}

/// `1863`, `12.3k`, `1.2M`.
fn compact_count(count: u64) -> String {
    match count {
        ..COMPACT_FROM => count.to_string(),
        COMPACT_FROM..MILLION => format!("{:.1}k", count as f64 / THOUSAND),
        _ => format!("{:.1}M", count as f64 / MILLION as f64),
    }
}

/// Part of an image that fills `target` without distortion, centered, like CSS `cover`.
fn cover_uv(image: Vec2, target: Vec2) -> Rect {
    if image.x <= 0.0 || image.y <= 0.0 {
        return FULL_UV;
    }
    let scale = (target.x / image.x).max(target.y / image.y);
    let visible = (target / (image * scale)).min(Vec2::splat(1.0));
    Rect::from_center_size(egui::pos2(0.5, 0.5), visible)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mod_summary(
        id: i64,
        name: &str,
        side: ModSide,
        tags: &[&str],
        downloads: u64,
    ) -> ModSummary {
        ModSummary {
            id,
            asset_id: id,
            name: name.to_string(),
            summary: None,
            mod_ids: Vec::new(),
            author: String::new(),
            url_alias: None,
            side,
            kind: crate::vs::moddb::ModType::Mod,
            logo: None,
            tags: tags.iter().map(ToString::to_string).collect(),
            downloads,
            follows: 0,
            comments: 0,
            trending_points: 0,
            last_released: None,
        }
    }

    fn sample() -> Vec<ModSummary> {
        vec![
            mod_summary(1, "Carry On", ModSide::Both, &["QoL", "Utility"], 500),
            mod_summary(2, "better ruins", ModSide::Server, &["Worldgen"], 900),
            mod_summary(3, "Map Utility", ModSide::Client, &["Utility"], 100),
        ]
    }

    #[test]
    fn visible_mods_filter_locally() {
        let mods = sample();
        let mut filter = ModDbFilter::default();
        // descending by default, ties by id
        assert_eq!(visible_mods(&mods, &filter), [2, 1, 0]);
        filter.tags.insert("Utility".to_string());
        assert_eq!(visible_mods(&mods, &filter), [2, 0]);
        filter.side = Some(ModSide::Client);
        assert_eq!(visible_mods(&mods, &filter), [2]);
        filter.side = None;
        filter.name = "CARRY".to_string();
        assert_eq!(visible_mods(&mods, &filter), [0]);
    }

    #[test]
    fn visible_mods_sort_by_order() {
        let mods = sample();
        let mut filter = ModDbFilter {
            order: ModOrder::Downloads,
            ..ModDbFilter::default()
        };
        assert_eq!(visible_mods(&mods, &filter), [1, 0, 2]);
        filter.order = ModOrder::Name;
        filter.ascending = true;
        assert_eq!(visible_mods(&mods, &filter), [1, 0, 2]);
        filter.order = ModOrder::Created;
        assert_eq!(visible_mods(&mods, &filter), [0, 1, 2]);
    }

    #[test]
    fn clear_keeps_order() {
        let mut filter = ModDbFilter {
            name: "x".to_string(),
            side: Some(ModSide::Both),
            order: ModOrder::Name,
            ascending: true,
            ..ModDbFilter::default()
        };
        filter.game_versions.insert("1.21.6".to_string());
        assert!(filter.is_filtering());
        filter.clear();
        assert!(!filter.is_filtering());
        assert_eq!((filter.order, filter.ascending), (ModOrder::Name, true));
    }

    #[test]
    fn counts_are_compact() {
        assert_eq!(compact_count(9_999), "9999");
        assert_eq!(compact_count(12_345), "12.3k");
        assert_eq!(compact_count(1_240_000), "1.2M");
    }

    #[test]
    fn cover_crops_the_long_side() {
        let square = Vec2::splat(100.0);
        let wide = cover_uv(egui::vec2(200.0, 100.0), square);
        assert_eq!(
            wide,
            Rect::from_min_max(egui::pos2(0.25, 0.0), egui::pos2(0.75, 1.0))
        );
        let tall = cover_uv(egui::vec2(100.0, 400.0), square);
        assert_eq!(
            tall,
            Rect::from_min_max(egui::pos2(0.0, 0.375), egui::pos2(1.0, 0.625))
        );
        assert_eq!(cover_uv(Vec2::ZERO, square), FULL_UV);
    }
}
