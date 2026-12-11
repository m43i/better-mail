use crate::{
    i18n::Label,
    state::{Screen, State},
};
pub use mail_core::CardList;
use mail_core::{CardField, ContactCard, Draft, MailError, Uuid};
use mail_engine::contacts::Contact;
use rune::TextEdit;

#[derive(Default, PartialEq, Eq)]
pub enum ContactPage {
    #[default]
    Browse,
    Edit(Option<Uuid>),
    Delete,
}

/// One labelled entry of a [`CardList`] being edited.
#[derive(Default)]
pub struct EntryEdit {
    pub label: String,
    pub value: TextEdit,
}

/// A text of the contact form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardText {
    Name,
    Nickname,
    Organization,
    Title,
    Birthday,
    Note,
    Entry(CardList, usize),
}

/// The contact card being edited: its name, texts and lists.
#[derive(Default)]
pub struct CardForm {
    pub name: TextEdit,
    pub nickname: TextEdit,
    pub organization: TextEdit,
    pub title: TextEdit,
    pub birthday: TextEdit,
    pub note: TextEdit,
    /// The entries of each list, in [`CardList::ALL`] order.
    lists: [Vec<EntryEdit>; 4],
}

impl CardForm {
    /// The form for a person's card, with `email` first among its addresses (none for ""), or
    /// an empty email line when there's none.
    pub fn new(name: &str, email: &str, card: &ContactCard) -> Self {
        let mut form = Self {
            name: TextEdit::new(name),
            nickname: TextEdit::new(&card.nickname),
            organization: TextEdit::new(&card.organization),
            title: TextEdit::new(&card.title),
            birthday: TextEdit::new(&card.birthday),
            note: TextEdit::new(&card.note),
            ..Default::default()
        };
        for list in CardList::ALL {
            *form.entries_mut(list) = card
                .list(list)
                .iter()
                .map(|f| EntryEdit {
                    label: f.label.clone(),
                    value: TextEdit::new(&f.value),
                })
                .collect();
        }
        // The address the person was chosen by leads, keeping its label, so a local copy
        // saved from it stays on its row.
        let emails = form.entries_mut(CardList::Email);
        let first = match emails
            .iter()
            .position(|e| e.value.text.eq_ignore_ascii_case(email))
        {
            Some(index) => emails.remove(index),
            None => EntryEdit {
                label: String::new(),
                value: TextEdit::new(email),
            },
        };
        if !email.is_empty() || emails.is_empty() {
            emails.insert(0, first);
        }
        form
    }

    pub fn card(&self) -> ContactCard {
        let mut card = ContactCard {
            nickname: self.nickname.text.clone(),
            organization: self.organization.text.clone(),
            title: self.title.text.clone(),
            birthday: self.birthday.text.clone(),
            note: self.note.text.clone(),
            ..Default::default()
        };
        for list in CardList::ALL {
            *card.list_mut(list) = self
                .entries(list)
                .iter()
                .map(|e| CardField::new(e.label.clone(), e.value.text.clone()))
                .collect();
        }
        card
    }

    pub fn entries(&self, list: CardList) -> &[EntryEdit] {
        &self.lists[list as usize]
    }

    pub fn entries_mut(&mut self, list: CardList) -> &mut Vec<EntryEdit> {
        &mut self.lists[list as usize]
    }

    /// The text being edited as `text`; an entry past the end of its list is added.
    pub fn text_mut(&mut self, text: CardText) -> &mut TextEdit {
        match text {
            CardText::Name => &mut self.name,
            CardText::Nickname => &mut self.nickname,
            CardText::Organization => &mut self.organization,
            CardText::Title => &mut self.title,
            CardText::Birthday => &mut self.birthday,
            CardText::Note => &mut self.note,
            CardText::Entry(list, index) => {
                let entries = self.entries_mut(list);
                if index >= entries.len() {
                    entries.resize_with(index + 1, EntryEdit::default);
                }
                &mut entries[index].value
            }
        }
    }
}

#[derive(Default)]
pub struct Directory {
    pub people: mail_engine::contacts::ContactDirectory,
    pub query: TextEdit,
    pub selected: Option<String>,
    pub page: ContactPage,
    pub form: CardForm,
    pub sender: Option<Uuid>,
    pub recent: Vec<mail_engine::threads::MessageKey>,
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
                s.contacts.form = CardForm::new(&sender.name, &sender.email, &sender.card);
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
        self.contacts.form = CardForm::new("", "", &ContactCard::default());
        self.open_select = None;
        self.contacts.page = ContactPage::Edit(None);
        self.notice.clear();
    }

    /// Edits the chosen contact. A synced or suggested contact is saved as a local copy that
    /// starts from everything its address books say.
    pub fn edit_contact(&mut self) {
        let Some(person) = self.contacts.selected_person() else {
            return;
        };
        // A saved contact keeps its own order; a synced one leads with the chosen address.
        let first = if person.id.is_some() {
            ""
        } else {
            &person.email
        };
        let (id, form) = (person.id, CardForm::new(&person.name, first, &person.card));
        self.contacts.form = form;
        self.contacts.page = ContactPage::Edit(id);
        self.open_select = None;
        self.notice.clear();
    }

    /// Adds an empty entry to `list` and returns its index.
    pub fn add_card_entry(&mut self, list: CardList) -> usize {
        let entries = self.contacts.form.entries_mut(list);
        entries.push(EntryEdit::default());
        entries.len() - 1
    }

    pub fn remove_card_entry(&mut self, list: CardList, index: usize) {
        let entries = self.contacts.form.entries_mut(list);
        if index < entries.len() {
            entries.remove(index);
        }
        self.open_select = None;
    }

    pub fn save_contact(&mut self) {
        let ContactPage::Edit(id) = self.contacts.page else {
            return;
        };
        let name = self.contacts.form.name.text.clone();
        let card = self.contacts.form.card().trimmed();
        if !card.identifiable(&name) {
            self.notice = Label::ContactDetailsNeeded.get().to_owned();
            return;
        }
        let first = card.emails.first().map(|e| e.value.clone());
        self.contacts.revision = self.contacts.revision.wrapping_add(1);
        self.contacts.loading = false;
        self.run(
            Label::Working,
            move |e| {
                let id = e.save_contact(id, &name, card)?;
                Ok((id, e.contact_directory()?))
            },
            move |s, (id, people)| {
                let selected = people
                    .iter()
                    .filter(|c| c.id == Some(id))
                    .min_by_key(|c| {
                        !first
                            .as_ref()
                            .is_some_and(|e| e.eq_ignore_ascii_case(&c.email))
                    })
                    .map(|c| c.key().to_owned());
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
