//! Normalize the HTML of news posts into Markdown.

use htmd::HtmlToMarkdown;
use htmd::element_handler::{Element, HandlerResult, Handlers};
use htmd::node::{Node, NodeType};
use pulldown_cmark::{Event, Parser, Tag};
use std::sync::LazyLock;

const YOUTUBE_EMBED: &str = "/embed/";
const YOUTUBE_WATCH: &str = "https://www.youtube.com/watch?v=";
const DEFAULT_VIDEO_TITLE: &str = "Video";
const GIF_EXTENSION: &str = ".gif";
/// empty quote paragraph, adds height around video notices
const NOTICE_SPACER: &str = ">&nbsp;\n>\n";
const MARKDOWN_SPECIAL: &[char] = &['\\', '`', '*', '_', '[', ']', '<', '>'];

static CONVERTER: LazyLock<HtmlToMarkdown> = LazyLock::new(|| {
    HtmlToMarkdown::builder()
        .skip_tags(vec!["script", "style", "noscript"])
        .add_handler(vec!["iframe", "embed"], embed_handler)
        .add_handler(vec!["video"], video_handler)
        .add_handler(vec!["img"], image_handler)
        .add_handler(vec!["a"], anchor_handler)
        .build()
});

pub fn to_markdown(html: &str) -> String {
    CONVERTER
        .convert(fix_protocol_relative(html))
        .unwrap_or_else(|e| {
            log::error!("html to markdown failed: {e}");
            String::new()
        })
}

pub fn image_urls(markdown: &str) -> Vec<String> {
    Parser::new(markdown)
        .filter_map(|event| match event {
            Event::Start(Tag::Image { dest_url, .. }) => Some(dest_url.into_string()),
            _ => None,
        })
        .collect()
}

/// `//host/path` urls only work in browsers, use https.
fn fix_protocol_relative(html: &str) -> String {
    html.replace("=\"//", "=\"https://")
        .replace("='//", "='https://")
}

fn video_notice(title: &str, url: &str) -> HandlerResult {
    let text = escape_markdown(url);
    format!(
        "\n\n{NOTICE_SPACER}> ## {title}\n>\n> [{text} (open in browser)]({url})\n>\n{NOTICE_SPACER}\n"
    )
    .into()
}

fn escape_markdown(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            MARKDOWN_SPECIAL
                .contains(&c)
                .then_some('\\')
                .into_iter()
                .chain([c])
        })
        .collect()
}

/// YouTube embed urls open a bare player, link the watch page instead.
fn watch_url(url: &str) -> String {
    url.split_once(YOUTUBE_EMBED)
        .filter(|(host, _)| host.contains("youtube"))
        .map(|(_, rest)| {
            let id = rest.split(['?', '/', '&']).next().unwrap_or(rest);
            format!("{YOUTUBE_WATCH}{id}")
        })
        .unwrap_or_else(|| url.to_string())
}

fn embed_handler(_: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let node = element.node;
    let url = node.attr("src").or_else(|| node.attr("data-embed-src"))?;
    let title = node.attr("title");
    Some(video_notice(
        title.as_deref().unwrap_or(DEFAULT_VIDEO_TITLE),
        &watch_url(&url),
    ))
}

fn video_handler(_: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let source = element
        .node
        .find(|node| node.tag_name() == Some("source") && node.attr("src").is_some())?;
    let url = source.attr("src")?;
    Some(video_notice(DEFAULT_VIDEO_TITLE, &url))
}

/// GIFs only show their first frame, add a notice linking the animation.
fn image_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let image = handlers.fallback(element)?;
    let gif = element
        .node
        .attr("src")
        .filter(|src| src.to_ascii_lowercase().ends_with(GIF_EXTENSION));
    let Some(src) = gif else {
        return Some(image);
    };
    Some(
        format!(
            "\n\n> **GIF animation, only the first frame is shown:** [open in browser]({})\n>\n> {}\n\n",
            &*src,
            image.content.trim()
        )
        .into(),
    )
}

/// Links wrapping only an image just open the image, keep the image alone.
fn anchor_handler(handlers: &dyn Handlers, element: &Element) -> Option<HandlerResult> {
    let has_image = element
        .node
        .find(|node| node.tag_name() == Some("img"))
        .is_some();
    if has_image && only_images(element.node) {
        Some(handlers.walk_children(element.node, element.context))
    } else {
        handlers.fallback(element)
    }
}

fn only_images(node: &Node) -> bool {
    node.children().iter().all(|child| match child.node_type() {
        NodeType::Text => child.text().is_none_or(|text| text.trim().is_empty()),
        NodeType::Element => child.tag_name() == Some("img") || only_images(&child),
        _ => true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_relative_url() {
        let md = to_markdown(r#"<img alt="x" src="//example.com/a.png">"#);
        assert!(md.contains("https://example.com/a.png"), "{md}");
    }

    #[test]
    fn image_link_unwrapped() {
        let md = to_markdown(
            r#"<a href="https://example.com/full.png"><img alt="x" src="https://example.com/a.png"></a>"#,
        );
        assert_eq!(md.trim(), "![x](https://example.com/a.png)");
    }

    #[test]
    fn collects_image_urls() {
        let md = to_markdown(
            r#"<p><img src="https://example.com/a.png"> text <img src="https://example.com/b.gif"></p>"#,
        );
        assert_eq!(
            image_urls(&md),
            ["https://example.com/a.png", "https://example.com/b.gif"]
        );
    }

    #[test]
    fn gif_notice() {
        let md = to_markdown(r#"<img alt="x" src="https://example.com/a.gif">"#);
        assert!(md.contains("GIF animation"), "{md}");
    }

    #[test]
    fn youtube_embed_links_watch_page() {
        let md = to_markdown(
            r#"<iframe title="Trailer" data-embed-src="https://www.youtube-nocookie.com/embed/abc123?feature=oembed"></iframe>"#,
        );
        assert!(md.contains("## Trailer"), "{md}");
        assert!(
            md.contains("(https://www.youtube.com/watch?v=abc123)"),
            "{md}"
        );
    }

    #[test]
    fn video_links_source() {
        let md = to_markdown(
            r#"<video><source src="https://example.com/a.mp4"><a href="https://example.com/att">a.mp4</a></video>"#,
        );
        assert!(md.contains("(https://example.com/a.mp4)"), "{md}");
        assert!(!md.contains("att"), "{md}");
    }
}
