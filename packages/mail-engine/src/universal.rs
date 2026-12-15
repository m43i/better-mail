//! Local search shared by the workspace and the saved mail and calendar indexes.
use crate::{
    Engine, LocalAppointment,
    threads::{Member, MessageKey},
};
use mail_core::{Result, Summary, Uuid, calendar::Appointment, service};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Match {
    Exact,
    Detail,
    Words,
    Fuzzy,
}

pub struct Query {
    text: String,
    words: Vec<String>,
}

impl Query {
    pub fn new(input: &str) -> Self {
        let text = input.trim().to_lowercase();
        let words = text.split_whitespace().map(str::to_owned).collect();
        Self { text, words }
    }

    /// Literal text first, then all words in any order, then one typo per longer word.
    /// Short fragments and punctuation (especially email addresses) stay literal.
    pub fn rank(&self, text: &str) -> Option<Match> {
        if self.text.is_empty() {
            return None;
        }
        let text = text.to_lowercase();
        if text.contains(&self.text) {
            return Some(Match::Exact);
        }
        let mut rank = Match::Words;
        for word in &self.words {
            if text.contains(word) {
                continue;
            }
            if word.chars().take(4).count() < 4
                || !word.chars().all(char::is_alphanumeric)
                || !text
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|candidate| near(word, candidate))
            {
                return None;
            }
            rank = Match::Fuzzy;
        }
        Some(rank)
    }
}

/// One insertion, deletion, substitution or adjacent transposition, on Unicode scalars.
fn near(a: &str, b: &str) -> bool {
    let (mut a, mut b) = (a.chars(), b.chars());
    loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => continue,
            (Some(x), Some(y)) => {
                let (left, right) = (a.as_str(), b.as_str());
                return left == right
                    || left.strip_prefix(y) == Some(right)
                    || right.strip_prefix(x) == Some(left)
                    || (a.next() == Some(y) && b.next() == Some(x) && a.as_str() == b.as_str());
            }
            _ => return a.next().is_none() && b.next().is_none(),
        }
    }
}

impl Engine {
    /// Stream matches without retaining every message or decoding attachments. The
    /// caller keeps the best rows and cancels the scan as soon as the query changes.
    pub fn search_saved_mail(
        &self,
        query: &Query,
        cancelled: impl Fn() -> bool,
        mut found: impl FnMut(Match, Member, String, String),
    ) -> Result<()> {
        let db = |e| service("Search index")(e);
        let mut stmt = self
            .db
            .prepare(
                "SELECT m.account,m.folder,m.data,t.title,json_extract(c.data,'$.body'),json_extract(c.data,'$.to')
             FROM thread_messages m JOIN threads t ON t.id=m.thread
             LEFT JOIN cache c ON c.account=m.account AND c.kind='letter'
                 AND c.folder=m.folder AND c.resource=m.remote ORDER BY m.rowid DESC",
            )
            .map_err(db)?;
        let mut rows = stmt.query([]).map_err(db)?;
        while !cancelled()
            && let Some(row) = rows.next().map_err(db)?
        {
            let data = row
                .get_ref(2)
                .map_err(db)?
                .as_bytes()
                .map_err(service("Saved message"))?;
            let mut mail: Summary =
                serde_json::from_slice(data).map_err(service("Saved message"))?;
            if mail.to.is_empty() {
                mail.to = row
                    .get::<_, Option<String>>(5)
                    .map_err(db)?
                    .unwrap_or_default();
            }
            let title: String = row.get(3).map_err(db)?;
            let body = row
                .get_ref(4)
                .map_err(db)?
                .as_str_or_null()
                .map_err(service("Saved message"))?
                .unwrap_or_default();
            if let Some((rank, detail)) = query.message(&mail, &title, body) {
                let key = MessageKey {
                    account: Uuid::parse_str(&row.get::<_, String>(0).map_err(db)?)
                        .map_err(service("Account"))?,
                    folder: row.get(1).map_err(db)?,
                    id: mail.id.clone(),
                };
                found(rank, Member::new(key, mail), title, detail);
            }
        }
        Ok(())
    }

    /// Search each local series once and use the latest saved range for each cloud event.
    pub fn search_saved_calendar(
        &self,
        query: &Query,
        mut found: impl FnMut(Match, Option<Uuid>, Appointment),
    ) -> Result<()> {
        let db = |e| service("Calendar")(e);
        let mut stmt = self
            .db
            .prepare("SELECT data FROM appointments")
            .map_err(db)?;
        let mut rows = stmt.query([]).map_err(db)?;
        while let Some(row) = rows.next().map_err(db)? {
            let record: LocalAppointment =
                serde_json::from_slice(&row.get::<_, Vec<u8>>(0).map_err(db)?)
                    .map_err(service("Calendar event"))?;
            if let Some(rank) = query.appointment(&record.event, &record.notes) {
                found(rank, None, record.event);
            }
        }
        for account in self.accounts()? {
            for event in self.saved_appointments(&account)? {
                if let Some(rank) = query.appointment(&event, "") {
                    found(rank, Some(account.id), event);
                }
            }
        }
        Ok(())
    }
}

impl Query {
    pub fn message(&self, mail: &Summary, title: &str, body: &str) -> Option<(Match, String)> {
        let header = [mail.subject.as_str(), &mail.from, title].join("\n");
        let primary = self.text.is_empty() || header.to_lowercase().contains(&self.text);
        let rank = if primary {
            Match::Exact
        } else {
            match self.rank(&[&header, mail.to.as_str(), &mail.snippet, body].join("\n"))? {
                Match::Exact => Match::Detail,
                other => other,
            }
        };
        let preview = if !primary && self.rank(&mail.to).is_some() {
            format!("{} → {}", mail.from, self.excerpt(&mail.to))
        } else if !primary && !body.is_empty() && self.rank(&mail.snippet).is_none() {
            format!("{} · {}", mail.from, self.excerpt(body))
        } else if mail.snippet.is_empty() {
            mail.from.clone()
        } else {
            format!("{} · {}", mail.from, self.excerpt(&mail.snippet))
        };
        Some((rank, preview))
    }

    fn excerpt(&self, value: &str) -> String {
        let lower = value.to_lowercase();
        let start = lower
            .find(&self.text)
            .or_else(|| self.words.iter().find_map(|word| lower.find(word)))
            .unwrap_or_default();
        let offset = value.floor_char_boundary(start.saturating_sub(24));
        let text = mail_core::message_snippet(&value[offset..]);
        if offset == 0 {
            text
        } else {
            format!("…{text}")
        }
    }

    pub fn appointment(&self, event: &Appointment, notes: &str) -> Option<Match> {
        let mut fields = vec![event.title.as_str(), &event.location, notes];
        fields.extend(event.scheduling.organizer.as_deref());
        for guest in &event.scheduling.guests {
            fields.extend([guest.name.as_str(), guest.email.as_str()]);
        }
        self.rank(&fields.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_should_show_the_matching_part_of_a_cached_letter_and_open_its_folder_copy() {
        use mail_core::{Account, Letter, Provider};
        use rusqlite::params;
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(dir.path()).unwrap();
        let account = Account::new("one@example.org", Provider::Gmail).unwrap();
        engine
            .db
            .execute(
                "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
                params![
                    account.id.to_string(),
                    account.email,
                    serde_json::to_string(&account).unwrap()
                ],
            )
            .unwrap();
        engine
            .index_messages(
                account.id,
                "Receipts",
                &[Summary {
                    id: "42".into(),
                    from: "Editor".into(),
                    subject: "Agenda".into(),
                    ..Default::default()
                }],
                false,
            )
            .unwrap();
        let letter = Letter {
            to: "north@example.org".into(),
            body: format!("{} Winter forecast", "Été ".repeat(200)),
            ..Default::default()
        };
        engine.db.execute("INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'letter','Receipts','42',?)",
            params![account.id.to_string(),serde_json::to_vec(&letter).unwrap()]).unwrap();
        for term in ["Winter forecast", "north@example.org"] {
            let mut rows = vec![];
            engine
                .search_saved_mail(
                    &Query::new(term),
                    || false,
                    |rank, m, _, detail| {
                        assert_eq!(rank, Match::Detail);
                        assert!(detail.contains(term));
                        rows.push(m.key);
                    },
                )
                .unwrap();
            assert_eq!(
                rows,
                [MessageKey {
                    account: account.id,
                    folder: "Receipts".into(),
                    id: "42".into()
                }]
            );
        }
    }

    #[test]
    fn literal_phrases_should_outrank_separate_words_and_typos() {
        let q = Query::new("Café winter");
        assert_eq!(q.rank("CAFÉ Winter notes"), Some(Match::Exact));
        assert_eq!(q.rank("Winter at the café"), Some(Match::Words));
        for typo in ["wniter", "witer", "winnter", "wintér"] {
            assert_eq!(q.rank(&format!("Café {typo}")), Some(Match::Fuzzy));
        }
        assert_eq!(q.rank("Cafe"), None);
        assert_eq!(Query::new("art").rank("arm"), None);
        assert_eq!(Query::new("lee@work.test").rank("lee@wrok.test"), None);
    }
}
