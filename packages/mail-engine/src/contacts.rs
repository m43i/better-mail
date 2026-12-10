//! Device-local contacts and correspondents discovered in indexed mail.
use crate::Engine;
use lettre::message::{Mailbox, Mailboxes};
use mail_core::{MailError, Result, Uuid, service};
use rusqlite::{ErrorCode, params};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    /// Saved contacts have a stable ID. A suggested address can be saved through `save_contact`.
    pub id: Option<Uuid>,
    pub name: String,
    pub email: String,
    /// Accounts which have received mail from this address.
    pub accounts: Vec<Uuid>,
}

impl Contact {
    pub fn from_sender(account: Uuid, from: &str) -> Option<Self> {
        let mailboxes = from.parse::<Mailboxes>().ok()?;
        let person = mailboxes.iter().next()?;
        Some(Self {
            id: None,
            name: person.name.clone().unwrap_or_default(),
            email: person.email.to_string(),
            accounts: vec![account],
        })
    }

    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            &self.email
        } else {
            &self.name
        }
    }

    pub fn participates_in(&self, mail: &mail_core::Summary) -> bool {
        [&mail.from, &mail.to]
            .into_iter()
            .any(|header| contains_address(header, &self.email))
    }

    pub fn recipient(&self) -> String {
        match self.email.parse() {
            Ok(email) => {
                Mailbox::new((!self.name.is_empty()).then(|| self.name.clone()), email).to_string()
            }
            Err(_) => self.email.clone(),
        }
    }

    pub fn matches(&self, query: &str) -> bool {
        let name = self.name.to_lowercase();
        let email = self.email.to_lowercase();
        query.split_whitespace().all(|word| {
            let word = word.to_lowercase();
            name.contains(&word) || email.contains(&word)
        })
    }
}

pub(crate) fn contains_address(header: &str, address: &str) -> bool {
    header.parse::<Mailboxes>().is_ok_and(|mailboxes| {
        mailboxes
            .iter()
            .any(|m| AsRef::<str>::as_ref(&m.email).eq_ignore_ascii_case(address))
    })
}

impl Engine {
    pub fn contacts(&self) -> Result<Vec<Contact>> {
        let mut contacts = BTreeMap::new();
        let mut saved = self
            .db
            .prepare("SELECT id,name,email FROM contacts")
            .map_err(service("Contacts"))?;
        let mut rows = saved.query([]).map_err(service("Contacts"))?;
        while let Some(row) = rows.next().map_err(service("Contacts"))? {
            let id: String = row.get(0).map_err(service("Contacts"))?;
            let email: String = row.get(2).map_err(service("Contacts"))?;
            contacts.insert(
                email.to_ascii_lowercase(),
                Contact {
                    id: Some(Uuid::parse_str(&id).map_err(service("Contact ID"))?),
                    name: row.get(1).map_err(service("Contacts"))?,
                    email,
                    accounts: vec![],
                },
            );
        }
        let mut ignored = self
            .db
            .prepare("SELECT email FROM accounts UNION SELECT email FROM hidden_correspondents")
            .map_err(service("Contacts"))?;
        let ignored: HashSet<_> = ignored
            .query_map([], |r| {
                r.get::<_, String>(0).map(|v| v.to_ascii_lowercase())
            })
            .map_err(service("Contacts"))?
            .collect::<rusqlite::Result<_>>()
            .map_err(service("Contacts"))?;

        let mut indexed = self.db.prepare(
            "SELECT DISTINCT m.account, json_extract(CAST(m.data AS TEXT),'$.from') AS sender, a.email,
                 CASE WHEN instr(lower(json_extract(CAST(m.data AS TEXT),'$.from')),lower(a.email))>0
                    THEN json_extract(CAST(m.data AS TEXT),'$.to') END AS recipients
             FROM thread_messages m JOIN accounts a ON m.account=a.id
             WHERE sender IS NOT NULL AND sender != '' ORDER BY m.account,sender,recipients"
        ).map_err(service("Mail correspondents"))?;
        let mut rows = indexed.query([]).map_err(service("Mail correspondents"))?;
        while let Some(row) = rows.next().map_err(service("Mail correspondents"))? {
            let id: String = row.get(0).map_err(service("Mail correspondents"))?;
            let account = Uuid::parse_str(&id).map_err(service("Account ID"))?;
            let from: String = row.get(1).map_err(service("Mail correspondents"))?;
            let Ok(senders) = from.parse::<Mailboxes>() else {
                continue;
            };
            let own: String = row.get(2).map_err(service("Mail correspondents"))?;
            let recipients: Option<String> = row.get(3).map_err(service("Mail correspondents"))?;
            let outgoing = senders
                .iter()
                .any(|m| m.email.to_string().eq_ignore_ascii_case(&own));
            let others = outgoing
                .then(|| recipients?.parse::<Mailboxes>().ok())
                .flatten();
            for mailbox in senders.iter().chain(others.iter().flat_map(|m| m.iter())) {
                let email = mailbox.email.to_string();
                let normalized = email.to_ascii_lowercase();
                if ignored.contains(&normalized) {
                    continue;
                }
                let person = contacts.entry(normalized).or_insert_with(|| Contact {
                    id: None,
                    name: String::new(),
                    email,
                    accounts: vec![],
                });
                if person.id.is_none()
                    && person.name.is_empty()
                    && let Some(name) = &mailbox.name
                {
                    person.name.clone_from(name);
                }
                if !person.accounts.contains(&account) {
                    person.accounts.push(account);
                }
            }
        }
        let mut result: Vec<_> = contacts.into_values().collect();
        result.sort_by_cached_key(|c| {
            (
                c.id.is_none(),
                c.display_name().to_lowercase(),
                c.email.to_ascii_lowercase(),
            )
        });
        Ok(result)
    }

    pub fn save_contact(&mut self, id: Option<Uuid>, name: &str, email: &str) -> Result<Uuid> {
        let email: lettre::Address = email.trim().parse().map_err(service("Email address"))?;
        let name = name.trim();
        if name.chars().any(char::is_control) {
            return Err(MailError::Invalid("Enter a single-line name.".into()));
        }
        let email = email.to_string();
        let tx = self.db.transaction().map_err(service("Save contact"))?;
        let contact_id = id.unwrap_or_else(Uuid::new_v4);
        let changes = match id {
            Some(_) => tx.execute(
                "UPDATE contacts SET name=?,email=? WHERE id=?",
                params![name, email, contact_id.to_string()],
            ),
            None => tx.execute(
                "INSERT INTO contacts(id,name,email) VALUES(?,?,?)",
                params![contact_id.to_string(), name, email],
            ),
        }
        .map_err(|e| {
            if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) {
                MailError::Invalid("A contact already has this email address.".into())
            } else {
                service("Save contact")(e)
            }
        })?;
        if changes == 0 {
            return Err(MailError::Invalid("This contact has been removed.".into()));
        }
        tx.execute("DELETE FROM hidden_correspondents WHERE email=?", [&email])
            .map_err(service("Save contact"))?;
        tx.commit().map_err(service("Save contact"))?;
        Ok(contact_id)
    }

    pub fn remove_contact(&mut self, id: Uuid) -> Result<()> {
        let tx = self.db.transaction().map_err(service("Delete contact"))?;
        let key = id.to_string();
        tx.execute("INSERT OR IGNORE INTO hidden_correspondents(email) SELECT email FROM contacts WHERE id=?", [&key]).map_err(service("Delete contact"))?;
        tx.execute("DELETE FROM contacts WHERE id=?", [key])
            .map_err(service("Delete contact"))?;
        tx.commit().map_err(service("Delete contact"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::{Account, Provider, Summary};

    fn account(engine: &Engine, address: &str) -> Account {
        let account = Account::new(address, Provider::Gmail).unwrap();
        engine
            .db
            .execute(
                "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
                params![
                    account.id.to_string(),
                    address,
                    serde_json::to_string(&account).unwrap()
                ],
            )
            .unwrap();
        account
    }

    #[test]
    fn address_book_persists_edits_validates_addresses_and_hides_removed_correspondents() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let a = account(&engine, "first@example.org");
        let b = account(&engine, "second@example.org");
        let received = Summary {
            id: "1".into(),
            from: "Avery <avery@example.org>".into(),
            ..Default::default()
        };
        let sent = Summary {
            id: "2".into(),
            from: a.email.clone(),
            to: "Editor <editor@example.org>".into(),
            ..Default::default()
        };
        engine
            .index_messages(a.id, "INBOX", std::slice::from_ref(&received), false)
            .unwrap();
        engine
            .index_messages(b.id, "INBOX", &[received], false)
            .unwrap();
        engine.index_messages(a.id, "Sent", &[sent], false).unwrap();
        let directory_entries = engine.contacts().unwrap();
        assert_eq!(directory_entries.len(), 2);
        let suggestion = directory_entries
            .iter()
            .find(|c| c.name == "Avery")
            .unwrap();
        assert_eq!(suggestion.accounts.len(), 2);
        assert!(suggestion.id.is_none());
        assert_eq!(
            directory_entries
                .iter()
                .find(|c| c.name == "Editor")
                .unwrap()
                .accounts,
            [a.id]
        );
        assert!(
            engine
                .save_contact(None, "Invalid", "this is not an address")
                .is_err()
        );
        let id = engine
            .save_contact(None, "Chen, Avery", "Avery@example.org")
            .unwrap();
        assert!(
            engine
                .save_contact(None, "Duplicate", "avery@example.org")
                .is_err()
        );
        let entries = engine.contacts().unwrap();
        let saved = entries.iter().find(|c| c.id == Some(id)).unwrap();
        assert_eq!(saved.name, "Chen, Avery");
        assert!(!saved.matches("cher"));
        assert!(saved.matches("AVERY Chen"));
        assert_eq!(
            saved
                .recipient()
                .parse::<Mailboxes>()
                .unwrap()
                .iter()
                .next()
                .unwrap()
                .name
                .as_deref(),
            Some("Chen, Avery")
        );
        engine
            .save_contact(Some(id), "Avery Chen", "avery@example.org")
            .unwrap();
        drop(engine);
        let mut engine = Engine::open_at(directory.path()).unwrap();
        assert_eq!(engine.contacts().unwrap()[0].name, "Avery Chen");
        engine.remove_contact(id).unwrap();
        assert!(
            engine
                .contacts()
                .unwrap()
                .iter()
                .all(|c| c.email != "avery@example.org")
        );
        assert!(
            engine
                .save_contact(Some(id), "Stale", "avery@example.org")
                .is_err()
        );
        engine
            .save_contact(None, "Avery", "avery@example.org")
            .unwrap();
        assert_eq!(engine.contacts().unwrap()[0].accounts.len(), 2);
    }
}
