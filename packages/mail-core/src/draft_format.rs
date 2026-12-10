//! Portable inline styling for editable drafts. Byte ranges refer to the unmodified UTF-8 body.
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum InlineStyle {
    Bold,
    Italic,
    Link(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DraftSpan {
    pub range: Range<usize>,
    pub style: InlineStyle,
}

pub fn web_address(value: &str) -> Option<String> {
    parse_web_address(value).map(Into::into)
}

/// Parse an HTTP(S) destination for display and opening using the same normalized URL.
pub fn parse_web_address(value: &str) -> Option<url::Url> {
    let url = url::Url::parse(value.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https") && url.has_host()).then_some(url)
}

#[derive(Default)]
struct Boundary<'a> {
    start: Vec<&'a DraftSpan>,
    end: Vec<&'a DraftSpan>,
}

pub(super) fn alternatives(body: &str, spans: &[DraftSpan]) -> Option<(String, String)> {
    let mut boundaries = std::collections::BTreeMap::<usize, Boundary<'_>>::new();
    for span in spans {
        if span.range.is_empty() || body.get(span.range.clone()).is_none() {
            continue;
        }
        if let InlineStyle::Link(url) = &span.style
            && web_address(url).is_none()
        {
            continue;
        }
        boundaries
            .entry(span.range.start)
            .or_default()
            .start
            .push(span);
        boundaries.entry(span.range.end).or_default().end.push(span);
    }
    if boundaries.is_empty() {
        return None;
    }
    boundaries.entry(body.len()).or_default();
    let mut plain = String::new();
    let mut html = String::from("<div style=\"white-space:pre-wrap\">");
    let mut active: Vec<&DraftSpan> = Vec::new();
    let mut offset = 0;
    for (next, boundary) in boundaries {
        let run = &body[offset..next];
        plain.push_str(run);
        if !run.is_empty() {
            let bold = active.iter().any(|s| s.style == InlineStyle::Bold);
            let italic = active.iter().any(|s| s.style == InlineStyle::Italic);
            let link = active.iter().rev().find_map(|s| match &s.style {
                InlineStyle::Link(url) => Some(url),
                _ => None,
            });
            if let Some(url) = link {
                html.push_str("<a href=\"");
                html.push_str(&quick_xml::escape::escape(url.as_str()));
                html.push_str("\">");
            }
            if bold {
                html.push_str("<strong>");
            }
            if italic {
                html.push_str("<em>");
            }
            html.push_str(&quick_xml::escape::escape(run).replace('\n', "<br>"));
            if italic {
                html.push_str("</em>");
            }
            if bold {
                html.push_str("</strong>");
            }
            if link.is_some() {
                html.push_str("</a>");
            }
        }
        for span in boundary.end {
            if let InlineStyle::Link(url) = &span.style
                && body[span.range.clone()].trim() != url
            {
                plain.push_str(" <");
                plain.push_str(url);
                plain.push('>');
            }
        }
        active.retain(|span| span.range.end > next);
        active.extend(boundary.start);
        offset = next;
    }
    html.push_str("</div>");
    Some((plain, html))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attachment, Draft};
    use mail_parser::MessageParser;

    #[test]
    fn formatted_drafts_deliver_html_plain_text_and_attachments_in_one_message() {
        let label = "café";
        let address = "https://example.org/menu?a=1&b=2";
        let draft = Draft {
            to: "reader@example.org".into(),
            body: format!("{label} <today>"),
            formatting: vec![
                DraftSpan {
                    range: 0..label.len(),
                    style: InlineStyle::Bold,
                },
                DraftSpan {
                    range: 0..label.len(),
                    style: InlineStyle::Link(address.into()),
                },
                DraftSpan {
                    range: 3..label.len(),
                    style: InlineStyle::Italic,
                },
            ],
            attachments: vec![Attachment {
                name: "notes.txt".into(),
                bytes: vec![0, 255, 42],
            }],
            ..Default::default()
        };
        let raw = draft.mime("from@example.org", true).unwrap().formatted();
        let msg = MessageParser::default().parse(&raw).unwrap();
        assert_eq!(
            msg.body_text(0).unwrap().trim_end(),
            format!("{label} <{address}> <today>")
        );
        let html = msg.body_html(0).unwrap();
        assert!(html.contains("<em>é</em>") && html.contains("<strong>caf</strong>"));
        assert!(html.contains("&amp;b=2") && html.contains("&lt;today&gt;"));
        assert_eq!(msg.attachments().next().unwrap().contents(), &[0, 255, 42]);
    }

    #[test]
    fn malformed_styles_cannot_split_a_character_or_add_an_active_url() {
        let invalid = vec![
            DraftSpan {
                range: 1..9,
                style: InlineStyle::Bold,
            },
            DraftSpan {
                range: 0..1,
                style: InlineStyle::Italic,
            },
            DraftSpan {
                range: 0..2,
                style: InlineStyle::Link("javascript:alert(1)".into()),
            },
        ];
        assert!(alternatives("é", &invalid).is_none());
    }
}
