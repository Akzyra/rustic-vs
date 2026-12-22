use crate::ui::components::*;
use crate::ui::state::AppChannel;
use crate::vs::api::{FeedEntry, load_news_feed};
use freya::i18n::tid;
use freya::icons::lucide;
use freya::prelude::*;
use freya::radio::use_radio;
use std::rc::Rc;
use std::time::Duration;

#[derive(Default)]
pub enum NewsFeed {
    #[default]
    NotLoaded,
    Loading,
    Loaded(Vec<Rc<FeedEntry>>),
    Failed(String),
}

impl NewsFeed {
    fn is_cached(&self) -> bool {
        matches!(self, Self::Loaded(_) | Self::Failed(_))
    }
}

#[derive(PartialEq)]
pub struct News;

impl Component for News {
    fn render(&self) -> impl IntoElement {
        let mut radio = use_radio(AppChannel::News);
        let mut future = use_future(move || async move {
            if radio.peek_state().news.is_cached() {
                return;
            }
            radio.write().news = NewsFeed::Loading;
            let feed = match load_news_feed().await {
                Ok(entries) => NewsFeed::Loaded(entries.into_iter().map(Rc::new).collect()),
                Err(e) => {
                    log::error!("failed to load news feed: {}", e);
                    NewsFeed::Failed(e.to_string())
                }
            };
            radio.write().news = feed;
        });

        let on_refresh = move |_: Event<PressEventData>| {
            radio.write().news = NewsFeed::NotLoaded;
            future.start();
        };

        let state = radio.read();
        let loading = !state.news.is_cached();

        flex_rect(Direction::Vertical, SPACING_MD)
            .theme_background()
            .padding(SPACING_SM)
            .child(
                flex_rect(Direction::Horizontal, SPACING_SM)
                    .child(
                        label()
                            .font_weight(FontWeight::BOLD)
                            .title()
                            .text(tid!("news_header")),
                    )
                    .child(rect().width(Size::flex(1.0)))
                    .child(icon_button(Size::px(21.0), lucide::rotate_cw()).on_press(on_refresh)),
            )
            .child(
                Skeleton::new(loading)
                    .expanded()
                    .animation(SkeletonAnimation::Shimmer)
                    .duration(Duration::from_secs(2))
                    // needs maybe_child since expect() would fail on None
                    .maybe_child(match &state.news {
                        NewsFeed::Loaded(entries) => Some(
                            ScrollView::new()
                                .expanded()
                                .spacing(SPACING_MD)
                                .auto_hide_scrollbars(false)
                                .scroll_with_arrows(false)
                                .drag_scrolling(false)
                                .children(entries.iter().map(|entry| RssRow::new(entry.clone())))
                                .into_element(),
                        ),
                        NewsFeed::Failed(error) => Some(
                            label()
                                .text(tid!("news_error", error: error.clone()))
                                .into_element(),
                        ),
                        NewsFeed::NotLoaded | NewsFeed::Loading => None,
                    }),
            )
    }
}

#[derive(PartialEq)]
struct RssRow {
    feed_entry: Rc<FeedEntry>,
}

impl RssRow {
    fn new(feed_entry: Rc<FeedEntry>) -> Self {
        Self { feed_entry }
    }
}

impl Component for RssRow {
    fn render(&self) -> impl IntoElement {
        let short_date = format!("{}", self.feed_entry.date.format("%Y-%m-%d"));

        Card::new()
            .outline()
            .width(Size::fill())
            .padding(SPACING_SM)
            .margin(Gaps::new(0.0, 2.0 * SPACING_SM, 0.0, 0.0))
            .height(Size::auto())
            .child(
                flex_rect(Direction::Vertical, 0.0)
                    .width(Size::fill())
                    .height(Size::auto())
                    .child(
                        // header
                        flex_rect(Direction::Horizontal, SPACING_MD)
                            .width(Size::fill())
                            .height(Size::auto())
                            .cross_align(Alignment::Center)
                            .child(
                                Button::new().flat().width(Size::flex(1.0)).child(
                                    flex_rect(Direction::Horizontal, SPACING_SM)
                                        .width(Size::fill())
                                        .cross_align(Alignment::Center)
                                        // .child(
                                        //     SvgViewer::new(if is_open {
                                        //         lucide::chevron_down()
                                        //     } else {
                                        //         lucide::chevron_up()
                                        //     })
                                        //     .width(Size::px(24.0))
                                        //     .height(Size::px(24.0)),
                                        // )
                                        .child(
                                            label()
                                                .text(self.feed_entry.title.clone())
                                                .font_weight(FontWeight::BOLD)
                                                .width(Size::flex(1.0)),
                                        ),
                                ),
                            )
                            .child(
                                Link::new(self.feed_entry.link.clone()).child(
                                    Button::new().flat().width(Size::auto()).child(
                                        flex_rect(Direction::Horizontal, SPACING_SM)
                                            .cross_align(Alignment::Center)
                                            .child(short_date)
                                            .child(
                                                SvgViewer::new(lucide::external_link())
                                                    .width(Size::px(20.0))
                                                    .height(Size::px(20.0)),
                                            ),
                                    ),
                                ),
                            ),
                        // header end
                    ),
                // TODO: re-implement nice feed render...
            )
    }
}
