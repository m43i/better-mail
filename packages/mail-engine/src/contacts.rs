//! Address-book contacts and recipient suggestions.
use crate::Engine;
use lettre::message::{Mailbox, Mailboxes};
use mail_core::{MailError, Result, Uuid, service};
use rusqlite::{ErrorCode, params};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contact {
    /// ID of a contact saved on this device.
    pub id: Option<Uuid>,
    pub name: String,
    pub email: String,
    /// Accounts with correspondence or a synced address-book entry for this address.
    pub accounts: Vec<Uuid>,
    pub address_books: Vec<Uuid>,
    pub phones: Vec<String>,
    /// Stable row key for synced contacts that have no email address.
    pub provider_key: Option<String>,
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
            ..Default::default()
        })
    }

    pub fn is_saved(&self) -> bool {
        self.id.is_some() || !self.address_books.is_empty()
    }

    pub fn key(&self) -> &str {
        self.provider_key.as_deref().unwrap_or(&self.email)
    }

    pub fn display_name(&self) -> &str {
        if self.name.is_empty() {
            if self.email.is_empty() {
                self.phones.first().map_or("", String::as_str)
            } else {
                &self.email
            }
        } else {
            &self.name
        }
    }

    pub fn participates_in(&self, mail: &mail_core::Summary) -> bool {
        !self.email.is_empty()
            && [&mail.from, &mail.to]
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
            name.contains(&word)
                || email.contains(&word)
                || self.phones.iter().any(|phone| phone.contains(&word))
        })
    }
}

pub fn addresses(header: &str) -> Vec<String> {
    header
        .parse::<Mailboxes>()
        .map(|v| {
            v.iter()
                .map(|m| m.email.to_string().to_ascii_lowercase())
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn contains_address(header: &str, address: &str) -> bool {
    header.parse::<Mailboxes>().is_ok_and(|mailboxes| {
        mailboxes
            .iter()
            .any(|m| AsRef::<str>::as_ref(&m.email).eq_ignore_ascii_case(address))
    })
}

pub(crate) mod address_book;
pub use address_book::has_address_book;
pub(crate) mod recipients;
pub use recipients::ContactDirectory;

impl Engine {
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
    fn synced_address_books_should_replace_saved_entries_and_preserve_local_contacts() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let apple = account(&engine, "apple@example.org");
        let work = account(&engine, "work@example.org");
        let local = engine
            .save_contact(None, "Local Name", "alex@example.org")
            .unwrap();
        engine
            .store_address_book(
                apple.id,
                &[
                    mail_core::AddressBookContact {
                        id: "alex".into(),
                        name: "Apple Name".into(),
                        emails: vec!["Alex@example.org".into()],
                        ..Default::default()
                    },
                    mail_core::AddressBookContact {
                        id: "studio".into(),
                        name: "Studio".into(),
                        phones: vec!["+49 555 123".into()],
                        ..Default::default()
                    },
                ],
            )
            .unwrap();
        engine
            .store_address_book(
                work.id,
                &[mail_core::AddressBookContact {
                    id: "alex".into(),
                    name: "Work Name".into(),
                    emails: vec!["alex@example.org".into()],
                    ..Default::default()
                }],
            )
            .unwrap();
        drop(engine);

        let engine = Engine::open_at(directory.path()).unwrap();
        let contacts = engine.contact_directory().unwrap();
        let alex = contacts.iter().find(|c| c.id == Some(local)).unwrap();
        assert_eq!(alex.name, "Local Name");
        assert_eq!(alex.address_books.len(), 2);
        let studio = contacts.iter().find(|c| c.name == "Studio").unwrap();
        assert!(studio.is_saved() && studio.email.is_empty());
        assert!(
            contacts
                .suggest("Studio", None, &HashSet::new(), 0)
                .is_empty()
        );

        engine.store_address_book(apple.id, &[]).unwrap();
        let contacts = engine.contacts().unwrap();
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].address_books, [work.id]);
        assert_eq!(contacts[0].id, Some(local));
    }

    #[test]
    fn a_store_from_before_address_books_should_gain_them_on_open() {
        let directory = tempfile::tempdir().unwrap();
        let engine = Engine::open_at(directory.path()).unwrap();
        let apple = account(&engine, "apple@example.org");
        engine
            .db
            .execute_batch("DROP TABLE address_books; PRAGMA user_version=4;")
            .unwrap();
        drop(engine);

        let engine = Engine::open_at(directory.path()).unwrap();
        engine
            .store_address_book(
                apple.id,
                &[mail_core::AddressBookContact {
                    id: "studio".into(),
                    name: "Studio".into(),
                    ..Default::default()
                }],
            )
            .unwrap();
        assert!(
            engine
                .contacts()
                .unwrap()
                .iter()
                .any(|c| c.name == "Studio")
        );
    }

    #[test]
    fn completion_uses_saved_contacts_frequency_recency_and_the_sending_account() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(dir.path()).unwrap();
        let home = account(&engine, "me@home.test");
        let work = account(&engine, "me@work.test");
        let junk = mail_core::Folder {
            id: "opaque-id".into(),
            name: "Junk Email".into(),
            role: mail_core::FolderRole::Spam,
            inbox: false,
        };
        engine
            .db
            .execute(
                "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'folders','','',?)",
                params![home.id.to_string(), serde_json::to_vec(&[junk]).unwrap()],
            )
            .unwrap();
        engine
            .index_messages(
                home.id,
                "opaque-id",
                &[Summary {
                    id: "1".into(),
                    from: "Unknown <unsolicited@example.org>".into(),
                    ..Default::default()
                }],
                false,
            )
            .unwrap();
        let now = chrono::Utc::now().timestamp_millis();
        engine
            .save_contact(None, "Alex Friend", "friend@example.org")
            .unwrap();
        for (acct, email, count, when) in [
            (&home, "recent", 1, now),
            (&home, "old", 1, now - 90 * 86_400_000),
            (&work, "client", 9, now),
            (&home, "partner", 7, now),
        ] {
            for id in 0..count {
                let sent = Summary {
                    id: format!("{email}-{id}"),
                    internet_id: Some(format!("<{email}-{id}@example.org>")),
                    from: acct.email.clone(),
                    to: format!("Alex {email} <{email}@example.org>"),
                    received_at_ms: Some(when),
                    ..Default::default()
                };
                engine
                    .index_messages(acct.id, "Sent", std::slice::from_ref(&sent), false)
                    .unwrap();
                engine
                    .index_messages(acct.id, "Copies", &[sent], false)
                    .unwrap();
            }
        }
        let count: i64 = engine
            .db
            .query_row(
                "SELECT sent FROM recipient_activity WHERE email='partner@example.org'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 7);
        let draft = mail_core::Draft {
            cc: "Alex CC <cc@example.org>".into(),
            bcc: "Alex BCC <bcc@example.org>".into(),
            ..Default::default()
        };
        recipients::submitted(&engine.db, home.id, &draft).unwrap();
        drop(engine);
        let engine = Engine::open_at(dir.path()).unwrap();
        let directory = engine.contact_directory().unwrap();
        assert!(
            directory
                .suggest("unsolicited", Some(home.id), &HashSet::new(), now)
                .is_empty()
        );
        let matches = |account, excluded: &HashSet<String>| {
            directory
                .suggest("alex", Some(account), excluded, now)
                .into_iter()
                .map(|c| c.email.as_str())
                .collect::<Vec<_>>()
        };
        let home_list = matches(home.id, &HashSet::new());
        assert_eq!(home_list[0], "partner@example.org");
        assert!(
            home_list.contains(&"recent@example.org") && !home_list.contains(&"old@example.org")
        );
        assert_eq!(matches(work.id, &HashSet::new())[0], "client@example.org");
        assert!(
            !matches(home.id, &HashSet::from(["partner@example.org".into()]))
                .contains(&"partner@example.org")
        );
        assert_eq!(
            directory.suggest("alex friend", None, &Default::default(), now)[0].email,
            "friend@example.org"
        );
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
