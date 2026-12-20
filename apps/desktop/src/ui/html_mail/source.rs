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

/// How deep elements may nest. Newsletters nest layout tables, four elements each, about twenty
/// deep; what lies deeper than this is left out, as layout recurses.
const MAX_DEPTH: usize = 256;

/// Attributes that take part in how a letter looks.
const KEPT_ATTRIBUTES: &[&str] = &[
    "class",
    "id",
    "style",
    "align",
    "valign",
    "bgcolor",
    "background",
    "width",
    "height",
    "colspan",
    "rowspan",
    "span",
    "nowrap",
    "cellpadding",
    "cellspacing",
    "border",
    "bordercolor",
    "text",
    "hspace",
    "vspace",
    "noshade",
    "clear",
    "color",
    "face",
    "size",
    "dir",
    "lang",
    "media",
    "type",
    "start",
    "value",
    "alt",
    "role",
    "title",
    "scope",
    "aria-label",
];

/// The doctype decides between standards and quirks mode, which lay letters out differently.
fn doctype(doc: &Html) -> String {
    let found = doc
        .tree
        .root()
        .children()
        .find_map(|node| match node.value() {
            Node::Doctype(doctype) => Some(doctype),
            _ => None,
        });
    let Some(doctype) = found else {
        return String::new();
    };
    // Identifiers cannot hold the quotes around them once the marks in them are gone.
    let quoted = |id: &str| format!("\"{}\"", id.replace(['"', '>'], ""));
    let ids = match (doctype.public_id(), doctype.system_id()) {
        ("", "") => String::new(),
        ("", system) => format!(" SYSTEM {}", quoted(system)),
        (public, "") => format!(" PUBLIC {}", quoted(public)),
        (public, system) => format!(" PUBLIC {} {}", quoted(public), quoted(system)),
    };
    format!("<!DOCTYPE {}{ids}>", doctype.name().replace('>', ""))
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
        source.html.push_str(&doctype(&doc));
        source.write(doc.root_element(), images, &mut 12_000_000, 0);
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
        if depth > MAX_DEPTH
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
            let raw = mail_core::image_source(el).unwrap_or_default();
            let key = if mail_core::spacer_image(el) {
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
            if KEPT_ATTRIBUTES.contains(&attr) {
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
            // `stretch` fits pictures into the pane without squeezing small ones in table cells.
            self.html.push_str(
                "<style>body{margin:0;font:15px sans-serif}img{max-width:stretch}a{max-width:100%}</style>",
            );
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rewritten(html: &str) -> String {
        match Source::parse(html, &mut ReaderImages::default()) {
            Parsed::Designed(source) => source.html,
            _ => panic!("not a designed letter: {html}"),
        }
    }

    #[test]
    fn the_doctype_should_reach_the_renderer() {
        const LEGACY: &str = r#"<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">"#;
        for doctype in ["", "<!DOCTYPE html>", LEGACY] {
            let html = rewritten(&format!(
                r#"{doctype}<table width="300"><tr><td>Text</td></tr></table>"#
            ));
            assert!(html.starts_with(&format!("{doctype}<html")), "{html}");
        }
    }

    #[test]
    fn attributes_that_place_things_should_reach_the_renderer() {
        for attribute in [
            r#"bordercolor="red""#,
            r#"nowrap="""#,
            r#"span="2""#,
            r#"hspace="4""#,
            r#"clear="all""#,
        ] {
            let html = rewritten(&format!(
                "<table width=300><tr><td {attribute}>Text</td></tr></table>"
            ));
            assert!(html.contains(attribute), "{attribute} in {html}");
        }
    }

    #[test]
    fn text_in_deeply_nested_tables_should_stay() {
        let html = format!(
            "{}Deep text{}",
            "<table width=300><tr><td>".repeat(40),
            "</td></tr></table>".repeat(40)
        );
        assert!(rewritten(&html).contains("Deep text"));
    }
}
