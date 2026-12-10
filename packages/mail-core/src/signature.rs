//! A draft remembers which signature the client inserted. Hand-edited text belongs to the author.
use crate::{Draft, DraftSpan};
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftSignature {
    inserted: String,
    /// The attribution line preceding the quoted message in a reply or forward.
    quote: Option<String>,
}

impl DraftSignature {
    pub(crate) fn before_quote(quote: String) -> Self {
        Self {
            inserted: String::new(),
            quote: Some(quote),
        }
    }

    fn range(&self, body: &str) -> Option<Range<usize>> {
        let boundary = self
            .quote
            .as_ref()
            .and_then(|quote| body.rfind(quote))
            .unwrap_or(body.len());
        if let Some(prefix) = body[..boundary].strip_suffix(&self.inserted) {
            return Some(prefix.len()..boundary);
        }
        // Writing after the signature can move it away from the quote or end of the draft.
        // Only replace an unambiguous, intact block followed by a paragraph break.
        let mut positions = body
            .match_indices(&self.inserted)
            .filter_map(|(start, value)| {
                let end = start + value.len();
                (end == body.len() || body[end..].starts_with("\n\n")).then_some(start..end)
            });
        let range = positions.next()?;
        positions.next().is_none().then_some(range)
    }

    pub fn writing_position(&self, body: &str) -> Option<usize> {
        self.range(body).map(|range| range.start)
    }
}

impl Draft {
    /// Apply account settings when creating a draft. Restored drafts already contain their saved text.
    pub fn initialize_signature(&mut self, value: &str) {
        self.signature.get_or_insert_with(Default::default);
        self.change_signature(value);
    }

    /// Switch the managed signature and adjust the byte ranges of authored rich text.
    /// Returns the replaced portion of the old body, which editors can use to move the caret.
    pub fn change_signature(&mut self, value: &str) -> Option<Range<usize>> {
        let signature = self.signature.as_mut()?;
        let Some(old) = signature.range(&self.body) else {
            self.signature = None;
            return None;
        };
        let normalized = value.replace("\r\n", "\n").replace('\r', "\n");
        let text = normalized.trim_end_matches('\n');
        let replacement = if text.trim().is_empty() {
            String::new()
        } else {
            format!("\n\n-- \n{}", text.strip_prefix("-- \n").unwrap_or(text))
        };
        if signature.inserted == replacement {
            return None;
        }
        let mut formatting = Vec::with_capacity(self.formatting.len());
        for span in self.formatting.drain(..) {
            let before = span.range.start..span.range.end.min(old.start);
            if !before.is_empty() {
                formatting.push(DraftSpan {
                    range: before,
                    style: span.style.clone(),
                });
            }
            let after = span.range.start.max(old.end)..span.range.end;
            if !after.is_empty() {
                let shift = |i| i - old.len() + replacement.len();
                formatting.push(DraftSpan {
                    range: shift(after.start)..shift(after.end),
                    style: span.style,
                });
            }
        }
        self.formatting = formatting;
        self.body.replace_range(old.clone(), &replacement);
        signature.inserted = replacement;
        Some(old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InlineStyle, Letter, ReplyMode};

    #[test]
    fn signatures_go_above_quotes_and_change_without_touching_user_formatting() {
        let letter = Letter {
            from: "Avery".into(),
            date: "Thu".into(),
            body: "Original text".into(),
            ..Default::default()
        };
        for mode in [ReplyMode::Reply, ReplyMode::All, ReplyMode::Forward] {
            let mut draft = letter.response(mode, "alex@example.org");
            let quote = draft.body.clone();
            draft.initialize_signature("Alex");
            assert_eq!(draft.body, format!("\n\n-- \nAlex{quote}"));
            draft.body.insert_str(0, "Grüße");
            let quoted = draft.body.find("Original text").unwrap();
            draft.formatting = vec![
                DraftSpan {
                    range: 0.."Grüße".len(),
                    style: InlineStyle::Italic,
                },
                DraftSpan {
                    range: quoted..quoted + 8,
                    style: InlineStyle::Bold,
                },
            ];
            let json = serde_json::to_string(&draft).unwrap();
            let mut restored: Draft = serde_json::from_str(&json).unwrap();
            restored.change_signature("Équipe\r\nStudio");
            assert_eq!(
                restored.body,
                format!("Grüße\n\n-- \nÉquipe\nStudio{quote}")
            );
            assert_eq!(
                &restored.body[restored.formatting[0].range.clone()],
                "Grüße"
            );
            assert_eq!(
                &restored.body[restored.formatting[1].range.clone()],
                "Original"
            );
            restored.change_signature("");
            assert_eq!(restored.body, format!("Grüße{quote}"));
        }
    }

    #[test]
    fn an_intentionally_removed_or_edited_signature_stays_authored_text() {
        let mut draft = Draft::default();
        draft.initialize_signature("Personal");
        draft.body.push_str(" signature with an edit");
        let body = draft.body.clone();
        assert!(draft.change_signature("Work").is_none());
        assert_eq!(draft.body, body);
        assert!(draft.change_signature("Another").is_none());
        let mut legacy: Draft = serde_json::from_str(r#"{"to":"","cc":"","bcc":"","subject":"","body":"My saved note","reply_id":null,"attachments":[]}"#).unwrap();
        legacy.change_signature("Work");
        assert_eq!(legacy.body, "My saved note");
    }
}
