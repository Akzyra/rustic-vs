use crate::core::install::{Install, State};
use crate::ui::app::Route;
use freya::icons::lucide;
use freya::prelude::*;

pub const SPACING_XS: f32 = 4.0;
pub const SPACING_SM: f32 = 8.0;
pub const SPACING_MD: f32 = 16.0;

pub fn main_rect(header: String) -> Rect {
    rect()
        .theme_background()
        .content(Content::Flex)
        .vertical()
        .padding(SPACING_SM)
        .spacing(SPACING_MD)
        .child(label().font_weight(FontWeight::BOLD).title().text(header))
}

pub fn flex_rect(direction: Direction, spacing: f32) -> Rect {
    rect()
        .content(Content::Flex)
        .direction(direction)
        .spacing(spacing)
}

/// Wrapper with hopefully sensible defaults for a table cell rect.
pub fn cell_fix(main_align: Alignment) -> Rect {
    rect()
        .horizontal()
        .width(Size::fill())
        .padding(0.0)
        .margin(0.0)
        .main_align(main_align)
        .cross_align(Alignment::Center)
}

pub fn form_row(size: &Size, lbl: String, elem: impl IntoElement) -> Rect {
    flex_rect(Direction::Horizontal, SPACING_MD)
        .cross_align(Alignment::Center)
        .child(
            label()
                .width(size.clone())
                .text_align(TextAlign::Right)
                .text(lbl),
        )
        .child(rect().width(Size::flex(1.0)).child(elem))
}
/// Button+SvgViewer helper, padding set to be square
pub fn icon_button(size: Size, icon: impl Into<ImageSource>) -> Button {
    Button::new()
        .compact()
        .padding(6.0)
        .child(SvgViewer::new(icon).width(size.clone()).height(size))
}

pub fn tool_tipped_pos(
    tooltip: String,
    pos: AttachedPosition,
    child: impl IntoElement,
) -> TooltipContainer {
    TooltipContainer::new(Tooltip::new().child(tooltip))
        .position(pos)
        .child(child)
}

pub fn tool_tipped(tooltip: String, child: impl IntoElement) -> TooltipContainer {
    tool_tipped_pos(tooltip, AttachedPosition::Bottom, child)
}

pub fn sidebar_link(
    target: Route,
    icon: Bytes,
    title: String,
    tooltip: String,
) -> impl IntoElement {
    ActivableRoute::new(
        target.clone(),
        tool_tipped(
            tooltip,
            Link::new(target.clone()).child(
                SideBarItem::new().padding(SPACING_SM).child(
                    rect()
                        .content(Content::Flex)
                        .horizontal()
                        .spacing(SPACING_SM)
                        .padding(0.0)
                        .cross_align(Alignment::Center)
                        .main_align(Alignment::Center)
                        .child(
                            SvgViewer::new((target, icon))
                                .width(Size::px(24.0))
                                .height(Size::px(24.0)),
                        )
                        .child(label().text(title).font_weight(FontWeight::BOLD).subtitle()),
                ),
            ),
        ),
    )
    .exact(true)
}

pub fn install_color(state: &State) -> Color {
    let theme = get_theme_or_default().peek();
    match state {
        State::Valid { .. } => theme.colors.text_primary,
        State::UnknownVersion => theme.colors.warning,
        State::MissingExecutable => theme.colors.error,
    }
}

pub fn install_select(
    installs: &[Install],
    mut selected: freya::prelude::State<Option<String>>,
) -> Rect {
    let on_clear_install = move |_: Event<PressEventData>| selected.set(None);

    let selected_id = selected.read().clone();
    let selected_item = selected_id
        .as_deref()
        .and_then(|id| installs.iter().find(|install| install.id == id))
        .map_or_else(
            || "—".into_element(),
            |install| install_widget(install).into_element(),
        );

    flex_rect(Direction::Horizontal, SPACING_XS)
        .width(Size::fill())
        .cross_align(Alignment::Center)
        .child(
            // flex wrapper so the select shrinks for the clear button
            rect().width(Size::flex(1.0)).child(
                Select::new()
                    .width(Size::fill())
                    .selected_item(selected_item)
                    .children(installs.iter().map(|install| {
                        let on_select_install = {
                            let install_id = install.id.clone();
                            move |_: Event<PressEventData>| selected.set(Some(install_id.clone()))
                        };

                        MenuItem::new()
                            .key(&install.id)
                            .selected(selected_id.as_ref() == Some(&install.id))
                            .on_press(on_select_install)
                            .child(install_widget(install))
                    })),
            ),
        )
        .child(icon_button(Size::px(18.0), lucide::list_x()).on_press(on_clear_install))
}

pub fn install_widget(install: &Install) -> Rect {
    let show_version = install.is_valid() && !install.id.contains(install.game_version());

    rect()
        .content(Content::Flex)
        .horizontal()
        .color(install_color(&install.state))
        .spacing(SPACING_SM)
        .child(label().text(install.id.clone()))
        .maybe_child(show_version.then(|| {
            label()
                .caption()
                .text(format!("vs{}", install.game_version()))
        }))
}
