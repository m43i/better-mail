//! Prepare a passive document. Layout and the CSS cascade belong to litehtml.
use super::{ReaderImages, images};
use scraper::{ElementRef, Html, Node};
use std::collections::HashSet;

#[derive(Clone)]
pub(super) enum Role {
    Text(String),
    Image(String),
    Link { url: String, label: String },
}
pub(super) struct Source {
    pub html: String,
    pub regions: Vec<Role>,
    pub images: HashSet<String>,
    pub remote: Vec<String>,
}

fn escaped(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// What reading an HTML body found.
pub(super) enum Parsed {
    Designed(Source),
    /// Plain HTML, as the structured reader shows it.
    Plain(mail_core::StructuredBody),
    /// Too large to read again; the stored structured body stands.
    TooLarge,
}

impl Source {
    pub fn parse(raw: &str, images: &mut ReaderImages) -> Parsed {
        if raw.len() > 2 * 1024 * 1024 {
            return Parsed::TooLarge;
        }
        let doc = Html::parse_document(raw);
        if doc.tree.nodes().take(12001).count() > 12000 {
            return Parsed::TooLarge;
        }
        if !mail_core::designed_html(&doc) {
            return Parsed::Plain(mail_core::html_body(&doc));
        }
        let mut source = Self {
            html: String::with_capacity(raw.len()),
            images: HashSet::new(),
            remote: Vec::new(),
            regions: Vec::new(),
        };
        source.write(doc.root_element(), images, &mut 12_000_000, 0);
        source.html = litehtml::html::preprocess_attrs(&source.html);
        Parsed::Designed(source)
    }
    fn write(
        &mut self,
        node: ElementRef<'_>,
        images: &mut ReaderImages,
        pixels: &mut u64,
        depth: usize,
    ) {
        let el = node.value();
        let tag = match el.name() {
            "form" => "div",
            "button" => "span",
            tag => tag,
        };
        if depth > 64
            || el.attr("hidden").is_some()
            || matches!(
                tag,
                "script"
                    | "iframe"
                    | "object"
                    | "embed"
                    | "link"
                    | "meta"
                    | "base"
                    | "input"
                    | "svg"
                    | "audio"
                    | "video"
                    | "noscript"
                    | "template"
            )
        {
            return;
        }
        let mut src = None;
        let mut role = None;
        if tag == "img" {
            let spacer = ["width", "height"].iter().any(|a| {
                el.attr(a)
                    .and_then(|v| v.trim_end_matches("px").parse::<u32>().ok())
                    .is_some_and(|v| v <= 1)
            });
            let raw = el
                .attr("src")
                .filter(|v| !v.trim().is_empty())
                .or_else(|| el.attr("data-src"))
                .or_else(|| el.attr("srcset")?.split_whitespace().next())
                .unwrap_or("")
                .trim();
            let key = if spacer {
                None
            } else if let Some(cid) = mail_core::InlineImage::content_id(raw) {
                Some(cid)
            } else if let Some(url) = images::https_image(raw) {
                let url = url.to_string();
                if !self.remote.contains(&url) && self.remote.len() < 32 {
                    self.remote.push(url.clone())
                }
                Some(url)
            } else {
                images::data_image(raw, images, pixels)
            };
            if let Some(key) = key {
                // Short inert source names also prevent giant data URIs reaching the layout engine.
                src = if key.starts_with("https://") {
                    Some(key)
                } else {
                    let name = format!("bm-inline:{key}");
                    self.images.insert(key);
                    Some(name)
                };
            }
            role = Some(Role::Image(el.attr("alt").unwrap_or("").into()));
        } else if tag == "a"
            && let Some(url) = el.attr("href").and_then(mail_core::message_link)
        {
            let text = node.text().collect::<String>();
            role = Some(Role::Link {
                label: if text.trim().is_empty() {
                    url.clone()
                } else {
                    text.trim().into()
                },
                url,
            });
        } else if matches!(
            tag,
            "p" | "div"
                | "li"
                | "td"
                | "th"
                | "h1"
                | "h2"
                | "h3"
                | "h4"
                | "h5"
                | "h6"
                | "blockquote"
                | "pre"
                | "body"
        ) && node.child_elements().all(|e| {
            matches!(
                e.value().name(),
                "a" | "b"
                    | "i"
                    | "em"
                    | "strong"
                    | "span"
                    | "font"
                    | "u"
                    | "br"
                    | "code"
                    | "small"
                    | "sup"
                    | "sub"
            )
        }) {
            let text = node
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            if !text.is_empty() {
                role = Some(Role::Text(text))
            }
        }
        self.html.push('<');
        self.html.push_str(tag);
        for (attr, value) in el.attrs() {
            if matches!(
                attr,
                "class"
                    | "id"
                    | "style"
                    | "align"
                    | "valign"
                    | "bgcolor"
                    | "background"
                    | "width"
                    | "height"
                    | "colspan"
                    | "rowspan"
                    | "cellpadding"
                    | "cellspacing"
                    | "border"
                    | "color"
                    | "face"
                    | "size"
                    | "dir"
                    | "lang"
                    | "media"
                    | "type"
                    | "start"
                    | "alt"
                    | "role"
                    | "title"
                    | "scope"
                    | "aria-label"
            ) {
                self.html
                    .push_str(&format!(" {attr}=\"{}\"", escaped(value)));
            }
        }
        if let Some(src) = src {
            self.html.push_str(&format!(" src=\"{}\"", escaped(&src)))
        }
        if let Some(role) = role {
            if let Role::Link { url, .. } = &role {
                self.html.push_str(&format!(" href=\"{}\"", escaped(url)))
            }
            self.html
                .push_str(&format!(" data-bm=\"{}\"", self.regions.len()));
            self.regions.push(role);
        }
        self.html.push('>');
        if tag == "head" {
            self.html.push_str("<style>body{margin:0;font:15px sans-serif}img,a{max-width:100%}table{border-spacing:0}td,th{padding:0}</style>");
        }
        if matches!(
            tag,
            "br" | "img" | "hr" | "wbr" | "col" | "source" | "area" | "track"
        ) {
            return;
        }
        for child in node.children() {
            if let Some(element) = ElementRef::wrap(child) {
                self.write(element, images, pixels, depth + 1)
            } else if let Node::Text(text) = child.value() {
                if tag == "style" {
                    self.html.push_str(text)
                } else {
                    self.html.push_str(&escaped(text))
                }
            }
        }
        self.html.push_str(&format!("</{tag}>"));
    }
}
