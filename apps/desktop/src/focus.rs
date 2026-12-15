//! Focus: the cross-account view Better Mail opens on. It lists what still needs attention
//! (unread inbox mail, Set aside conversations and starred mail) and empties toward inbox zero.
//!
//! Focus is a variant of the unified inbox view ([`InboxView`]): it refreshes the same inbox
//! sections and reads its rows from the conversation book, whose mailbox snapshot includes the
//! starred and unread inbox mail of pages that are not loaded.
use crate::{selection::ListRow, state::State};
use mail_core::{FolderRole, MailSearch, Summary, Uuid};
use mail_engine::threads::{Conversation, Member, MessageKey, Pile};
use std::{cell::RefCell, rc::Rc};

/// Which messages the cross-account inbox view (`unified` with [`Pile::Inbox`]) lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InboxView {
    /// Unread inbox mail, Set aside conversations and starred mail. The app opens here.
    #[default]
    Focus,
    /// Every inbox message, newest first.
    Inboxes,
}

/// Focus as last projected, with what it was projected from.
#[derive(Default)]
pub struct FocusCache(RefCell<Option<(FocusInputs, Rc<FocusList>)>>);

/// Everything Focus is projected from. The book and pending edits count by revision.
#[derive(PartialEq)]
pub struct FocusInputs {
    book: u64,
    edits: u64,
    search: MailSearch,
    reading: Option<MessageKey>,
    grouped: bool,
    /// Each account's ID, address, inbox folder and Trash and Spam folders.
    accounts: Vec<(Uuid, String, Option<String>, Vec<String>)>,
}

/// Focus projected from the book and pending edits.
pub(crate) struct FocusList {
    /// Listed rows, newest first; one per conversation when the list groups them.
    pub rows: Vec<MessageKey>,
    /// Unread listed messages, newest first: what Power through steps through.
    pub unread: Vec<MessageKey>,
    /// Unread Focus mail before search filters: the sidebar count.
    pub badge: usize,
}

impl State {
    /// Opens Focus, the view the app starts on.
    pub fn show_focus(&mut self) {
        self.open_inbox_view(InboxView::Focus);
    }

    /// Whether the open message list is the cross-account inbox view, Focus or Inboxes.
    pub fn inbox_view_open(&self) -> bool {
        self.unified
            && self.pile == Pile::Inbox
            && self.tags.mail.is_none()
            && self.collection.role.is_none()
    }

    /// Whether the open message list is Focus.
    pub fn in_focus(&self) -> bool {
        self.inbox_view_open() && self.inbox_view == InboxView::Focus
    }

    /// Whether a message belongs in Focus, by its conversation's pile and its current flags:
    /// every message of a Set aside conversation, unread inbox mail, and starred mail outside
    /// the Screener, Trash and Spam.
    fn belongs_in_focus(&self, thread: &Conversation, key: &MessageKey, mail: &Summary) -> bool {
        match self.shown_pile(thread) {
            Pile::SetAside => true,
            Pile::Screener | Pile::ScreenedOut => false,
            pile @ (Pile::Inbox | Pile::ReplyLater) => {
                (mail.starred && !self.discarded(key))
                    || (pile == Pile::Inbox
                        && !mail.read
                        && self
                            .sections
                            .get(&key.account)
                            .is_some_and(|g| g.inbox == key.folder))
            }
        }
    }

    fn discarded(&self, key: &MessageKey) -> bool {
        self.account_folders(key.account).iter().any(|f| {
            f.id == key.folder && matches!(f.effective_role(), FolderRole::Trash | FolderRole::Spam)
        })
    }

    /// Focus as listed now, computed once per change of what it depends on and shared by the
    /// list, its counts and Power through.
    pub(crate) fn focus(&self) -> Rc<FocusList> {
        let inputs = FocusInputs {
            book: self.book.revision(),
            edits: self.edits.revision(),
            search: self.filters.applied.clone(),
            reading: self
                .selected_key
                .clone()
                .filter(|_| self.selected.is_some()),
            grouped: self.preferences.group_by_conversation,
            accounts: self
                .accounts
                .iter()
                .map(|a| {
                    let discarded = self
                        .account_folders(a.id)
                        .iter()
                        .filter(|f| {
                            matches!(f.effective_role(), FolderRole::Trash | FolderRole::Spam)
                        })
                        .map(|f| f.id.clone())
                        .collect();
                    let inbox = self.sections.get(&a.id).map(|g| g.inbox.clone());
                    (a.id, a.email.clone(), inbox, discarded)
                })
                .collect(),
        };
        let mut cache = self.focus_cache.0.borrow_mut();
        if let Some((cached, list)) = cache.as_ref()
            && *cached == inputs
        {
            return list.clone();
        }
        let list = Rc::new(self.project_focus(&inputs));
        *cache = Some((inputs, list.clone()));
        list
    }

    fn project_focus(&self, inputs: &FocusInputs) -> FocusList {
        let q = &inputs.search;
        let mut badge = 0;
        let mut listed = Vec::new();
        for t in self.book.conversations() {
            let title = self.shown_title(t);
            for m in &t.members {
                let copies: Vec<_> = m
                    .copies()
                    .filter_map(|(key, mail)| Some((key, self.edited(m, key, mail)?)))
                    .collect();
                // A message is in Focus when any of its copies qualifies; an unread one counts.
                let qualifying = copies
                    .iter()
                    .filter(|(key, mail)| self.belongs_in_focus(t, key, mail))
                    .min_by_key(|(_, mail)| mail.read);
                badge += usize::from(qualifying.is_some_and(|(_, mail)| !mail.read));
                // The open copy stays listed until another opens, even once it no longer
                // qualifies; otherwise the row shows the copy that made the message qualify.
                let Some(&(key, mail)) = copies
                    .iter()
                    .find(|(key, _)| inputs.reading.as_ref() == Some(*key))
                    .or(qualifying)
                else {
                    continue;
                };
                let Some((_, email, ..)) = inputs.accounts.iter().find(|a| a.0 == key.account)
                else {
                    continue;
                };
                if q.accepts_account(email) && q.matches_saved(mail, title, "") {
                    listed.push((t.id, key, mail));
                }
            }
        }
        listed.sort_by(|(_, a, a_mail), (_, b, b_mail)| {
            b_mail
                .timestamp_ms()
                .cmp(&a_mail.timestamp_ms())
                .then_with(|| a.account.cmp(&b.account))
                .then_with(|| a.folder.cmp(&b.folder))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut seen = std::collections::HashSet::new();
        FocusList {
            rows: listed
                .iter()
                .filter(|(thread, ..)| !inputs.grouped || seen.insert(*thread))
                .map(|(_, key, _)| (*key).clone())
                .collect(),
            unread: listed
                .iter()
                .filter(|(.., mail)| !mail.read)
                .map(|(_, key, _)| (*key).clone())
                .collect(),
            badge,
        }
    }

    /// The first `limit` rows of Focus, newest first: one per conversation (its newest Focus
    /// message) when the list groups conversations, otherwise one per message.
    pub(crate) fn focus_rows(&self, limit: usize) -> Vec<ListRow<'_>> {
        self.focus()
            .rows
            .iter()
            .take(limit)
            .filter_map(|key| {
                let mail = self.edited_copy(key)?;
                Some(ListRow {
                    key: key.clone(),
                    mail,
                    date: mail.timestamp_ms(),
                    address: self
                        .accounts
                        .iter()
                        .find(|a| a.id == key.account)
                        .map(|a| a.email.as_str()),
                })
            })
            .collect()
    }

    /// A copy of a message as pending edits leave it. Gmail gives a message one ID and one
    /// set of flags whatever labels it carries, so an edit made through one label stands for
    /// every label of that message.
    fn edited<'a>(
        &'a self,
        member: &'a Member,
        key: &MessageKey,
        mail: &'a Summary,
    ) -> Option<&'a Summary> {
        if !self.edits.pending(key)
            && let Some((label, label_mail)) = member
                .copies()
                .find(|(other, _)| self.same_gmail_message(other, key) && self.edits.pending(other))
        {
            return self.edits.visible(label, label_mail);
        }
        self.edits.visible(key, mail)
    }

    /// The copy of a message filed under `key`, as pending edits leave it.
    pub(crate) fn edited_copy(&self, key: &MessageKey) -> Option<&Summary> {
        let (member, mail) = self.book.copy(key)?;
        self.edited(member, key, mail)
    }

    /// Whether two indexed copies are one Gmail message under two labels.
    pub(crate) fn same_gmail_message(&self, a: &MessageKey, b: &MessageKey) -> bool {
        a != b
            && a.account == b.account
            && a.id == b.id
            && self
                .accounts
                .iter()
                .any(|x| x.id == a.account && x.provider == mail_core::Provider::Gmail)
    }

    /// Unread Focus mail regardless of search filters, for the sidebar count.
    pub fn focus_unread(&self) -> usize {
        self.focus().badge
    }

    /// Whether an empty Focus means inbox zero: every account's inbox and the conversations
    /// behind it have loaded without a warning or error.
    pub fn focus_loaded(&self) -> bool {
        self.book_ready
            && self.accounts.iter().all(|a| {
                self.sections.get(&a.id).is_some_and(|g| {
                    g.loading.is_none() && g.warning.is_empty() && !g.inbox.is_empty()
                })
            })
    }

    /// Whether the open unified view still lists a conversation in the pile it is shown in.
    pub(crate) fn keeps_in_view(&self, thread: &Conversation) -> bool {
        if !self.in_focus() {
            return self.shown_pile(thread) == self.pile;
        }
        thread.members.iter().any(|m| {
            m.copies().any(|(key, mail)| {
                self.edited(m, key, mail)
                    .is_some_and(|mail| self.belongs_in_focus(thread, key, mail))
            })
        })
    }
}

#[cfg(test)]
mod tests;
