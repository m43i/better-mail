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
        if ctx.kind == BodyKind::Preformatted {
            self.append(text, ctx);
            return;
        }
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
        if matches!(
            name,
            "head" | "script" | "style" | "template" | "iframe" | "object" | "embed" | "svg"
        ) || el.attr("hidden").is_some()
            || el.attr("aria-hidden") == Some("true")
        {
            return;
        }
        for declaration in el.attr("style").unwrap_or_default().split(';') {
            let Some((key, value)) = declaration.split_once(':') else {
                continue;
            };
            let value = value
                .trim()
                .trim_end_matches("!important")
                .trim()
                .to_ascii_lowercase();
            match key.trim().to_ascii_lowercase().as_str() {
                "display" if value == "none" => return,
                "visibility" if value == "hidden" => return,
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
                let alt = el
                    .attr("alt")
                    .filter(|s| !s.is_empty())
                    .or_else(|| el.attr("title"))
                    .unwrap_or_default();
                if let Some(cid) = el.attr("src").and_then(crate::InlineImage::content_id) {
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

pub(crate) fn read(message: &Message<'_>) -> (String, Vec<BodySpan>, Vec<BodyBlock>) {
    if let Some(PartType::Html(html)) = message.html_part(0).map(|p| &p.body) {
        let doc = Html::parse_document(html);
        let body = Body::html(doc.root_element());
        if !body.blocks.is_empty()
            || !matches!(
                message.text_part(0).map(|p| &p.body),
                Some(PartType::Text(_))
            )
        {
            return (body.text, body.spans, body.blocks);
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
    (text, spans, blocks)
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
