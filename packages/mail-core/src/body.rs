//! A network-free HTML message reader. All ranges address UTF-8 bytes in the original Letter body.
use crate::message_link;
use mail_parser::{Message, PartType};
use scraper::{ElementRef, Html};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BodySpan {
    pub range: Range<usize>,
    pub bold: bool,
    pub italic: bool,
    #[serde(default)]
    pub code: bool,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BodyKind {
    #[default]
    Paragraph,
    Heading(u8),
    Preformatted,
    ListItem {
        marker: String,
        depth: u8,
    },
    InlineImage {
        cid: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BodyBlock {
    /// Selectable content. Plain-text list and quote prefixes precede this range.
    pub range: Range<usize>,
    pub kind: BodyKind,
    pub quote_depth: u8,
}

#[derive(Clone, Default)]
struct Context {
    style: BodySpan,
    kind: BodyKind,
    quote_depth: u8,
    list_depth: u8,
    white_space: WhiteSpace,
}

/// How a `white-space` style treats the text inside it.
#[derive(Clone, Copy, Default, PartialEq)]
enum WhiteSpace {
    #[default]
    Collapse,
    /// `pre`, `pre-wrap` and `break-spaces` keep spaces and line breaks.
    Preserve,
    /// `pre-line` keeps line breaks and collapses spaces.
    Lines,
}

#[derive(Default)]
struct Body {
    text: String,
    spans: Vec<BodySpan>,
    blocks: Vec<BodyBlock>,
    open: Option<BodyBlock>,
    space: bool,
}

// Use an explicit stack for incoming HTML. Nested presentation tables are common in email.
enum Visit<'a> {
    Element(ElementRef<'a>, Context),
    Text(&'a str, Context),
    EndBlock,
}

impl Body {
    fn end_block(&mut self) {
        if let Some(block) = self.open.take() {
            self.blocks.push(block);
        }
        self.space = false;
    }

    fn begin(&mut self, ctx: &Context) {
        if self.open.is_some() {
            return;
        }
        if let Some(last) = self.blocks.last() {
            let adjacent_list = matches!(
                (&last.kind, &ctx.kind),
                (BodyKind::ListItem { .. }, BodyKind::ListItem { .. })
            );
            self.text
                .push_str(if adjacent_list { "\n" } else { "\n\n" });
        }
        for _ in 0..ctx.quote_depth {
            self.text.push_str("> ");
        }
        if let BodyKind::ListItem { marker, .. } = &ctx.kind {
            self.text.push_str(marker);
            self.text.push(' ');
        }
        self.open = Some(BodyBlock {
            range: self.text.len()..self.text.len(),
            kind: ctx.kind.clone(),
            quote_depth: ctx.quote_depth,
        });
    }

    fn append(&mut self, text: &str, ctx: &Context) {
        self.begin(ctx);
        let start = self.text.len();
        self.text.push_str(text);
        if let Some(block) = &mut self.open {
            block.range.end = self.text.len();
        }
        let style = &ctx.style;
        if !text.is_empty() && (style.bold || style.italic || style.code || style.url.is_some()) {
            self.spans.push(BodySpan {
                range: start..self.text.len(),
                ..style.clone()
            });
        }
    }

    fn prose(&mut self, text: &str, ctx: &Context) {
        let lines;
        let kept = match ctx.white_space {
            _ if ctx.kind == BodyKind::Preformatted => text,
            WhiteSpace::Preserve => text,
            WhiteSpace::Lines => {
                lines = collapse_spaces(text);
                &lines
            }
            WhiteSpace::Collapse => return self.words(text, ctx),
        };
        // Kept text carries its own spaces; one still pending from the text before separates them.
        if self.space
            && self.open.is_some()
            && !kept.starts_with(char::is_whitespace)
            && !self.text.ends_with(char::is_whitespace)
        {
            self.append(
                " ",
                &Context {
                    style: BodySpan::default(),
                    ..ctx.clone()
                },
            );
        }
        self.append(kept, ctx);
        self.space = false;
    }

    fn words(&mut self, text: &str, ctx: &Context) {
        let words = text.split_ascii_whitespace().collect::<Vec<_>>().join(" ");
        if !words.is_empty() {
            if self.open.is_some()
                && (self.space || text.starts_with(|c: char| c.is_ascii_whitespace()))
                && !self.text.ends_with(['\n', '\t'])
            {
                self.append(
                    " ",
                    &Context {
                        style: BodySpan::default(),
                        ..ctx.clone()
                    },
                );
            }
            self.append(&words, ctx);
        }
        self.space = text.ends_with(|c: char| c.is_ascii_whitespace());
    }

    fn html(root: ElementRef<'_>) -> Self {
        let mut body = Self::default();
        let mut pending = vec![Visit::Element(root, Context::default())];
        while let Some(visit) = pending.pop() {
            match visit {
                Visit::Element(node, ctx) => body.element(node, ctx, &mut pending),
                Visit::Text(text, ctx) => body.prose(text, &ctx),
                Visit::EndBlock => body.end_block(),
            }
        }
        body.end_block();
        body
    }

    fn element<'a>(
        &mut self,
        node: ElementRef<'a>,
        mut ctx: Context,
        pending: &mut Vec<Visit<'a>>,
    ) {
        let el = node.value();
        let name = el.name();
        let style = el.attr("style").unwrap_or_default();
        if matches!(name, "head" | "style")
            || stripped(name)
            || el.attr("hidden").is_some()
            || el.attr("aria-hidden") == Some("true")
            || declared(style, "display").is_some_and(|v| v == "none")
            || declared(style, "visibility").is_some_and(|v| v == "hidden")
        {
            return;
        }
        if let Some(value) = declared(style, "white-space") {
            ctx.white_space = match value.as_str() {
                "pre" | "pre-wrap" | "break-spaces" => WhiteSpace::Preserve,
                "pre-line" => WhiteSpace::Lines,
                "inherit" | "unset" => ctx.white_space,
                _ => WhiteSpace::Collapse,
            }
        }
        for declaration in style.split(';') {
            let Some((key, value)) = declaration.split_once(':') else {
                continue;
            };
            let value = value
                .trim()
                .trim_end_matches("!important")
                .trim()
                .to_ascii_lowercase();
            match key.trim().to_ascii_lowercase().as_str() {
                "font-weight" => {
                    ctx.style.bold = value == "bold" || value.parse::<u16>().is_ok_and(|w| w >= 600)
                }
                "font-style" => ctx.style.italic = matches!(value.as_str(), "italic" | "oblique"),
                _ => {}
            }
        }
        let block = matches!(
            name,
            "p" | "div"
                | "section"
                | "article"
                | "address"
                | "header"
                | "footer"
                | "figure"
                | "figcaption"
                | "blockquote"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "pre"
                | "tr"
                | "table"
                | "li"
                | "dl"
                | "dt"
                | "dd"
        );
        if block {
            self.end_block();
        }
        if matches!(name, "td" | "th") && self.open.is_some() {
            self.append("\t", &ctx);
            self.space = false;
        }
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                ctx.kind = BodyKind::Heading(name.as_bytes()[1] - b'0')
            }
            "blockquote" => ctx.quote_depth = ctx.quote_depth.saturating_add(1),
            "div" if gmail_quote(node) => ctx.quote_depth = ctx.quote_depth.saturating_add(1),
            "strong" | "b" | "th" | "dt" => ctx.style.bold = true,
            "em" | "i" => ctx.style.italic = true,
            "code" | "kbd" | "samp" => ctx.style.code = true,
            "a" => ctx.style.url = el.attr("href").and_then(message_link),
            "pre" => ctx.kind = BodyKind::Preformatted,
            "br" => {
                if self.open.is_some() {
                    self.append("\n", &ctx);
                }
                self.space = false;
                return;
            }
            "hr" => {
                self.end_block();
                return;
            }
            "img" => {
                if spacer_image(el) {
                    return;
                }
                let alt = el
                    .attr("alt")
                    .filter(|s| !s.is_empty())
                    .or_else(|| el.attr("title"))
                    .unwrap_or_default();
                if let Some(cid) = image_source(el).and_then(crate::InlineImage::content_id) {
                    self.end_block();
                    ctx.kind = BodyKind::InlineImage { cid };
                    let fallback = if alt.is_empty() {
                        ctx.style.url.as_deref().unwrap_or("")
                    } else {
                        alt
                    };
                    self.append(fallback, &ctx);
                    self.end_block();
                } else if !alt.is_empty() {
                    self.prose(alt, &ctx);
                }
                return;
            }
            "ul" | "ol" => {
                self.end_block();
                ctx.list_depth = ctx.list_depth.saturating_add(1);
                let mut next = el
                    .attr("start")
                    .and_then(|n| n.parse::<i64>().ok())
                    .unwrap_or(1);
                let mut items = Vec::new();
                for item in node.child_elements().filter(|n| n.value().name() == "li") {
                    next = item
                        .attr("value")
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(next);
                    let marker = if name == "ol" {
                        format!("{next}.")
                    } else {
                        "•".into()
                    };
                    ctx.kind = BodyKind::ListItem {
                        marker,
                        depth: ctx.list_depth,
                    };
                    items.push(Visit::Element(item, ctx.clone()));
                    next = next.saturating_add(1);
                }
                pending.extend(items.into_iter().rev());
                return;
            }
            _ => {}
        }
        if block {
            pending.push(Visit::EndBlock);
        }
        for child in node.children().rev() {
            if let Some(text) = child.value().as_text() {
                pending.push(Visit::Text(text, ctx.clone()));
            } else if let Some(element) = ElementRef::wrap(child) {
                pending.push(Visit::Element(element, ctx.clone()));
            }
        }
    }
}

/// Whether an HTML body has a visual design of its own and should be drawn as authored. HTML
/// that only marks up text (paragraphs, emphasis, text colors and sizes, links, lists, quotes and
/// inline images) reads as plain text in the app's theme instead. Hidden markup does not count.
pub fn designed_html(html: &Html) -> bool {
    let mut pending = vec![(html.root_element(), false)];
    while let Some((node, quoted)) = pending.pop() {
        if hidden(node) {
            continue;
        }
        if designed(node, quoted) {
            return true;
        }
        let quoted = quoted || node.value().name() == "blockquote" || gmail_quote(node);
        pending.extend(node.child_elements().map(|child| (child, quoted)));
    }
    false
}

/// A Gmail wrapper sometimes contains a real blockquote and sometimes is the quote itself.
/// Keep the attribution outside the quote when a blockquote already marks the quoted text.
fn gmail_quote(node: ElementRef<'_>) -> bool {
    let el = node.value();
    el.name() == "div"
        && el.classes().any(|name| name == "gmail_quote")
        && !node
            .child_elements()
            .any(|child| child.value().name() == "blockquote")
}

/// The image candidate used by both the structured reader and the HTML reader.
pub fn image_source(el: &scraper::node::Element) -> Option<&str> {
    let source = |key| el.attr(key).map(str::trim).filter(|s| !s.is_empty());
    source("src")
        .or_else(|| source("data-src"))
        .or_else(|| el.attr("srcset")?.split_whitespace().next())
}

/// Whether an image is a spacer or tracking pixel: one CSS pixel or less across or high, with an
/// inline style in pixels or points overriding the attribute.
pub fn spacer_image(el: &scraper::node::Element) -> bool {
    let pixels = |v: &str| {
        let v = v.trim();
        let (number, scale) = match v.strip_suffix("pt") {
            Some(points) => (points, 4. / 3.),
            None => (v.strip_suffix("px").unwrap_or(v), 1.),
        };
        number.trim().parse::<f32>().ok().map(|n| n * scale)
    };
    let style = el.attr("style").unwrap_or_default();
    ["width", "height"].iter().any(|a| {
        declared(style, a)
            .as_deref()
            .and_then(pixels)
            .or_else(|| el.attr(a).and_then(pixels))
            .is_some_and(|v| v <= 1.)
    })
}

/// Whether an element shows any text, leaving out hidden and invisible descendants.
fn shows_text(node: ElementRef<'_>) -> bool {
    let mut pending = vec![node];
    while let Some(node) = pending.pop() {
        for child in node.children() {
            match ElementRef::wrap(child) {
                Some(element) => {
                    let style = element.value().attr("style").unwrap_or_default();
                    if !hidden(element)
                        && declared(style, "visibility").is_none_or(|v| v != "hidden")
                    {
                        pending.push(element);
                    }
                }
                None if child
                    .value()
                    .as_text()
                    .is_some_and(|t| !t.trim().is_empty()) =>
                {
                    return true;
                }
                None => {}
            }
        }
    }
    false
}

/// Markup neither reader shows.
fn hidden(node: ElementRef<'_>) -> bool {
    let el = node.value();
    el.attr("hidden").is_some()
        || stripped(el.name())
        || declared(el.attr("style").unwrap_or_default(), "display").is_some_and(|v| v == "none")
}

/// Some mailers put the entire letter in one full-width cell. Leave the contents
/// to the normal traversal. Any extra rows, columns, fixed dimensions or borders
/// still need the authored layout.
fn text_wrapper(table: ElementRef<'_>) -> bool {
    fn only_child(parent: ElementRef<'_>) -> Option<ElementRef<'_>> {
        let mut children = parent.child_elements();
        let first = children.next()?;
        children.next().is_none().then_some(first)
    }
    let Some(mut row) = only_child(table) else {
        return false;
    };
    if row.value().name() == "tbody" {
        let Some(child) = only_child(row) else {
            return false;
        };
        row = child;
    }
    let Some(cell) = only_child(row) else {
        return false;
    };
    row.value().name() == "tr"
        && cell.value().name() == "td"
        && [table, row, cell].iter().all(|node| {
            let el = node.value();
            el.attr("width")
                .is_none_or(|v| matches!(v.trim(), "" | "100%" | "auto"))
                && el.attr("height").is_none()
                && el.attr("border").is_none_or(|v| v.trim() == "0")
        })
}

fn designed(node: ElementRef<'_>, quoted: bool) -> bool {
    let el = node.value();
    let style = el.attr("style").unwrap_or_default();
    match el.name() {
        "style" => return node.text().any(designed_stylesheet),
        "table" if !text_wrapper(node) => return true,
        "center" | "button" => return true,
        // Inline images belong to the text, and tracking pixels draw nothing.
        "img" => {
            return image_source(el)
                .is_some_and(|src| crate::InlineImage::content_id(src).is_none())
                && !spacer_image(el)
                && declared(style, "visibility").as_deref() != Some("hidden");
        }
        _ => {}
    }
    // The structured reader leaves out text hidden from assistive technology; the page shows it.
    if el.attr("aria-hidden") == Some("true") && shows_text(node) {
        return true;
    }
    el.attr("bgcolor").is_some_and(|color| !plain_paper(color))
        || el.attr("background").is_some_and(|v| !v.trim().is_empty())
        || (!style.is_empty() && designed_declarations(style, StyleContext::inline(node, quoted)))
}

/// Whether a stylesheet has a rule giving the page a layout or surface. Font definitions and
/// Outlook's page setup are not part of the message's appearance in a reader.
fn designed_stylesheet(css: &str) -> bool {
    let css = css.replace("<!--", "").replace("-->", "");
    let mut rules = String::with_capacity(css.len());
    let mut rest = css.as_str();
    while let Some(start) = rest.find("/*") {
        rules.push_str(&rest[..start]);
        rest = rest[start + 2..]
            .split_once("*/")
            .map_or("", |(_, after)| after);
    }
    rules.push_str(rest);
    rules.split('}').any(|rule| {
        let Some((head, body)) = rule.rsplit_once('{') else {
            return false;
        };
        let selector = head.rsplit('{').next().unwrap_or_default().trim();
        !selector.starts_with("@font-face")
            && !selector.starts_with("@page")
            && designed_declarations(body, StyleContext::Stylesheet(selector))
    })
}

enum StyleContext<'a> {
    Stylesheet(&'a str),
    Page,
    Separator,
    Inline,
    QuotedParagraph,
    QuotedList,
    QuotedItem,
}

impl StyleContext<'_> {
    /// Pasted replies often limit the line length of individual paragraphs and use
    /// flex columns for ordinary bullets. Descendants still get their own design check.
    fn inline(node: ElementRef<'_>, quoted: bool) -> Self {
        let el = node.value();
        match el.name() {
            "html" | "body" => return Self::Page,
            "blockquote" | "hr" => return Self::Separator,
            "div"
                if el.attr("id") == Some("divRplyFwdMsg")
                    || el.classes().any(|name| name == "gmail_quote") =>
            {
                return Self::Separator;
            }
            _ if !quoted => return Self::Inline,
            _ => {}
        }
        match el.name() {
            "div" | "p"
                if node.child_elements().all(|child| {
                    matches!(
                        child.value().name(),
                        "span" | "b" | "i" | "em" | "strong" | "a" | "br"
                    )
                }) =>
            {
                Self::QuotedParagraph
            }
            "ul" | "ol"
                if declared(el.attr("style").unwrap_or_default(), "flex-direction").as_deref()
                    == Some("column") =>
            {
                Self::QuotedList
            }
            "li" => Self::QuotedItem,
            _ => Self::Inline,
        }
    }
}

/// Whether declarations go beyond styling text. The structured reader applies `display: none`,
/// `visibility` and `white-space` only from inline styles; in a stylesheet only the authored
/// layout would apply them.
fn designed_declarations(css: &str, context: StyleContext<'_>) -> bool {
    let inline = !matches!(context, StyleContext::Stylesheet(_));
    // Only ignore resets when every selector targets the page or a reply separator.
    let context = match context {
        StyleContext::Stylesheet(selector)
            if selector
                .split(',')
                .all(|s| matches!(s.trim(), "html" | "body")) =>
        {
            StyleContext::Page
        }
        StyleContext::Stylesheet(selector)
            if selector.split(',').all(|s| {
                matches!(
                    s.trim(),
                    "blockquote" | "hr" | ".gmail_quote" | "#divRplyFwdMsg"
                )
            }) =>
        {
            StyleContext::Separator
        }
        other => other,
    };
    css.split(';').any(|declaration| {
        let Some((property, value)) = declaration.split_once(':') else {
            return false;
        };
        let property = property.trim().to_ascii_lowercase();
        let inline_only = matches!(property.as_str(), "visibility" | "white-space");
        if text_property(&property) && (inline || !inline_only) {
            return false;
        }
        let value = value.trim().to_ascii_lowercase();
        let value = value.trim_end_matches("!important").trim();
        if matches!(context, StyleContext::Separator) && property.starts_with("border") {
            return false;
        }
        if matches!(
            (&context, property.as_str(), value),
            (StyleContext::Page, "height" | "min-height", "100%")
                | (StyleContext::QuotedParagraph, "max-width", _)
                | (StyleContext::QuotedList, "display", "flex")
                | (StyleContext::QuotedList, "flex-direction", "column")
                | (
                    StyleContext::QuotedItem,
                    "align-self",
                    "start" | "flex-start"
                )
        ) {
            return false;
        }
        match property.as_str() {
            "background" | "background-color" => !plain_paper(value),
            "background-image" | "box-shadow" => value != "none",
            "display" if inline && value == "none" => false,
            "display" => !matches!(value, "block" | "inline"),
            "width" | "max-width" => !matches!(value, "100%" | "auto" | "none"),
            "height" => value != "auto",
            "min-width" | "min-height" => !matches!(value, "0" | "0px" | "0pt" | "auto"),
            "box-sizing" | "border-collapse" | "border-spacing" => false,
            "border" | "border-width" | "outline" | "border-radius" => {
                !matches!(value, "0" | "0px" | "0pt" | "none" | "0 none")
            }
            _ => true,
        }
    })
}

/// A background that is the page itself, including common CSS encodings of white.
fn plain_paper(value: &str) -> bool {
    let value = value.trim().to_ascii_lowercase();
    let value = value.split_ascii_whitespace().collect::<String>();
    matches!(
        value.as_str(),
        "" | "none"
            | "transparent"
            | "white"
            | "window"
            | "#fff"
            | "#ffffff"
            | "#ffff"
            | "#ffffffff"
            | "rgb(255,255,255)"
            | "rgba(255,255,255,1)"
            | "rgba(0,0,0,0)"
            | "rgba(255,255,255,0)"
            | "rgb(100%,100%,100%)"
            | "whitenone"
            | "nonewhite"
            | "#fffnone"
            | "#ffffffnone"
    )
}

/// CSS properties that style text without giving the page a layout or a surface of its own.
fn text_property(property: &str) -> bool {
    property.starts_with("font")
        || property.starts_with("text-")
        || property.starts_with("margin")
        || property.starts_with("padding")
        || property.starts_with('-')
        || property.starts_with("mso-")
        || matches!(
            property,
            "color"
                | "line-height"
                | "letter-spacing"
                | "word-spacing"
                | "white-space"
                | "word-wrap"
                | "overflow-wrap"
                | "word-break"
                | "direction"
                | "unicode-bidi"
                | "vertical-align"
                | "caret-color"
                | "orphans"
                | "widows"
                | "visibility"
                | "list-style"
                | "list-style-type"
                | "line-break"
                | "hyphens"
                | "tab-size"
                | "tab-stops"
                | "behavior"
                | "page"
                | "panose-1"
        )
}

/// `pre-line` text: runs of spaces and tabs become one space, and none stays beside a line break.
fn collapse_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for c in text.chars() {
        match c {
            ' ' | '\t' | '\r' => space = true,
            '\n' => {
                while out.ends_with(' ') {
                    out.pop();
                }
                out.push('\n');
                space = false;
            }
            c => {
                if space && !out.ends_with('\n') {
                    out.push(' ');
                }
                space = false;
                out.push(c);
            }
        }
    }
    if space && !out.ends_with('\n') {
        out.push(' ');
    }
    out
}

/// The value an inline style gives `property`, lowercased: the last declaration wins unless an
/// earlier one is `!important`.
fn declared(style: &str, property: &str) -> Option<String> {
    let mut found: Option<(String, bool)> = None;
    for declaration in style.split(';') {
        let Some((key, value)) = declaration.split_once(':') else {
            continue;
        };
        if !key.trim().eq_ignore_ascii_case(property) {
            continue;
        }
        let value = value.trim().to_ascii_lowercase();
        let priority = value
            .strip_suffix("important")
            .and_then(|v| v.trim_end().strip_suffix('!'));
        let important = priority.is_some();
        if found.as_ref().is_some_and(|(_, kept)| *kept && !important) {
            continue;
        }
        found = Some((priority.unwrap_or(&value).trim().to_string(), important));
    }
    found.map(|(value, _)| value)
}

/// Embedded content neither reader shows: the HTML renderer strips it, the structured reader
/// skips it.
fn stripped(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "template"
            | "noscript"
            | "iframe"
            | "object"
            | "embed"
            | "svg"
            | "audio"
            | "video"
            | "input"
    )
}

/// A letter's text with its inline styles and blocks, as the structured reader shows it.
pub type StructuredBody = (String, Vec<BodySpan>, Vec<BodyBlock>);

/// The structured body of an HTML message.
pub fn html_body(html: &Html) -> StructuredBody {
    let body = Body::html(html.root_element());
    (body.text, body.spans, body.blocks)
}

/// The text of an HTML fragment, such as a note an address book keeps as HTML.
pub fn html_text(html: &str) -> String {
    html_body(&Html::parse_fragment(html)).0.trim().to_owned()
}

/// Return the structured body and whether it fully represents the HTML alternative.
pub(crate) fn read(message: &Message<'_>) -> (StructuredBody, bool) {
    if let Some(PartType::Html(html)) = message.html_part(0).map(|p| &p.body) {
        let doc = Html::parse_document(html);
        let body = html_body(&doc);
        if !body.2.is_empty()
            || !matches!(
                message.text_part(0).map(|p| &p.body),
                Some(PartType::Text(_))
            )
        {
            return (body, !designed_html(&doc));
        }
    }
    let text = message.body_text(0).unwrap_or_default().into_owned();
    let spans = linkify::LinkFinder::new()
        .links(&text)
        .filter_map(|link| {
            Some(BodySpan {
                range: link.start()..link.end(),
                url: Some(message_link(link.as_str())?),
                ..Default::default()
            })
        })
        .collect();
    let blocks = plain_quotes(&text);
    ((text, spans, blocks), false)
}

/// Keep the persisted plain body unchanged. Display quoted lines without their wire prefixes.
fn plain_quotes(text: &str) -> Vec<BodyBlock> {
    if !text.lines().any(|line| line.starts_with('>')) {
        return Vec::new();
    }
    let mut blocks = Vec::new();
    let mut plain_start = 0;
    let mut offset = 0;
    let mut push = |start: usize, end: usize, depth| {
        let content = text[start..end].trim_matches(['\r', '\n']);
        if !content.is_empty() {
            let leading =
                text[start..end].len() - text[start..end].trim_start_matches(['\r', '\n']).len();
            let start = start + leading;
            blocks.push(BodyBlock {
                range: start..start + content.len(),
                quote_depth: depth,
                kind: BodyKind::Paragraph,
            });
        }
    };
    for line in text.split_inclusive('\n') {
        let next = offset + line.len();
        if line.starts_with('>') {
            push(plain_start, offset, 0);
            let mut depth = 0u8;
            let mut rest = line;
            while let Some(inner) = rest.strip_prefix('>') {
                depth = depth.saturating_add(1);
                rest = inner.strip_prefix(' ').unwrap_or(inner);
            }
            push(next - rest.len(), next, depth);
            plain_start = next;
        }
        offset = next;
    }
    push(plain_start, text.len(), 0);
    blocks
}

/// Retain the actionable destination of an HTML link when quoting into a plain-text draft.
pub(crate) fn with_link_destinations(text: &str, spans: &[BodySpan]) -> String {
    let mut result = String::new();
    let mut cursor = 0;
    let mut links = spans
        .iter()
        .filter(|span| {
            span.url.is_some() && !span.range.is_empty() && text.get(span.range.clone()).is_some()
        })
        .peekable();
    while let Some(link) = links.next() {
        let start = link.range.start;
        if start < cursor {
            continue;
        }
        let mut end = link.range.end;
        while let Some(next) = links.next_if(|next| {
            next.url == link.url
                && next.range.start >= end
                && text[end..next.range.start]
                    .bytes()
                    .all(|b| matches!(b, b' ' | b'\t'))
        }) {
            end = next.range.end;
        }
        result.push_str(&text[cursor..end]);
        if let Some(url) = &link.url
            && message_link(&text[start..end]).as_ref() != Some(url)
        {
            result.push_str(" <");
            result.push_str(url);
            result.push('>');
        }
        cursor = end;
    }
    result.push_str(&text[cursor..]);
    result
}
