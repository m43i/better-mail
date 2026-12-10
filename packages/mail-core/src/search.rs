//! Portable mail search. Dates use the reader's local calendar, with an exclusive upper bound.
use crate::{MailError, Result, Summary};
use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailSearch {
    pub text: String,
    pub from: String,
    pub to: String,
    pub subject: String,
    pub account: String,
    pub after: Option<NaiveDate>,
    pub before: Option<NaiveDate>,
    pub unread: bool,
    pub starred: bool,
    pub attachments: bool,
}

impl MailSearch {
    pub fn parse(input: &str) -> Result<Self> {
        let mut search = Self::default();
        for word in tokens(input)? {
            let (field, value) = word.split_once(':').unwrap_or(("", word.as_str()));
            let field = field.to_ascii_lowercase();
            match field.as_str() {
                "from" | "to" | "subject" | "account" | "after" | "before" | "is" | "has"
                    if value.is_empty() =>
                {
                    return Err(MailError::Invalid(format!("Enter a value for {field}.")));
                }
                "from" => set_once(&mut search.from, value, &field)?,
                "to" => set_once(&mut search.to, value, &field)?,
                "subject" => set_once(&mut search.subject, value, &field)?,
                "account" => set_once(&mut search.account, value, &field)?,
                "after" | "before" => {
                    let date = value
                        .parse::<NaiveDate>()
                        .map_err(|_| MailError::Invalid(format!("Use YYYY-MM-DD for {field}.")))?;
                    let target = if field == "after" {
                        &mut search.after
                    } else {
                        &mut search.before
                    };
                    if target.replace(date).is_some() {
                        return Err(MailError::Invalid(format!("Use {field} once.")));
                    }
                }
                "is" if value.eq_ignore_ascii_case("unread") => search.unread = true,
                "is" if value.eq_ignore_ascii_case("starred") => search.starred = true,
                "has" if value.eq_ignore_ascii_case("attachment") => search.attachments = true,
                "is" | "has" => {
                    return Err(MailError::Invalid(format!("Unknown mail filter {word}.")));
                }
                _ => {
                    if !search.text.is_empty() {
                        search.text.push(' ');
                    }
                    search.text.push_str(&word);
                }
            }
        }
        search.validate()?;
        Ok(search)
    }
    pub fn validate(&self) -> Result<()> {
        if self.after.zip(self.before).is_some_and(|(a, b)| a >= b) {
            return Err(MailError::Invalid(
                "The end date must be later than the start date.".into(),
            ));
        }
        Ok(())
    }
    pub fn accepts_account(&self, email: &str) -> bool {
        self.account.is_empty() || self.account.eq_ignore_ascii_case(email)
    }
    pub fn matches_headers(&self, m: &Summary, private_title: &str) -> bool {
        let contains =
            |s: &str, q: &str| q.is_empty() || s.to_lowercase().contains(&q.to_lowercase());
        if self.unread && m.read
            || self.starred && !m.starred
            || self.attachments && m.has_attachments != Some(true)
            || !contains(&m.from, &self.from)
            || !contains(&m.to, &self.to)
            || !(contains(&m.subject, &self.subject) || contains(private_title, &self.subject))
        {
            return false;
        }
        if self.after.is_some() || self.before.is_some() {
            let Some(day) = m
                .timestamp_ms()
                .and_then(DateTime::from_timestamp_millis)
                .map(|d| d.with_timezone(&Local).date_naive())
            else {
                return false;
            };
            if self.after.is_some_and(|d| day < d) || self.before.is_some_and(|d| day >= d) {
                return false;
            }
        }
        true
    }
    pub fn matches_saved(&self, m: &Summary, private_title: &str, body: &str) -> bool {
        self.matches_headers(m, private_title)
            && (self.text.is_empty()
                || [&m.from, &m.to, &m.subject, &m.snippet, private_title, body]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&self.text.to_lowercase())))
    }
    pub fn encode(&self) -> String {
        let mut words = Vec::new();
        if !self.text.is_empty() {
            words.push(quoted(&self.text));
        }
        for (k, v) in [
            ("from", &self.from),
            ("to", &self.to),
            ("subject", &self.subject),
            ("account", &self.account),
        ] {
            if !v.is_empty() {
                words.push(format!("{k}:{}", quoted(v)));
            }
        }
        if self.unread {
            words.push("is:unread".into());
        }
        if self.starred {
            words.push("is:starred".into());
        }
        if self.attachments {
            words.push("has:attachment".into());
        }
        if let Some(d) = self.after {
            words.push(format!("after:{d}"));
        }
        if let Some(d) = self.before {
            words.push(format!("before:{d}"));
        }
        words.join(" ")
    }
}
fn set_once(target: &mut String, value: &str, field: &str) -> Result<()> {
    if !target.is_empty() {
        return Err(MailError::Invalid(format!("Use {field} once.")));
    }
    value.clone_into(target);
    Ok(())
}
fn quoted(value: &str) -> String {
    if value.contains([' ', '"', '\\']) {
        format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        value.into()
    }
}
fn tokens(input: &str) -> Result<Vec<String>> {
    let mut result = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => quoted = !quoted,
            '\\' if matches!(chars.peek(), Some('"' | '\\')) => {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            }
            c if c.is_control() && !c.is_whitespace() => {
                return Err(MailError::Invalid("Invalid search text.".into()));
            }
            c if c.is_whitespace() && !quoted => {
                if !word.is_empty() {
                    result.push(std::mem::take(&mut word));
                }
            }
            c => word.push(c),
        }
    }
    if quoted {
        return Err(MailError::Invalid(
            "Close the quotation mark in your search.".into(),
        ));
    }
    if !word.is_empty() {
        result.push(word);
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn combined_filter_round_trips_and_requires_every_criterion() {
        let q=MailSearch::parse(r#"page proofs from:"Avery Chen" to:alex subject:"winter edition" is:unread is:starred has:attachment after:2026-03-01 before:2026-04-01 account:ALEX@example.org"#).unwrap();
        assert_eq!(MailSearch::parse(&q.encode()).unwrap(), q);
        assert!(q.accepts_account("alex@example.org"));
        let mut m = Summary {
            from: "AVERY CHEN".into(),
            to: "Alex".into(),
            date: "2026-03-15T12:00:00Z".into(),
            starred: true,
            has_attachments: Some(true),
            ..Default::default()
        };
        assert!(q.matches_saved(&m, "Winter Edition", "check the page proofs"));
        m.read = true;
        assert!(!q.matches_headers(&m, "Winter Edition"));
    }
    #[test]
    fn invalid_filters_do_not_become_a_broader_search() {
        for s in [
            "is:untagged",
            "from:",
            r#"from:"open"#,
            "after:today",
            "after:2026-02-02 before:2026-02-01",
            "to:b to:c",
        ] {
            assert!(MailSearch::parse(s).is_err(), "{s}");
        }
    }
}
