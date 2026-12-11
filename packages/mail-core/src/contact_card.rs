//! What an address book says about a person besides their name.
use serde::{Deserialize, Serialize};

/// One labelled value on a contact card, such as a work phone or a home address. The label is
/// one of [`CardField::LABELS`] or the provider's own word, and may be empty.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct CardField {
    pub label: String,
    pub value: String,
}

/// Address books saved before labels kept plain strings.
#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Plain(String),
    Labelled {
        #[serde(default)]
        label: String,
        value: String,
    },
}

impl From<Stored> for CardField {
    fn from(stored: Stored) -> Self {
        match stored {
            Stored::Plain(value) => Self::new("", value),
            Stored::Labelled { label, value } => Self { label, value },
        }
    }
}

impl CardField {
    /// The labels the app names in every language.
    pub const LABELS: [&str; 7] = [
        "home", "work", "mobile", "workFax", "homeFax", "fax", "other",
    ];

    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }

    /// A value labelled with a provider's type, such as a vCard `TYPE=CELL,VOICE`, Google's
    /// `mobile` or Exchange's `BusinessPhone`.
    pub fn typed(kind: &str, value: impl Into<String>) -> Self {
        // Types come as a list (`CELL,VOICE`); a custom label such as `Emergency line` is one
        // item.
        Self::new(label_of(kind.split([',', ';'])), value)
    }

    /// A value labelled with one provider word, such as Google's `mobile` or `workMobile`;
    /// any other word, such as a custom `After work` or `School, evenings`, stays as written.
    pub fn named(kind: &str, value: impl Into<String>) -> Self {
        let label = match kind.to_ascii_lowercase().as_str() {
            "workfax" | "faxwork" => "workFax",
            "homefax" | "faxhome" => "homeFax",
            "fax" | "otherfax" => "fax",
            "mobile" | "workmobile" => "mobile",
            "home" => "home",
            "work" => "work",
            "other" => "other",
            _ => kind.trim(),
        };
        Self::new(label, value)
    }
}

/// A list on a contact card: each entry is a labelled value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardList {
    Email,
    Phone,
    Address,
    Website,
}

impl CardList {
    pub const ALL: [Self; 4] = [Self::Email, Self::Phone, Self::Address, Self::Website];

    /// The labels offered for this list's entries.
    pub fn labels(self) -> &'static [&'static str] {
        match self {
            Self::Phone => &CardField::LABELS,
            _ => &["home", "work", "other"],
        }
    }
}

/// Normalize provider types, keeping the distinction between fax and voice lines.
fn label_of<'a>(types: impl IntoIterator<Item = &'a str>) -> String {
    let types: Vec<_> = types.into_iter().collect();
    let parts: Vec<_> = types.iter().flat_map(|t| words(t)).collect();
    if parts.iter().any(|w| w == "fax") {
        return if parts
            .iter()
            .any(|w| matches!(w.as_str(), "work" | "business" | "office" | "company"))
        {
            "workFax"
        } else if parts.iter().any(|w| w == "home") {
            "homeFax"
        } else {
            "fax"
        }
        .into();
    }
    let mut custom = None;
    for word in types.into_iter().map(str::trim) {
        let lower = word.to_ascii_lowercase();
        // Whole words only, so `workMobile` is mobile and `Network hotline` stays its own.
        let words = words(word);
        let has = |names: &[&str]| {
            names
                .iter()
                .any(|n| lower == *n || words.iter().any(|w| w == n))
        };
        let known = if has(&["mobile", "cell", "iphone"]) {
            "mobile"
        } else if has(&["home"]) {
            "home"
        } else if has(&["work", "business", "office", "company"]) {
            "work"
        } else if has(&["other"]) {
            "other"
        } else {
            if lower == "main" {
                custom.get_or_insert("main");
            } else if !["", "pref", "internet", "voice", "x400", "text"].contains(&lower.as_str()) {
                custom.get_or_insert(word);
            }
            continue;
        };
        return known.into();
    }
    custom.unwrap_or_default().into()
}

/// The lowercase words of a type: split at spaces and punctuation, and where camel case starts a
/// word (`BusinessPhone`).
fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = vec![];
    let mut last_lower = false;
    for c in text.chars() {
        if !c.is_alphanumeric() {
            last_lower = false;
            words.push(String::new());
            continue;
        }
        if c.is_uppercase() && last_lower || words.is_empty() {
            words.push(String::new());
        }
        last_lower = c.is_lowercase();
        if let Some(word) = words.last_mut() {
            word.extend(c.to_lowercase());
        }
    }
    words.retain(|w| !w.is_empty());
    words
}

/// A birthday as `YYYY-MM-DD`, or `--MM-DD` without a year, from a vCard or ISO date or
/// date-time; text in another form stays as it is.
pub fn birthday(text: &str) -> String {
    let text = text.trim();
    let date = text.split('T').next().unwrap_or_default();
    let digits =
        |part: &str, len: usize| part.len() == len && part.bytes().all(|b| b.is_ascii_digit());
    match date.split('-').collect::<Vec<_>>()[..] {
        [d] if digits(d, 8) => format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]),
        [y, m, d] if digits(y, 4) && digits(m, 2) && digits(d, 2) => date.to_owned(),
        ["", "", d] if digits(d, 4) => format!("--{}-{}", &d[..2], &d[2..]),
        ["", "", m, d] if digits(m, 2) && digits(d, 2) => date.to_owned(),
        _ => text.to_owned(),
    }
}

/// A contact's details besides their name. Every field is optional; lists keep the provider's
/// order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContactCard {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nickname: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub organization: String,
    /// Job title.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// As the address book gives it: `YYYY-MM-DD`, or `--MM-DD` without a year.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub birthday: String,
    pub emails: Vec<CardField>,
    pub phones: Vec<CardField>,
    /// Postal addresses, one line per line of the address.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<CardField>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub urls: Vec<CardField>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

impl ContactCard {
    /// A trimmed local card needs enough information to identify it in the directory.
    pub fn identifiable(&self, name: &str) -> bool {
        !name.trim().is_empty()
            || !self.organization.is_empty()
            || !self.nickname.is_empty()
            || !self.phones.is_empty()
            || !self.emails.is_empty()
    }

    pub fn list(&self, list: CardList) -> &Vec<CardField> {
        match list {
            CardList::Email => &self.emails,
            CardList::Phone => &self.phones,
            CardList::Address => &self.addresses,
            CardList::Website => &self.urls,
        }
    }

    pub fn list_mut(&mut self, list: CardList) -> &mut Vec<CardField> {
        match list {
            CardList::Email => &mut self.emails,
            CardList::Phone => &mut self.phones,
            CardList::Address => &mut self.addresses,
            CardList::Website => &mut self.urls,
        }
    }

    /// Adds what `other` knows and this card doesn't: its texts where this card has none, and
    /// list entries with a value this card lacks.
    pub fn merge(&mut self, other: &ContactCard) {
        for (mine, theirs) in [
            (&mut self.nickname, &other.nickname),
            (&mut self.organization, &other.organization),
            (&mut self.title, &other.title),
            (&mut self.birthday, &other.birthday),
            (&mut self.note, &other.note),
        ] {
            if mine.is_empty() {
                mine.clone_from(theirs);
            }
        }
        // An email address matches in any case; a website's path is case-sensitive.
        // A matching entry without a label takes the other card's.
        for field in &other.emails {
            match self
                .emails
                .iter_mut()
                .find(|f| f.value.eq_ignore_ascii_case(&field.value))
            {
                Some(mine) if mine.label.is_empty() => mine.label.clone_from(&field.label),
                Some(_) => {}
                None => self.emails.push(field.clone()),
            }
        }
        for (mine, theirs) in [
            (&mut self.phones, &other.phones),
            (&mut self.addresses, &other.addresses),
            (&mut self.urls, &other.urls),
        ] {
            for field in theirs {
                match mine.iter_mut().find(|f| f.value == field.value) {
                    Some(entry) if entry.label.is_empty() => entry.label.clone_from(&field.label),
                    Some(_) => {}
                    None => mine.push(field.clone()),
                }
            }
        }
    }

    /// The card with surrounding space trimmed and empty entries dropped.
    pub fn trimmed(mut self) -> Self {
        for text in [
            &mut self.nickname,
            &mut self.organization,
            &mut self.title,
            &mut self.birthday,
            &mut self.note,
        ] {
            *text = text.trim().to_owned();
        }
        for list in [
            &mut self.emails,
            &mut self.phones,
            &mut self.addresses,
            &mut self.urls,
        ] {
            list.retain_mut(|f| {
                f.label = f.label.trim().to_owned();
                f.value = f.value.trim().to_owned();
                !f.value.is_empty()
            });
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_faxes_should_have_a_distinct_label_across_address_books() {
        for kind in ["WORK,FAX", "FAX,WORK", "BusinessFax"] {
            assert_eq!(CardField::typed(kind, "1").label, "workFax");
        }
        assert_eq!(CardField::named("workFax", "1").label, "workFax");
        assert_eq!(CardField::typed("WORK,VOICE", "1").label, "work");
    }

    #[test]
    fn provider_types_should_read_as_the_apps_labels_or_their_own_words() {
        for (kind, label) in [
            ("CELL,VOICE", "mobile"),
            ("pref,HOME", "home"),
            ("BusinessPhone", "work"),
            ("otherAddress", "other"),
            ("INTERNET,pref", ""),
            ("MAIN,VOICE", "main"),
            ("Studio", "Studio"),
            ("Emergency line", "Emergency line"),
            ("Network hotline", "Network hotline"),
            ("workMobile", "mobile"),
            ("iPhone", "mobile"),
        ] {
            assert_eq!(CardField::typed(kind, "x").label, label, "{kind}");
        }
    }

    #[test]
    fn a_custom_label_with_a_comma_should_stay_whole() {
        assert_eq!(
            CardField::named("School, evenings", "x").label,
            "School, evenings"
        );
        assert_eq!(CardField::named("After work", "x").label, "After work");
        assert_eq!(CardField::named("main", "x").label, "main");
        assert_eq!(CardField::named("workMobile", "x").label, "mobile");
    }

    #[test]
    fn birthdays_should_read_as_dates_with_or_without_a_year() {
        for (text, date) in [
            ("19900412", "1990-04-12"),
            ("1990-04-12T00:00:00Z", "1990-04-12"),
            ("--0412", "--04-12"),
            ("--04-12", "--04-12"),
            ("April", "April"),
            ("04-12-1990", "04-12-1990"),
            ("1980-04", "1980-04"),
        ] {
            assert_eq!(birthday(text), date, "{text}");
        }
    }

    #[test]
    fn cards_saved_with_plain_values_should_read_as_unlabelled_fields() {
        let card: ContactCard =
            serde_json::from_str(r#"{"phones":["+49 555 123",{"label":"work","value":"1"}]}"#)
                .unwrap();
        assert_eq!(
            card.phones,
            [
                CardField::new("", "+49 555 123"),
                CardField::new("work", "1")
            ]
        );
    }

    #[test]
    fn merging_should_fill_gaps_and_add_only_new_values() {
        let mut card = ContactCard {
            title: "Editor".into(),
            phones: vec![CardField::new("work", "1")],
            emails: vec![CardField::new("", "Alex@example.org")],
            ..Default::default()
        };
        card.merge(&ContactCard {
            title: "Writer".into(),
            organization: "Studio".into(),
            phones: vec![CardField::new("", "1"), CardField::new("home", "2")],
            emails: vec![CardField::new("work", "alex@example.org")],
            ..Default::default()
        });
        assert_eq!(card.emails, [CardField::new("work", "Alex@example.org")]);
        assert_eq!(
            (card.title.as_str(), card.organization.as_str()),
            ("Editor", "Studio")
        );
        assert_eq!(
            card.phones,
            [CardField::new("work", "1"), CardField::new("home", "2")]
        );
    }

    #[test]
    fn merging_should_keep_websites_that_differ_only_in_case() {
        let mut card = ContactCard {
            emails: vec![CardField::new("", "Alex@Example.org")],
            urls: vec![CardField::new("", "https://example.org/A")],
            ..Default::default()
        };
        card.merge(&ContactCard {
            emails: vec![CardField::new("", "alex@example.org")],
            urls: vec![CardField::new("", "https://example.org/a")],
            ..Default::default()
        });
        assert_eq!((card.emails.len(), card.urls.len()), (1, 2));
    }
}
