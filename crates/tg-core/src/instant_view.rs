//! Instant View articles rendered as plain, semantic HTML.
//!
//! TDLib gives an article as page blocks (`getWebPageInstantView`). They are
//! rendered here into a document the embedded engine shows with no script at
//! all: real headings, paragraphs, lists, tables, quotes and links, so a
//! screen reader's browse mode moves through it by heading, list or table
//! like any web page. Every piece of text is escaped; the only addresses that
//! become links are web, mail, phone, Telegram and in-page ones. Pictures and
//! videos are not fetched: they are named, with their captions, and a
//! picture's own link is kept.

use serde_json::Value;
use tg_i18n::t;

/// How deep blocks may nest. An article that nests deeper is cut there
/// rather than walked without end.
const MAX_DEPTH: usize = 32;

/// The article as a whole HTML document, and its title.
pub struct Article {
    pub title: String,
    pub html: String,
}

/// Renders `webPageInstantView`. `fallback_title` names an article that
/// has no title block. `csp` is put in the document as well as given to the
/// engine, so the page cannot load anything the policy forbids.
pub fn render(view: &Value, fallback_title: &str, csp: &str) -> Article {
    let blocks = view["blocks"].as_array().cloned().unwrap_or_default();
    let title = blocks
        .iter()
        .find(|block| block["@type"] == "pageBlockTitle")
        .map(|block| plain_text(&block["title"], 0))
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_else(|| fallback_title.to_owned());
    let mut body = String::new();
    for block in &blocks {
        render_block(block, &mut body, 0);
    }
    let dir = if view["is_rtl"].as_bool().unwrap_or(false) {
        "rtl"
    } else {
        "ltr"
    };
    let html = format!(
        "<!DOCTYPE html><html dir=\"{dir}\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <title>{title}</title><style>{STYLE}</style></head>\
         <body><article>{body}</article></body></html>",
        csp = escape(csp),
        title = escape(&title),
    );
    Article { title, html }
}

const STYLE: &str =
    "body{font:1.1rem/1.6 sans-serif;max-width:46rem;margin:1rem auto;padding:0 1rem}\
img{max-width:100%}pre{white-space:pre-wrap}table{border-collapse:collapse}\
td,th{border:1px solid #888;padding:.3rem}figure{margin:1rem 0}\
blockquote{border-inline-start:3px solid #888;margin-inline-start:0;padding-inline-start:1rem}\
@media (prefers-color-scheme:dark){body{background:#1e1e1e;color:#fff}a{color:#78aeed}}";

fn render_block(block: &Value, out: &mut String, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    let rich = |key: &str| rich_text(&block[key], depth + 1);
    match block["@type"].as_str().unwrap_or("") {
        "pageBlockTitle" => push(out, "h1", &rich("title")),
        "pageBlockSubtitle" => push(out, "p", &rich("subtitle")),
        "pageBlockKicker" => push(out, "p", &rich("kicker")),
        "pageBlockHeader" => push(out, "h2", &rich("header")),
        "pageBlockSubheader" => push(out, "h3", &rich("subheader")),
        "pageBlockSectionHeading" => {
            let level = block["size"].as_i64().unwrap_or(2).clamp(2, 6);
            push(out, &format!("h{level}"), &rich("text"));
        }
        "pageBlockParagraph" => push(out, "p", &rich("text")),
        "pageBlockPreformatted" => {
            out.push_str("<pre><code>");
            out.push_str(&rich("text"));
            out.push_str("</code></pre>");
        }
        "pageBlockFooter" => push(out, "footer", &rich("footer")),
        "pageBlockThinking" => push(out, "aside", &rich("text")),
        "pageBlockDivider" => out.push_str("<hr>"),
        "pageBlockMathematicalExpression" => {
            let expression = escape(block["expression"].as_str().unwrap_or(""));
            out.push_str(&format!("<p><code>{expression}</code></p>"));
        }
        "pageBlockAnchor" => {
            if let Some(id) = anchor_id(block["name"].as_str().unwrap_or("")) {
                out.push_str(&format!("<a id=\"{id}\"></a>"));
            }
        }
        "pageBlockAuthorDate" => {
            let author = rich("author");
            let date = block["publish_date"].as_i64().unwrap_or(0);
            let mut line = author;
            if date > 0 {
                if !line.is_empty() {
                    line.push_str(", ");
                }
                if let Some(local) = crate::localtime::local_time(date) {
                    line.push_str(&format!(
                        "<time>{:04}-{:02}-{:02}</time>",
                        local.year, local.month, local.day
                    ));
                }
            }
            push(out, "p", &line);
        }
        "pageBlockList" => render_list(block, out, depth),
        "pageBlockBlockQuote" => {
            out.push_str("<blockquote>");
            render_blocks(&block["blocks"], out, depth + 1);
            let credit = rich("credit");
            if !credit.is_empty() {
                out.push_str(&format!("<p><cite>{credit}</cite></p>"));
            }
            out.push_str("</blockquote>");
        }
        "pageBlockPullQuote" => {
            out.push_str("<blockquote>");
            push(out, "p", &rich("text"));
            let credit = rich("credit");
            if !credit.is_empty() {
                out.push_str(&format!("<p><cite>{credit}</cite></p>"));
            }
            out.push_str("</blockquote>");
        }
        "pageBlockCover" => render_block(&block["cover"], out, depth + 1),
        "pageBlockPhoto" => {
            let url = block["url"].as_str().unwrap_or("");
            let label = escape(&t!("instant-view-photo"));
            let label = match safe_href(url) {
                Some(href) => format!("<a href=\"{href}\">{label}</a>"),
                None => label,
            };
            figure(out, &label, &block["caption"], depth);
        }
        "pageBlockVideo" => {
            let seconds = block["video"]["duration"].as_i64().unwrap_or(0);
            figure(
                out,
                &escape(&t!("instant-view-video", duration = duration(seconds))),
                &block["caption"],
                depth,
            );
        }
        "pageBlockAnimation" => figure(
            out,
            &escape(&t!("instant-view-animation")),
            &block["caption"],
            depth,
        ),
        "pageBlockAudio" => {
            let title = block["audio"]["title"].as_str().unwrap_or("");
            let performer = block["audio"]["performer"].as_str().unwrap_or("");
            let name = [performer, title]
                .iter()
                .filter(|part| !part.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join(", ");
            figure(
                out,
                &escape(&t!("instant-view-audio", title = name.as_str())),
                &block["caption"],
                depth,
            );
        }
        "pageBlockVoiceNote" => {
            let seconds = block["voice_note"]["duration"].as_i64().unwrap_or(0);
            figure(
                out,
                &escape(&t!("instant-view-voice", duration = duration(seconds))),
                &block["caption"],
                depth,
            );
        }
        "pageBlockEmbedded" => {
            // Embedded third-party pages are never run inside the article:
            // they are offered as a link.
            // Only a link says it opens anywhere.
            let label = match safe_href(block["url"].as_str().unwrap_or("")) {
                Some(href) => format!(
                    "<a href=\"{href}\">{}</a>",
                    escape(&t!("instant-view-embedded"))
                ),
                None => escape(&t!("instant-view-embedded-unavailable")),
            };
            figure(out, &label, &block["caption"], depth);
        }
        "pageBlockEmbeddedPost" => {
            out.push_str("<figure><blockquote>");
            let author = escape(block["author"].as_str().unwrap_or(""));
            if !author.is_empty() {
                out.push_str(&format!("<p><strong>{author}</strong></p>"));
            }
            render_blocks(&block["blocks"], out, depth + 1);
            out.push_str("</blockquote>");
            caption(out, &block["caption"], depth);
            out.push_str("</figure>");
        }
        "pageBlockCollage" | "pageBlockSlideshow" => {
            out.push_str("<figure>");
            render_blocks(&block["blocks"], out, depth + 1);
            caption(out, &block["caption"], depth);
            out.push_str("</figure>");
        }
        "pageBlockChatLink" => {
            let title = escape(block["title"].as_str().unwrap_or(""));
            let username = block["username"].as_str().unwrap_or("");
            if username
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !username.is_empty()
            {
                out.push_str(&format!(
                    "<p><a href=\"https://t.me/{username}\">{title}</a></p>"
                ));
            } else {
                push(out, "p", &title);
            }
        }
        "pageBlockTable" => render_table(block, out, depth),
        "pageBlockDetails" => {
            let open = if block["is_open"].as_bool().unwrap_or(false) {
                " open"
            } else {
                ""
            };
            out.push_str(&format!(
                "<details{open}><summary>{}</summary>",
                rich("header")
            ));
            render_blocks(&block["blocks"], out, depth + 1);
            out.push_str("</details>");
        }
        "pageBlockRelatedArticles" => {
            let header = rich("header");
            out.push_str("<section>");
            push(
                out,
                "h2",
                &if header.is_empty() {
                    escape(&t!("instant-view-related"))
                } else {
                    header
                },
            );
            out.push_str("<ul>");
            for article in block["articles"].as_array().into_iter().flatten() {
                let title = escape(article["title"].as_str().unwrap_or(""));
                let description = escape(article["description"].as_str().unwrap_or(""));
                let item = match safe_href(article["url"].as_str().unwrap_or("")) {
                    Some(href) if !title.is_empty() => format!("<a href=\"{href}\">{title}</a>"),
                    _ => title,
                };
                if item.is_empty() {
                    continue;
                }
                if description.is_empty() {
                    out.push_str(&format!("<li>{item}</li>"));
                } else {
                    out.push_str(&format!("<li>{item}. {description}</li>"));
                }
            }
            out.push_str("</ul></section>");
        }
        "pageBlockMap" => {
            let latitude = block["location"]["latitude"].as_f64().unwrap_or(0.0);
            let longitude = block["location"]["longitude"].as_f64().unwrap_or(0.0);
            let label = escape(&t!(
                "instant-view-map",
                latitude = format!("{latitude:.5}"),
                longitude = format!("{longitude:.5}")
            ));
            let href = format!(
                "https://www.openstreetmap.org/?mlat={latitude:.6}&amp;mlon={longitude:.6}"
            );
            figure(
                out,
                &format!("<a href=\"{href}\">{label}</a>"),
                &block["caption"],
                depth,
            );
        }
        _ => {}
    }
}

fn render_blocks(blocks: &Value, out: &mut String, depth: usize) {
    for block in blocks.as_array().into_iter().flatten() {
        render_block(block, out, depth);
    }
}

fn render_list(block: &Value, out: &mut String, depth: usize) {
    let items: Vec<&Value> = block["items"].as_array().into_iter().flatten().collect();
    // Numbered when its labels are, which is how the article showed them.
    let ordered = !items.is_empty()
        && items.iter().all(|item| {
            let label = item["label"].as_str().unwrap_or("");
            label
                .trim_end_matches(['.', ')'])
                .chars()
                .all(|c| c.is_ascii_digit())
                && !label.is_empty()
        });
    let tag = if ordered { "ol" } else { "ul" };
    out.push_str(&format!("<{tag}>"));
    for item in items {
        out.push_str("<li>");
        if item["has_checkbox"].as_bool().unwrap_or(false) {
            let checked = if item["is_checked"].as_bool().unwrap_or(false) {
                " checked"
            } else {
                ""
            };
            out.push_str(&format!("<input type=\"checkbox\" disabled{checked}> "));
        }
        render_blocks(&item["blocks"], out, depth + 1);
        out.push_str("</li>");
    }
    out.push_str(&format!("</{tag}>"));
}

fn render_table(block: &Value, out: &mut String, depth: usize) {
    out.push_str("<table>");
    let caption = rich_text(&block["caption"], depth + 1);
    if !caption.is_empty() {
        out.push_str(&format!("<caption>{caption}</caption>"));
    }
    for row in block["cells"].as_array().into_iter().flatten() {
        out.push_str("<tr>");
        for cell in row.as_array().into_iter().flatten() {
            let tag = if cell["is_header"].as_bool().unwrap_or(false) {
                "th"
            } else {
                "td"
            };
            let span = |key: &str, attribute: &str| {
                let value = cell[key].as_i64().unwrap_or(1);
                if value > 1 {
                    format!(" {attribute}=\"{}\"", value.min(100))
                } else {
                    String::new()
                }
            };
            out.push_str(&format!(
                "<{tag}{}{}>{}</{tag}>",
                span("colspan", "colspan"),
                span("rowspan", "rowspan"),
                rich_text(&cell["text"], depth + 1)
            ));
        }
        out.push_str("</tr>");
    }
    out.push_str("</table>");
}

fn figure(out: &mut String, label: &str, caption_block: &Value, depth: usize) {
    out.push_str("<figure>");
    out.push_str(&format!("<p>{label}</p>"));
    caption(out, caption_block, depth);
    out.push_str("</figure>");
}

fn caption(out: &mut String, caption_block: &Value, depth: usize) {
    let text = rich_text(&caption_block["text"], depth + 1);
    let credit = rich_text(&caption_block["credit"], depth + 1);
    if text.is_empty() && credit.is_empty() {
        return;
    }
    out.push_str("<figcaption>");
    out.push_str(&text);
    if !credit.is_empty() {
        if !text.is_empty() {
            out.push(' ');
        }
        out.push_str(&format!("<cite>{credit}</cite>"));
    }
    out.push_str("</figcaption>");
}

fn push(out: &mut String, tag: &str, content: &str) {
    if content.trim().is_empty() {
        return;
    }
    out.push_str(&format!("<{tag}>{content}</{tag}>"));
}

/// Rich text as escaped inline HTML.
fn rich_text(text: &Value, depth: usize) -> String {
    if depth > MAX_DEPTH {
        return String::new();
    }
    let inner = |key: &str| rich_text(&text[key], depth + 1);
    let wrap = |tag: &str| {
        let content = inner("text");
        if content.is_empty() {
            content
        } else {
            format!("<{tag}>{content}</{tag}>")
        }
    };
    let link = |href: Option<String>| {
        let content = inner("text");
        match href {
            Some(href) if !content.is_empty() => format!("<a href=\"{href}\">{content}</a>"),
            _ => content,
        }
    };
    match text["@type"].as_str().unwrap_or("") {
        "richTextPlain" => escape(&crate::text::sanitize_spoken(
            text["text"].as_str().unwrap_or(""),
        )),
        "richTextBold" => wrap("strong"),
        "richTextItalic" => wrap("em"),
        "richTextUnderline" => wrap("u"),
        "richTextStrikethrough" => wrap("s"),
        "richTextSubscript" => wrap("sub"),
        "richTextSuperscript" => wrap("sup"),
        "richTextMarked" => wrap("mark"),
        "richTextFixed" => wrap("code"),
        "richTextSpoiler"
        | "richTextDateTime"
        | "richTextHashtag"
        | "richTextCashtag"
        | "richTextBankCardNumber"
        | "richTextBotCommand"
        | "richTextMentionName"
        | "richTextDiff"
        | "richTextReference" => inner("text"),
        "richTextMention" => {
            let username = text["username"].as_str().unwrap_or("");
            let valid = !username.is_empty()
                && username
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_');
            link(valid.then(|| format!("https://t.me/{username}")))
        }
        "richTextUrl" => link(safe_href(text["url"].as_str().unwrap_or(""))),
        "richTextReferenceLink" => link(safe_href(text["url"].as_str().unwrap_or(""))),
        "richTextEmailAddress" => {
            let address = text["email_address"].as_str().unwrap_or("");
            link(safe_href(&format!("mailto:{address}")))
        }
        "richTextPhoneNumber" => {
            let number: String = text["phone_number"]
                .as_str()
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '+')
                .collect();
            link((!number.is_empty()).then(|| format!("tel:{number}")))
        }
        "richTextAnchorLink" => {
            let href = anchor_id(text["anchor_name"].as_str().unwrap_or(""))
                .map(|id| format!("#{id}"))
                .or_else(|| Some("#".to_owned()));
            link(href)
        }
        "richTextAnchor" => anchor_id(text["name"].as_str().unwrap_or(""))
            .map(|id| format!("<a id=\"{id}\"></a>"))
            .unwrap_or_default(),
        "richTextCustomEmoji" => escape(text["alternative_text"].as_str().unwrap_or("")),
        "richTextMathematicalExpression" => {
            format!(
                "<code>{}</code>",
                escape(text["expression"].as_str().unwrap_or(""))
            )
        }
        "richTexts" => text["texts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|part| rich_text(part, depth + 1))
            .collect(),
        _ => String::new(),
    }
}

/// The text alone, for the window's title.
fn plain_text(text: &Value, depth: usize) -> String {
    if depth > MAX_DEPTH {
        return String::new();
    }
    match text["@type"].as_str().unwrap_or("") {
        "richTextPlain" => crate::text::sanitize_spoken(text["text"].as_str().unwrap_or("")),
        "richTexts" => text["texts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|part| plain_text(part, depth + 1))
            .collect(),
        "richTextCustomEmoji" => text["alternative_text"].as_str().unwrap_or("").to_owned(),
        _ => plain_text(&text["text"], depth + 1),
    }
}

/// An address as a link target, or `None` when it is not one a reader may
/// follow from an article: web, mail, phone and Telegram addresses only.
fn safe_href(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() || url.len() > 2048 {
        return None;
    }
    let parsed = reqwest::Url::parse(url).ok()?;
    matches!(parsed.scheme(), "https" | "http" | "mailto" | "tel" | "tg")
        .then(|| escape(parsed.as_str()))
}

/// An in-page anchor's name as an `id`: letters, digits, `-` and `_` only.
fn anchor_id(name: &str) -> Option<String> {
    let id: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(128)
        .collect();
    (!id.is_empty()).then(|| format!("a-{id}"))
}

fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// Escapes text for an HTML element or a quoted attribute.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\0' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn plain(text: &str) -> Value {
        json!({"@type": "richTextPlain", "text": text})
    }

    #[test]
    fn an_article_becomes_headings_paragraphs_and_safe_links() {
        let view = json!({
            "@type": "webPageInstantView",
            "is_rtl": false,
            "blocks": [
                {"@type": "pageBlockTitle", "title": plain("A <b>title</b>")},
                {"@type": "pageBlockHeader", "header": plain("Part one")},
                {"@type": "pageBlockParagraph", "text": {"@type": "richTexts", "texts": [
                    plain("Read "),
                    {"@type": "richTextUrl", "text": plain("this"), "url": "https://example.com/a?b=1&c=2", "is_cached": false},
                    plain(" and "),
                    {"@type": "richTextUrl", "text": plain("not this"), "url": "javascript:alert(1)", "is_cached": false},
                    plain("."),
                ]}},
            ],
        });
        let article = render(&view, "Fallback", "default-src 'none'");
        assert_eq!(article.title, "A <b>title</b>");
        assert!(article
            .html
            .contains("<title>A &lt;b&gt;title&lt;/b&gt;</title>"));
        assert!(article.html.contains("<h1>A &lt;b&gt;title&lt;/b&gt;</h1>"));
        assert!(article.html.contains("<h2>Part one</h2>"));
        assert!(article
            .html
            .contains("<a href=\"https://example.com/a?b=1&amp;c=2\">this</a>"));
        assert!(!article.html.contains("javascript:"));
        assert!(article.html.contains(" and not this."));
        assert!(article.html.contains("Content-Security-Policy"));
        assert!(!article.html.contains("<script"));
    }

    #[test]
    fn lists_tables_and_details_keep_their_structure() {
        let view = json!({"blocks": [
            {"@type": "pageBlockList", "items": [
                {"@type": "pageBlockListItem", "label": "1.", "blocks": [{"@type": "pageBlockParagraph", "text": plain("first")}], "has_checkbox": false, "is_checked": false, "value": 1, "type": ""},
                {"@type": "pageBlockListItem", "label": "2.", "blocks": [{"@type": "pageBlockParagraph", "text": plain("second")}], "has_checkbox": true, "is_checked": true, "value": 2, "type": ""},
            ]},
            {"@type": "pageBlockTable", "caption": plain("Prices"), "is_bordered": true, "is_striped": false, "cells": [
                [{"text": plain("Item"), "is_header": true, "colspan": 1, "rowspan": 1}, {"text": plain("Cost"), "is_header": true, "colspan": 2, "rowspan": 1}],
            ]},
            {"@type": "pageBlockDetails", "header": plain("More"), "is_open": false, "blocks": [{"@type": "pageBlockParagraph", "text": plain("hidden")}]},
        ]});
        let html = render(&view, "x", "").html;
        assert!(html.contains("<ol><li><p>first</p></li><li><input type=\"checkbox\" disabled checked> <p>second</p></li></ol>"));
        assert!(html.contains("<table><caption>Prices</caption><tr><th>Item</th><th colspan=\"2\">Cost</th></tr></table>"));
        assert!(html.contains("<details><summary>More</summary><p>hidden</p></details>"));
    }

    #[test]
    fn media_is_named_not_fetched_and_embeds_are_links() {
        let view = json!({"blocks": [
            {"@type": "pageBlockPhoto", "photo": {}, "url": "", "has_spoiler": false,
             "caption": {"text": plain("A cat"), "credit": plain("Photo by Ada")}},
            {"@type": "pageBlockEmbedded", "url": "https://video.example/v", "html": "<script>steal()</script>",
             "width": 0, "height": 0, "is_full_width": false, "allow_scrolling": false,
             "caption": {"text": plain(""), "credit": plain("")}},
        ]});
        let html = render(&view, "x", "").html;
        assert!(html.contains("<figcaption>A cat <cite>Photo by Ada</cite></figcaption>"));
        assert!(!html.contains("<img"));
        assert!(!html.contains("steal()"));
        assert!(html.contains("<a href=\"https://video.example/v\">"));
    }

    #[test]
    fn anchors_are_sanitized_and_nesting_is_bounded() {
        assert_eq!(anchor_id("sec 1\"><x").as_deref(), Some("a-sec1x"));
        let mut deep = json!({"@type": "pageBlockParagraph", "text": plain("bottom")});
        for _ in 0..100 {
            deep = json!({"@type": "pageBlockBlockQuote", "blocks": [deep], "credit": plain("")});
        }
        let html = render(&json!({"blocks": [deep]}), "x", "").html;
        assert!(!html.contains("bottom"));
    }
}
