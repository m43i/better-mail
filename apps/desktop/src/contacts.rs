use crate::{
    i18n::Label,
    state::{Screen, State},
};
use mail_core::{Draft, MailError, Uuid};
use mail_engine::contacts::Contact;
use rune::TextEdit;

#[derive(Default, PartialEq, Eq)]
pub enum ContactPage {
    #[default]
    Browse,
    Edit(Option<Uuid>),
    Delete,
}

#[derive(Default)]
pub struct Directory {
    pub people: mail_engine::contacts::ContactDirectory,
    pub query: TextEdit,
    pub selected: Option<String>,
    pub page: ContactPage,
    pub name: TextEdit,
    pub email: TextEdit,
    pub sender: Option<Uuid>,
    pub recent: Vec<mail_engine::threads::MessageKey>,
    pub choose_sender: bool,
    pub limit: usize,
    pub loading: bool,
    pub syncing: std::collections::BTreeSet<Uuid>,
    pub sync_errors: std::collections::BTreeMap<Uuid, MailError>,
    revision: u64,
}

impl Directory {
    pub fn selected_person(&self) -> Option<&Contact> {
        let email = self.selected.as_deref()?;
        self.people.iter().find(|c| c.key() == email)
    }
    pub fn select(&mut self, email: String) {
        self.selected = Some(email);
        self.page = ContactPage::Browse;
        self.sender = None;
        self.choose_sender = false;
    }
}

impl State {
    pub fn select_contact(&mut self, email: String) {
        self.contacts.select(email);
        self.refresh_contact_threads();
    }

    pub fn refresh_contact_threads(&mut self) {
        let Some(person) = self.contacts.selected_person() else {
            self.contacts.recent.clear();
            return;
        };
        // Members are newest first. Show one row per conversation at the date this person participated.
        let mut related: Vec<_> = self
            .book
            .conversations()
            .filter_map(|t| {
                let member = t.members.iter().find(|m| person.participates_in(&m.mail))?;
                Some((
                    std::cmp::Reverse(member.mail.timestamp_ms()),
                    t.id,
                    &member.key,
                ))
            })
            .collect();
        related.sort_unstable_by_key(|(time, id, _)| (*time, *id));
        self.contacts.recent = related
            .into_iter()
            .take(6)
            .map(|(_, _, key)| key.clone())
            .collect();
    }

    pub fn visit_contacts(&mut self) {
        if self.screen == Screen::Contacts {
            return;
        }
        self.screen = Screen::Contacts;
        self.reload_book();
        self.contacts.limit = mail_core::PAGE_SIZE;
        self.notice.clear();
        self.reload_contacts();
        self.sync_address_books();
    }

    pub fn sync_address_books(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        for account in &self.accounts {
            let id = account.id;
            if !mail_engine::contacts::has_address_book(&account.provider)
                || !self.contacts.syncing.insert(id)
            {
                continue;
            }
            self.contacts.sync_errors.remove(&id);
            let handle = handle.clone();
            std::thread::spawn(move || {
                let result = mail_engine::Engine::open().and_then(|mut e| e.sync_address_book(id));
                handle.update(move |s, _| {
                    s.contacts.syncing.remove(&id);
                    if !s.accounts.iter().any(|a| a.id == id) {
                        return;
                    }
                    match result {
                        Ok(()) => s.reload_contacts(),
                        Err(error) => {
                            s.contacts.sync_errors.insert(id, error);
                        }
                    }
                });
            });
        }
    }

    pub fn reconnect_address_book(&mut self, account: Uuid) {
        self.run(
            Label::Browser,
            move |e| e.reconnect(account),
            |s, ()| {
                s.sync_address_books();
                s.reload_calendar();
            },
        );
    }

    pub fn reload_contacts(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.contacts.revision = self.contacts.revision.wrapping_add(1);
        let revision = self.contacts.revision;
        self.contacts.loading = true;
        std::thread::spawn(move || {
            let result = mail_engine::Engine::open().and_then(|e| e.contact_directory());
            handle.update(move |s, _| {
                if revision != s.contacts.revision {
                    return;
                }
                s.contacts.loading = false;
                match result {
                    Ok(people) => {
                        s.contacts.people = people;
                        if s.contacts.selected_person().is_none() {
                            s.contacts.selected = None;
                        }
                        s.refresh_contact_threads();
                    }
                    Err(e) if s.screen == Screen::Contacts => s.notice = e.to_string(),
                    Err(_) => {}
                }
            });
        });
    }

    pub fn contact_from_sender(&mut self, account: Uuid, from: &str) {
        let Some(sender) = Contact::from_sender(account, from) else {
            self.notice = Label::InvalidEmail.get().into();
            return;
        };
        let open = move |s: &mut Self| {
            s.screen = Screen::Contacts;
            s.contacts.query = TextEdit::default();
            let known = s
                .contacts
                .people
                .iter()
                .find(|c| c.email.eq_ignore_ascii_case(&sender.email))
                .map(|c| (c.email.clone(), c.is_saved()));
            if let Some((email, saved)) = known {
                s.select_contact(email);
                if !saved {
                    s.edit_contact();
                }
            } else {
                s.contacts.selected = None;
                s.new_contact();
                s.contacts.name = TextEdit::new(&sender.name);
                s.contacts.email = TextEdit::new(&sender.email);
            }
            s.contacts.sender = Some(account);
        };
        if self.handle.is_none() {
            open(self);
        } else {
            self.run(
                Label::Working,
                |e| e.contact_directory(),
                move |s, people| {
                    s.contacts.people = people;
                    open(s);
                },
            );
        }
    }

    pub fn contact_sender(&self) -> Option<Uuid> {
        let person = self.contacts.selected_person()?;
        if person.email.is_empty() {
            return None;
        }
        let configured = |id: &Uuid| self.accounts.iter().any(|a| a.id == *id);
        self.contacts
            .sender
            .filter(configured)
            .or_else(|| self.active.filter(|id| person.accounts.contains(id)))
            .or_else(|| person.accounts.iter().find(|id| configured(id)).copied())
            .or_else(|| self.new_draft_sender())
    }

    pub fn write_to_contact(&mut self) {
        if let Some(person) = self.contacts.selected_person()
            && let Some(account) = self.contact_sender()
        {
            self.compose_from(
                account,
                Draft {
                    to: person.recipient(),
                    ..Default::default()
                },
            );
        }
    }

    pub fn new_contact(&mut self) {
        self.contacts.sender = None;
        self.contacts.name = TextEdit::default();
        self.contacts.email = TextEdit::default();
        self.contacts.choose_sender = false;
        self.contacts.page = ContactPage::Edit(None);
        self.notice.clear();
    }

    pub fn edit_contact(&mut self) {
        let Some(person) = self.contacts.selected_person() else {
            return;
        };
        let (id, name, email) = (
            person.id,
            TextEdit::new(&person.name),
            TextEdit::new(&person.email),
        );
        self.contacts.name = name;
        self.contacts.email = email;
        self.contacts.page = ContactPage::Edit(id);
        self.contacts.choose_sender = false;
        self.notice.clear();
    }

    pub fn save_contact(&mut self) {
        let ContactPage::Edit(id) = self.contacts.page else {
            return;
        };
        let name = self.contacts.name.text.clone();
        let email = self.contacts.email.text.clone();
        self.contacts.revision = self.contacts.revision.wrapping_add(1);
        self.contacts.loading = false;
        self.run(
            Label::Working,
            move |e| {
                let id = e.save_contact(id, &name, &email)?;
                Ok((id, e.contact_directory()?))
            },
            |s, (id, people)| {
                let selected = people
                    .iter()
                    .find(|c| c.id == Some(id))
                    .map(|c| c.email.clone());
                s.contacts.people = people;
                s.contacts.selected = selected;
                s.refresh_contact_threads();
                s.contacts.page = ContactPage::Browse;
                s.contacts.query = TextEdit::default();
            },
        );
    }

    pub fn delete_contact(&mut self) {
        let Some(id) = self.contacts.selected_person().and_then(|c| c.id) else {
            return;
        };
        self.contacts.revision = self.contacts.revision.wrapping_add(1);
        self.contacts.loading = false;
        self.run(
            Label::Working,
            move |e| {
                e.remove_contact(id)?;
                e.contact_directory()
            },
            |s, people| {
                s.contacts.people = people;
                s.contacts.selected = None;
                s.contacts.page = ContactPage::Browse;
            },
        );
    }
}
