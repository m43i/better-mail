//! Each group combines its conditions with AND. Groups are alternatives (OR).
use lettre::message::Mailboxes;
use mail_core::{MailError, Result, Summary};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Sender,
    SenderDomain,
    Recipient,
    #[default]
    Subject,
    Body,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    #[default]
    Contains,
    Equals,
    StartsWith,
    EndsWith,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub field: Field,
    pub comparison: Comparison,
    pub negated: bool,
    pub value: String,
}

impl Condition {
    pub fn new(field: Field, comparison: Comparison, value: impl Into<String>) -> Self {
        Self {
            field,
            comparison,
            value: value.into(),
            negated: false,
        }
    }

    pub(super) fn check(&self) -> Result<()> {
        if self.value.trim().is_empty() {
            return Err(MailError::Invalid(
                "Enter text for each filing condition.".into(),
            ));
        }
        Ok(())
    }

    fn evaluate(&self, mail: &Summary, body: Option<&str>) -> Option<bool> {
        let term = self.value.trim().to_lowercase();
        let compare = |text: &str| {
            let text = text.to_lowercase();
            match self.comparison {
                Comparison::Contains => text.contains(&term),
                Comparison::Equals => text == term,
                Comparison::StartsWith => text.starts_with(&term),
                Comparison::EndsWith => text.ends_with(&term),
            }
        };
        let found = match self.field {
            Field::Subject => compare(&mail.subject),
            Field::Body => compare(body?),
            Field::Sender | Field::SenderDomain | Field::Recipient => {
                let header = if self.field == Field::Recipient {
                    &mail.to
                } else {
                    &mail.from
                };
                header
                    .parse::<Mailboxes>()
                    .ok()
                    .into_iter()
                    .flatten()
                    .any(|m| {
                        if self.field == Field::SenderDomain {
                            compare(m.email.domain())
                        } else {
                            compare(m.email.as_ref())
                        }
                    })
            }
        };
        Some(found != self.negated)
    }
}

/// Unknown means a body is required. A failed AND term or a successful OR group
/// settles the result even if another term refers to an unavailable body.
pub(super) fn evaluate(
    groups: &[Vec<Condition>],
    mail: &Summary,
    body: Option<&str>,
) -> Option<bool> {
    let mut unknown = false;
    for group in groups.iter().filter(|group| !group.is_empty()) {
        let mut matched = Some(true);
        for term in group {
            match term.evaluate(mail, body) {
                Some(false) => {
                    matched = Some(false);
                    break;
                }
                None => matched = None,
                Some(true) => {}
            }
        }
        match matched {
            Some(true) => return Some(true),
            None => unknown = true,
            Some(false) => {}
        }
    }
    if unknown { None } else { Some(false) }
}
