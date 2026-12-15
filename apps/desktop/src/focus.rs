//! Focus: the cross-account view Better Mail opens on. It lists what still needs attention
//! (unread inbox mail, Set aside conversations and starred mail) and empties toward inbox zero.
//!
//! Focus is a variant of the unified inbox view ([`InboxView`]): it refreshes the same inbox
//! sections and reads its rows from the conversation book, whose mailbox snapshot includes the
//! starred and unread inbox mail of pages that are not loaded.
use crate::{selection::ListRow, state::State};
use mail_core::{FolderRole, MailSearch, Summary, Uuid};
use mail_engine::threads::{Conversation, MessageKey, Pile};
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
    /// Unread messages a qualifying copy of which the search accepts, newest first: what
    /// Power through steps through and counts. The open copy, kept listed for display only,
    /// is not among them once it no longer qualifies.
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
        let mut badge = 0;
        let mut listed = Vec::new();
        let mut unread = Vec::new();
        for t in self.book.conversations() {
            let title = self.shown_title(t);
            let searched =
                |key: &MessageKey, mail: &Summary| self.focus_search_accepts(title, key, mail);
            for m in &t.members {
                // The copies that qualify for Focus, and the open copy, which stays listed
                // until another opens even once it no longer qualifies.
                let copies: Vec<_> = m
                    .copies()
                    .filter_map(|(key, mail)| {
                        let mail = self.edits.in_book(key, mail)?;
                        let open = inputs.reading.as_ref() == Some(key);
                        let belongs = self.belongs_in_focus(t, key, mail);
                        (open || belongs).then_some((key, mail, open, belongs))
                    })
                    .collect();
                // A message counts when an unread copy qualifies, whatever the search.
                badge += usize::from(
                    copies
                        .iter()
                        .any(|(_, mail, _, belongs)| *belongs && !mail.read),
                );
                // The row shows the open copy, else a copy the search accepts, unread first.
                let shown = copies
                    .iter()
                    .filter(|(key, mail, ..)| searched(key, mail))
                    .min_by_key(|(_, mail, open, _)| (!open, mail.read));
                if let Some(&(key, mail, ..)) = shown {
                    listed.push((t.id, key, mail));
                }
                // Power through steps through a qualifying unread copy the search accepts,
                // whichever copy the row shows: keeping the open copy listed is for display.
                if let Some(&(key, mail, ..)) = copies
                    .iter()
                    .find(|(key, mail, _, belongs)| *belongs && !mail.read && searched(key, mail))
                {
                    unread.push((key, mail));
                }
            }
        }
        let newest_first = |(a, a_mail): (&MessageKey, &Summary),
                            (b, b_mail): (&MessageKey, &Summary)| {
            b_mail
                .timestamp_ms()
                .cmp(&a_mail.timestamp_ms())
                .then_with(|| a.account.cmp(&b.account))
                .then_with(|| a.folder.cmp(&b.folder))
                .then_with(|| a.id.cmp(&b.id))
        };
        listed.sort_by(|(_, a, a_mail), (_, b, b_mail)| newest_first((a, a_mail), (b, b_mail)));
        unread.sort_by(|a, b| newest_first(*a, *b));
        let mut seen = std::collections::HashSet::new();
        FocusList {
            rows: listed
                .iter()
                .filter(|(thread, ..)| !inputs.grouped || seen.insert(*thread))
                .map(|(_, key, _)| (*key).clone())
                .collect(),
            unread: unread.into_iter().map(|(key, _)| key.clone()).collect(),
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
                let (_, mail) = self.book.copy(key)?;
                let mail = self.edits.in_book(key, mail)?;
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

    /// The other labels' copies of a Gmail message in the book: one message with one ID and
    /// one set of flags. Other providers' copies in other folders are separate messages.
    pub(crate) fn other_labels(&self, key: &MessageKey) -> Vec<MessageKey> {
        let Some((member, _)) = self.book.copy(key).filter(|_| self.is_gmail(key.account)) else {
            return Vec::new();
        };
        member
            .copies()
            .map(|(other, _)| other)
            .filter(|other| *other != key && other.id == key.id)
            .cloned()
            .collect()
    }

    /// Whether the search applied to Focus accepts a copy in a conversation titled `title`.
    fn focus_search_accepts(&self, title: &str, key: &MessageKey, mail: &Summary) -> bool {
        let search = &self.filters.applied;
        self.accounts
            .iter()
            .find(|a| a.id == key.account)
            .is_some_and(|a| search.accepts_account(&a.email))
            && search.matches_saved(mail, title, "")
    }

    /// A copy Power through can step to in Focus, as pending edits leave it: in the book,
    /// unread, qualifying for Focus and accepted by the applied search.
    fn focus_unread_copy(&self, key: &MessageKey) -> Option<&Summary> {
        let thread = self.book.containing(key)?;
        let (_, mail) = self.book.copy(key)?;
        let mail = self.edits.in_book(key, mail)?;
        (!mail.read
            && self.belongs_in_focus(thread, key, mail)
            && self.focus_search_accepts(self.shown_title(thread), key, mail))
        .then_some(mail)
    }

    /// A queued Focus message to step to, checked by the message rather than by the copy
    /// Focus happened to queue: the queued copy while it can be stepped to, otherwise another
    /// label of the same Gmail message that can (a newer label indexed meanwhile, or a new
    /// snapshot without the queued one).
    pub(crate) fn focus_unread_message(&self, key: &MessageKey) -> Option<(MessageKey, &Summary)> {
        if let Some(mail) = self.focus_unread_copy(key) {
            return Some((key.clone(), mail));
        }
        if !self.is_gmail(key.account) {
            return None;
        }
        self.book
            .conversations()
            .flat_map(|t| &t.members)
            .flat_map(|m| m.copies())
            .filter(|(other, _)| other.account == key.account && other.id == key.id)
            .find_map(|(other, _)| Some((other.clone(), self.focus_unread_copy(other)?)))
    }

    /// Whether an account's folders are Gmail labels on one message with one ID.
    pub(crate) fn is_gmail(&self, account: Uuid) -> bool {
        self.accounts
            .iter()
            .any(|a| a.id == account && a.provider == mail_core::Provider::Gmail)
    }

    /// Unread Focus mail regardless of search filters, for the sidebar count.
    pub fn focus_unread(&self) -> usize {
        self.focus().badge
    }

    /// Whether an empty Focus means inbox zero: every account's inbox and the conversations
    /// behind it have loaded without a warning or error, and the conversations were read after
    /// each account's older mail was found. A move still on its way may bring a starred or
    /// set-aside message back under its destination, so it waits for that too.
    pub fn focus_loaded(&self) -> bool {
        self.book_ready
            && !self.edits.moving()
            && self.accounts.iter().all(|a| {
                self.indexed_accounts.contains(&a.id)
                    && self.sections.get(&a.id).is_some_and(|g| {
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
                self.edits
                    .in_book(key, mail)
                    .is_some_and(|mail| self.belongs_in_focus(thread, key, mail))
            })
        })
    }
}

#[cfg(test)]
mod tests;
