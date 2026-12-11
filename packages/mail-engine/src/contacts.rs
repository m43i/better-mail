//! Address-book contacts and recipient suggestions.
use crate::Engine;
use lettre::message::{Mailbox, Mailboxes};
use mail_core::{ContactCard, MailError, Result, Uuid, service};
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
    /// Stable row key for synced contacts that have no email address.
    pub provider_key: Option<String>,
    /// Everything else the address books or this device know about the person. A contact
    /// saved on this device with details of its own keeps them as they are; otherwise the
    /// details of every address book with this address are merged.
    pub card: ContactCard,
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

    /// The name, or else the organization, the address or the first phone number.
    pub fn display_name(&self) -> &str {
        [&self.name, &self.card.organization, &self.email]
            .into_iter()
            .find(|t| !t.is_empty())
            .or_else(|| self.card.phones.first().map(|p| &p.value))
            .map_or("", String::as_str)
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

    /// Whether every word of `query` is in the name, the address, a phone number, the nickname
    /// or the organization. A contact saved on this device has one row, so its other addresses
    /// count too; a synced contact has a row for each address.
    pub fn matches(&self, query: &str) -> bool {
        let texts = [
            &self.name,
            &self.email,
            &self.card.nickname,
            &self.card.organization,
        ]
        .map(|t| t.to_lowercase());
        let others = if self.id.is_some() {
            &self.card.emails[..]
        } else {
            &[]
        };
        query.split_whitespace().all(|word| {
            let word = word.to_lowercase();
            texts.iter().any(|t| t.contains(&word))
                || others
                    .iter()
                    .any(|e| e.value.to_lowercase().contains(&word))
                || self.card.phones.iter().any(|p| p.value.contains(&word))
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
    /// Saves a contact on this device under its first email address, with the rest of its card.
    pub fn save_contact(
        &mut self,
        id: Option<Uuid>,
        name: &str,
        card: ContactCard,
    ) -> Result<Uuid> {
        let mut card = card.trimmed();
        // The first address keys the contact and must be one mail can go to; the others are
        // kept as the address book wrote them, such as an Exchange directory name.
        let first = card
            .emails
            .first_mut()
            .ok_or_else(|| MailError::Invalid("Enter an email address.".into()))?;
        first.value = first
            .value
            .parse::<lettre::Address>()
            .map_err(service("Email address"))?
            .to_string();
        let email = first.value.clone();
        for field in &mut card.emails[1..] {
            if let Ok(address) = field.value.parse::<lettre::Address>() {
                field.value = address.to_string();
            }
        }
        // A birthday that reads as a date is kept as one; an address book's own words, such
        // as `Spring`, stay as written.
        card.birthday = mail_core::birthday(&card.birthday);
        // An address book may break a job title or organization over lines; the card keeps
        // each on one.
        for text in [&mut card.nickname, &mut card.organization, &mut card.title] {
            if text.contains(char::is_control) {
                *text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            }
        }
        let name = name.trim();
        if [
            name,
            &card.nickname,
            &card.organization,
            &card.title,
            &card.birthday,
        ]
        .iter()
        .any(|t| t.chars().any(char::is_control))
        {
            return Err(MailError::Invalid("Enter a single-line name.".into()));
        }
        let details = serde_json::to_string(&card).map_err(service("Save contact"))?;
        let tx = self.db.transaction().map_err(service("Save contact"))?;
        let contact_id = id.unwrap_or_else(Uuid::new_v4);
        let changes = match id {
            Some(_) => tx.execute(
                "UPDATE contacts SET name=?,email=?,card=? WHERE id=?",
                params![name, email, details, contact_id.to_string()],
            ),
            None => tx.execute(
                "INSERT INTO contacts(id,name,email,card) VALUES(?,?,?,?)",
                params![contact_id.to_string(), name, email, details],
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

    fn card(email: &str) -> ContactCard {
        ContactCard {
            emails: vec![mail_core::CardField::new("", email)],
            ..Default::default()
        }
    }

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
            .save_contact(None, "Local Name", card("alex@example.org"))
            .unwrap();
        engine
            .store_address_book(
                apple.id,
                &[
                    mail_core::AddressBookContact {
                        id: "alex".into(),
                        name: "Apple Name".into(),
                        card: card("Alex@example.org"),
                    },
                    mail_core::AddressBookContact {
                        id: "studio".into(),
                        name: "Studio".into(),
                        card: ContactCard {
                            phones: vec![mail_core::CardField::new("", "+49 555 123")],
                            ..Default::default()
                        },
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
                    card: card("alex@example.org"),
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
            .save_contact(None, "Alex Friend", card("friend@example.org"))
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
                .save_contact(None, "Invalid", card("this is not an address"))
                .is_err()
        );
        assert!(
            engine
                .save_contact(None, "No address", ContactCard::default())
                .is_err()
        );
        let id = engine
            .save_contact(None, "Chen, Avery", card("Avery@example.org"))
            .unwrap();
        assert!(
            engine
                .save_contact(None, "Duplicate", card("avery@example.org"))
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
            .save_contact(Some(id), "Avery Chen", card("avery@example.org"))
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
                .save_contact(Some(id), "Stale", card("avery@example.org"))
                .is_err()
        );
        engine
            .save_contact(None, "Avery", card("avery@example.org"))
            .unwrap();
        assert_eq!(engine.contacts().unwrap()[0].accounts.len(), 2);
    }

    #[test]
    fn a_birthday_should_be_saved_as_a_date_or_as_the_address_book_wrote_it() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let born = |birthday: &str| ContactCard {
            birthday: birthday.into(),
            ..card("alex@example.org")
        };
        let id = engine.save_contact(None, "Alex", born("19900412")).unwrap();
        assert_eq!(engine.contacts().unwrap()[0].card.birthday, "1990-04-12");
        engine
            .save_contact(Some(id), "Alex", born("Spring"))
            .unwrap();
        assert_eq!(engine.contacts().unwrap()[0].card.birthday, "Spring");
    }

    #[test]
    fn a_contact_saved_with_its_card_should_keep_it_over_the_address_books() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let apple = account(&engine, "apple@example.org");
        let book = mail_core::AddressBookContact {
            id: "alex".into(),
            name: "Alex".into(),
            card: ContactCard {
                organization: "Studio".into(),
                phones: vec![mail_core::CardField::new("work", "+49 555 1")],
                ..card("alex@example.org")
            },
        };
        engine.store_address_book(apple.id, &[book]).unwrap();
        let synced = engine.contacts().unwrap().remove(0);
        assert_eq!(synced.card.organization, "Studio");
        let mut edited = synced.card.clone();
        edited.phones.clear();
        edited.title = " Editor ".into();
        edited
            .emails
            .push(mail_core::CardField::new("home", "alex@home.example"));
        let id = engine.save_contact(None, "Alex Chen", edited).unwrap();
        drop(engine);

        let engine = Engine::open_at(directory.path()).unwrap();
        let alex = engine
            .contacts()
            .unwrap()
            .into_iter()
            .find(|c| c.id == Some(id))
            .unwrap();
        assert_eq!(alex.name, "Alex Chen");
        assert_eq!(alex.email, "alex@example.org");
        assert_eq!(alex.card.title, "Editor");
        assert!(alex.card.phones.is_empty(), "a removed phone stays removed");
        assert!(alex.matches("studio") && alex.matches("alex@home"));
        assert_eq!(alex.address_books, [apple.id]);
    }

    #[test]
    fn an_address_search_should_find_only_the_synced_row_for_that_address() {
        let directory = tempfile::tempdir().unwrap();
        let engine = Engine::open_at(directory.path()).unwrap();
        let apple = account(&engine, "apple@example.org");
        let mut avery = card("avery@home.example");
        avery
            .emails
            .push(mail_core::CardField::new("work", "avery@work.example"));
        let book = mail_core::AddressBookContact {
            id: "avery".into(),
            name: "Avery".into(),
            card: avery,
        };
        engine.store_address_book(apple.id, &[book]).unwrap();
        let found: Vec<_> = engine
            .contacts()
            .unwrap()
            .into_iter()
            .filter(|c| c.matches("avery@work.example"))
            .map(|c| c.email)
            .collect();
        assert_eq!(found, ["avery@work.example"]);
    }

    #[test]
    fn a_contact_with_an_exchange_directory_name_should_save_with_it() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let mut desk = card("desk@example.org");
        let internal = "/o=ExchangeLabs/ou=Exchange Administrative Group/cn=Recipients/cn=desk";
        desk.emails.push(mail_core::CardField::new("", internal));
        engine.save_contact(None, "Desk", desk).unwrap();
        let saved = engine.contacts().unwrap().remove(0);
        assert_eq!(saved.email, "desk@example.org");
        assert_eq!(saved.card.emails[1].value, internal);
    }

    #[test]
    fn a_contact_without_a_name_should_be_suggested_by_its_organization() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let desk = ContactCard {
            organization: "Coastal Review".into(),
            ..card("desk@example.org")
        };
        engine.save_contact(None, "", desk).unwrap();
        let directory = engine.contact_directory().unwrap();
        let found = directory.suggest("Coastal", None, &HashSet::new(), 0);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn a_job_title_on_two_lines_should_save_on_one() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let desk = ContactCard {
            title: "Director\nOperations".into(),
            ..card("desk@example.org")
        };
        engine.save_contact(None, "Desk", desk).unwrap();
        assert_eq!(
            engine.contacts().unwrap()[0].card.title,
            "Director Operations"
        );
    }

    #[test]
    fn a_contact_with_only_an_organization_should_go_by_it() {
        let studio = Contact {
            card: ContactCard {
                organization: "Studio".into(),
                phones: vec![mail_core::CardField::new("work", "+49 555 1")],
                ..Default::default()
            },
            ..Default::default()
        };
        assert_eq!(studio.display_name(), "Studio");
    }

    #[test]
    fn contacts_saved_before_cards_should_gain_their_address_books_details() {
        let directory = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let apple = account(&engine, "apple@example.org");
        let id = engine
            .save_contact(None, "Alex", card("alex@example.org"))
            .unwrap();
        engine
            .db
            .execute("UPDATE contacts SET card=NULL", [])
            .unwrap();
        let book = mail_core::AddressBookContact {
            id: "alex".into(),
            name: "Alex".into(),
            card: ContactCard {
                title: "Editor".into(),
                ..card("alex@example.org")
            },
        };
        engine.store_address_book(apple.id, &[book]).unwrap();
        let alex = engine
            .contacts()
            .unwrap()
            .into_iter()
            .find(|c| c.id == Some(id))
            .unwrap();
        assert_eq!(alex.card.title, "Editor");
        assert_eq!(alex.card.emails.len(), 1);
    }

    #[test]
    fn a_store_from_before_contact_cards_should_gain_them_on_open() {
        let directory = tempfile::tempdir().unwrap();
        let engine = Engine::open_at(directory.path()).unwrap();
        engine
            .db
            .execute_batch(
                "DROP TABLE contacts; CREATE TABLE contacts(id TEXT PRIMARY KEY, name TEXT NOT NULL,
                 email TEXT NOT NULL COLLATE NOCASE UNIQUE); PRAGMA user_version=5;",
            )
            .unwrap();
        drop(engine);
        let mut engine = Engine::open_at(directory.path()).unwrap();
        let id = engine
            .save_contact(None, "Alex", card("alex@example.org"))
            .unwrap();
        assert_eq!(engine.contacts().unwrap()[0].id, Some(id));
    }
}
