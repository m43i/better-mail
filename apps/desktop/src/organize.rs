use crate::{
    i18n::Label,
    state::{Screen, State},
};
use mail_core::{Account, Summary};
use mail_engine::{
    Engine,
    threads::{Conversation, Member, MessageKey, Pile, ThreadEdit},
};
use rune::TextEdit;
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Message,
    Conversation,
}
impl Destination {
    pub fn label(self) -> Label {
        match self {
            Self::Message => Label::MoveMessage,
            Self::Conversation => Label::MergeConversations,
        }
    }
}

#[derive(Default)]
pub struct Organize {
    pub message: Option<MessageKey>,
    pub title: TextEdit,
    pub search: TextEdit,
    pub target: Option<Destination>,
    pub selected_target: Option<mail_core::Uuid>,
    pub target_limit: usize,
}
/// What a reload of the conversation book read from the store, in the order it was read.
pub(crate) struct BookSnapshot {
    pub indexed: std::collections::HashSet<mail_core::Uuid>,
    pub book: mail_engine::threads::ThreadBook,
    pub unread: u32,
}

impl State {
    /// Rows of the open pile view, newest first, after search filters and conversation grouping.
    pub fn pile_rows(&self) -> Vec<&Member> {
        self.conversation_rows(|t| self.shown_pile(t) == self.pile)
    }
    /// Newest-first rows of the matching conversations after search filters and grouping.
    pub fn conversation_rows(&self, include: impl Fn(&Conversation) -> bool) -> Vec<&Member> {
        let q = &self.filters.applied;
        let mut rows: Vec<_> = self
            .book
            .conversations()
            .filter(|t| include(t))
            .flat_map(|t| {
                t.members
                    .iter()
                    .filter(move |m| {
                        self.accounts
                            .iter()
                            .find(|a| a.id == m.key.account)
                            .is_some_and(|account| {
                                q.accepts_account(&account.email)
                                    && self.edits.visible(&m.key, &m.mail).is_some_and(|mail| {
                                        q.matches_saved(mail, self.shown_title(t), "")
                                    })
                            })
                    })
                    .take(if self.preferences.group_by_conversation {
                        1
                    } else {
                        usize::MAX
                    })
            })
            .collect();
        rows.sort_by(|a, b| {
            b.mail
                .timestamp_ms()
                .cmp(&a.mail.timestamp_ms())
                .then_with(|| a.key.account.cmp(&b.key.account))
                .then_with(|| a.key.folder.cmp(&b.key.folder))
                .then_with(|| a.key.id.cmp(&b.key.id))
        });
        rows
    }
    /// Inboxes rows, newest first. Conversations filed in another pile are left out.
    pub fn inbox_rows(&self) -> Vec<(&Account, &Summary, Option<i64>, MessageKey)> {
        self.inbox_messages(self.preferences.group_by_conversation)
            .collect()
    }
    pub(crate) fn inbox_messages(
        &self,
        grouped: bool,
    ) -> impl Iterator<Item = (&Account, &Summary, Option<i64>, MessageKey)> + '_ {
        let rows = mail_core::inbox_timeline(
            self.accounts
                .iter()
                .filter_map(|a| Some((a, &self.sections.get(&a.id)?.page))),
        );
        let mut seen = std::collections::HashSet::new();
        rows.into_iter().filter_map(move |(a, m, date)| {
            let key = MessageKey {
                account: a.id,
                folder: self.sections[&a.id].inbox.clone(),
                id: m.id.clone(),
            };
            let m = self.edits.visible(&key, m)?;
            let thread = self.thread_for(&key);
            let title = thread.map_or("", |t| self.shown_title(t));
            (self.filters.applied.accepts_account(&a.email)
                && self.filters.applied.matches_headers(m, title)
                && thread.is_none_or(|t| {
                    self.shown_pile(t) == Pile::Inbox && (!grouped || seen.insert(t.id))
                }))
            .then_some((a, m, date, key))
        })
    }
    pub(crate) fn conversation_scope(&self) -> mail_engine::threads::ConversationScope {
        use mail_engine::threads::ConversationScope;
        if matches!(self.screen, Screen::Contacts | Screen::Organize) {
            return ConversationScope::All;
        }
        let mut keys = vec![];
        let mut append = |account, folder: &str, page: &mail_core::Page| {
            keys.extend(page.messages.iter().map(|item| MessageKey {
                account,
                folder: folder.into(),
                id: item.id.clone(),
            }));
        };
        for (&account, section) in &self.sections {
            append(account, &section.inbox, &section.page);
        }
        for (&account, group) in &self.collection.accounts {
            append(account, &group.folder, &group.page);
        }
        if let Some(account) = self.active {
            append(account, &self.folder, &self.page);
        }
        keys.extend(self.selected_key.clone());
        ConversationScope::Mailbox(keys)
    }
    pub fn reload_book(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.book_request = self.book_request.wrapping_add(1);
        self.book_ready = false;
        if self.book_loading {
            return;
        }
        self.book_loading = true;
        let request = self.book_request;
        let scope = self.conversation_scope();
        std::thread::spawn(move || {
            let result = Engine::open().and_then(|e| {
                Ok(BookSnapshot {
                    indexed: e.indexed_accounts()?,
                    book: e.conversation_snapshot(&scope)?,
                    unread: e.unread_inbox_count()?,
                })
            });
            handle.update(move |s, _| s.book_arrived(request, result));
        });
    }
    /// A conversation snapshot finished. Only the latest request counts; an older one asks
    /// again.
    pub(crate) fn book_arrived(&mut self, request: u64, result: mail_core::Result<BookSnapshot>) {
        self.book_loading = false;
        if self.book_request != request {
            self.reload_book();
            return;
        }
        match result {
            Ok(snapshot) => {
                self.set_unread_count(snapshot.unread);
                self.book = snapshot.book;
                self.indexed_accounts = snapshot.indexed;
                self.book_ready = true;
                self.reload_tags();
                if self.screen == Screen::Contacts {
                    self.refresh_contact_threads();
                }
            }
            Err(err) => {
                self.book_ready = false;
                self.notice = err.to_string();
            }
        }
    }
    pub fn thread_for(&self, key: &MessageKey) -> Option<&Conversation> {
        self.book.containing(key)
    }
    pub fn current_thread(&self) -> Option<&Conversation> {
        self.selected.as_ref()?;
        self.thread_for(self.selected_key.as_ref()?)
    }
    pub fn show_pile(&mut self, pile: Pile) {
        self.selection.clear();
        self.collection = Default::default();
        self.stop_triage();
        self.screen = Screen::Mail;
        self.unified = true;
        self.pile = pile;
        self.inbox_view = crate::focus::InboxView::Inboxes;
        self.tags.mail = None;
        self.clear_reader();
        self.search = Default::default();
        self.query.clear();
        self.filters = Default::default();
        self.show_folders = false;
        self.reload_book();
    }
    pub fn open_organizer(&mut self) {
        if let Some(key) = self
            .selected_key
            .clone()
            .filter(|_| self.selected.is_some())
        {
            self.open_organizer_for(key);
        }
    }
    pub fn open_organizer_for(&mut self, key: MessageKey) {
        let Some(thread) = self.thread_for(&key) else {
            return;
        };
        self.organize = Organize {
            title: TextEdit::new(self.shown_title(thread)),
            message: Some(key),
            ..Default::default()
        };
        self.screen = Screen::Organize;
        self.reload_book();
    }
    pub fn organizer_thread(&self) -> Option<&Conversation> {
        self.thread_for(self.organize.message.as_ref()?)
    }
    pub fn choose_destination(&mut self, kind: Destination) {
        self.organize.target = Some(kind);
        self.organize.search = TextEdit::default();
        self.organize.selected_target = None;
        self.organize.target_limit = mail_core::PAGE_SIZE;
    }
    pub fn dismiss_organizer(&mut self) {
        if self.busy.is_some() {
            return;
        }
        if self.organize.target.take().is_none() {
            self.screen = Screen::Mail;
            self.reload_book();
        }
    }
    pub fn confirm_destination(&mut self) {
        let Some(target) = self.organize.selected_target else {
            return;
        };
        match self.organize.target {
            Some(Destination::Conversation) => self.edit_thread(ThreadEdit::MergeInto(target)),
            Some(Destination::Message) => {
                if let Some(key) = self.organize.message.clone() {
                    self.edit_thread(ThreadEdit::MoveMessage(key, target));
                }
            }
            None => {}
        }
    }
    pub fn edit_thread(&mut self, edit: ThreadEdit) {
        let key = if self.screen == Screen::Organize {
            &self.organize.message
        } else {
            &self.selected_key
        };
        if let Some(key) = key.clone() {
            self.edit_thread_for(&key, edit);
        }
    }
    pub fn edit_thread_for(&mut self, key: &MessageKey, edit: ThreadEdit) {
        let Some(thread) = self.thread_for(key) else {
            return;
        };
        let id = thread.id;
        let choice = match &edit {
            ThreadEdit::File(pile, until) => {
                Some(crate::mail_edits::Choice::Pile(id, *pile, *until))
            }
            ThreadEdit::Rename(name) => {
                Some(crate::mail_edits::Choice::Rename(id, name.trim().into()))
            }
            _ => None,
        };
        if let Some(choice) = choice {
            if self.screen == Screen::Organize {
                self.screen = Screen::Mail;
            }
            self.save_choice(choice);
            return;
        }
        let scope = self.conversation_scope();
        self.run(
            Label::Working,
            move |e| {
                e.edit_conversation(id, edit)?;
                Ok((e.conversation_snapshot(&scope)?, e.unread_inbox_count()?))
            },
            move |s, (book, unread)| {
                s.set_unread_count(unread);
                s.book_request = s.book_request.wrapping_add(1);
                s.book = book;
                s.screen = Screen::Mail;
            },
        );
    }
}
