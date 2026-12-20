//! Focus: the cross-account view Better Mail opens on. It lists what still needs attention in
//! sections ([`Section`]): conversations that returned to the inbox, unread inbox mail, Set aside
//! conversations without a return time, and starred mail. It empties toward inbox zero.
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
    /// What needs attention, in sections. The app opens here.
    #[default]
    Focus,
    /// Every inbox message, newest first.
    Inboxes,
}

/// Why Focus lists a row, in the order the sections show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    /// Returned to the inbox and not dealt with yet.
    Back,
    /// Unread in the inbox.
    New,
    /// Set aside without a return time.
    Aside,
    Starred,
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
    /// Whether the open message was unread when it opened, which keeps its row in place.
    reading_new: bool,
    grouped: bool,
    /// Each account's ID, address, inbox folder and Trash and Spam folders.
    accounts: Vec<(Uuid, String, Option<String>, Vec<String>)>,
}

/// Focus projected from the book and pending edits.
pub(crate) struct FocusList {
    /// Listed rows by section, newest first in each; one per conversation when the list groups
    /// them.
    pub rows: Vec<(Section, MessageKey)>,
    /// What Power through steps through and counts: the newest message of each returned
    /// conversation, then unread messages, newest first. Of each the search accepts a
    /// qualifying copy. The open copy, kept listed for display only, is not among them once it
    /// no longer qualifies.
    pub queue: Vec<MessageKey>,
    /// Returned conversations and unread Focus mail before search filters: the sidebar count.
    pub badge: usize,
}

impl FocusList {
    pub fn section(&self, key: &MessageKey) -> Option<Section> {
        self.rows
            .iter()
            .find(|(_, row)| row == key)
            .map(|(section, _)| *section)
    }
    /// How many rows a section has, shown or not.
    pub fn count(&self, section: Section) -> usize {
        self.rows.iter().filter(|(s, _)| *s == section).count()
    }
    /// The rows of returned conversations.
    pub fn returned(&self) -> Vec<MessageKey> {
        self.rows
            .iter()
            .filter(|(section, _)| *section == Section::Back)
            .map(|(_, key)| key.clone())
            .collect()
    }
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

    /// The section a message belongs in, by its conversation's place and its current flags, or
    /// `None` when Focus leaves it out: a returned conversation, unread inbox mail, every message
    /// of a Set aside conversation that does not return by itself, and starred mail. The
    /// Screener, Trash and Spam are left out.
    fn focus_section(
        &self,
        thread: &Conversation,
        key: &MessageKey,
        mail: &Summary,
    ) -> Option<Section> {
        match self.shown_pile(thread) {
            Pile::SetAside if self.returns_at(thread).is_none() => Some(Section::Aside),
            Pile::Screener | Pile::ScreenedOut => None,
            Pile::Inbox if self.is_back(thread) => {
                // Its inbox messages stand for it, so acting on the row never touches a sent or
                // archived copy while there is one in the inbox.
                let has_inbox_mail = thread.members.iter().any(|m| {
                    m.copies().any(|(key, mail)| {
                        self.in_inbox(key) && self.edits.in_book(key, mail).is_some()
                    })
                });
                let stands = self.in_inbox(key) || !has_inbox_mail && !self.discarded(key);
                stands.then_some(Section::Back)
            }
            Pile::Inbox if !mail.read && self.in_inbox(key) => Some(Section::New),
            _ => (mail.starred && !self.discarded(key)).then_some(Section::Starred),
        }
    }

    /// Whether a copy is in its account's inbox folder.
    pub(crate) fn in_inbox(&self, key: &MessageKey) -> bool {
        self.sections
            .get(&key.account)
            .is_some_and(|g| g.inbox == key.folder)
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
            reading_new: self.reader.opened_unread,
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
        let mut queue = Vec::new();
        for t in self.book.conversations() {
            let title = self.shown_title(t);
            let searched =
                |key: &MessageKey, mail: &Summary| self.focus_search_accepts(title, key, mail);
            let back = self.is_back(t);
            badge += usize::from(back);
            let mut back_queued = false;
            for m in &t.members {
                // The copies that qualify for Focus, and the open copy, which stays listed
                // until another opens even once it no longer qualifies.
                let copies: Vec<_> = m
                    .copies()
                    .filter_map(|(key, mail)| {
                        let mail = self.edits.in_book(key, mail)?;
                        let open = inputs.reading.as_ref() == Some(key);
                        let section = self.focus_section(t, key, mail);
                        (open || section.is_some()).then_some((key, mail, open, section))
                    })
                    .collect();
                // A message counts when an unread copy qualifies, whatever the search. A
                // returned conversation counts once.
                badge += usize::from(
                    !back
                        && copies
                            .iter()
                            .any(|(_, mail, _, section)| section.is_some() && !mail.read),
                );
                // The row shows the open copy, else a copy the search accepts, unread first.
                let shown = copies
                    .iter()
                    .filter(|(key, mail, ..)| searched(key, mail))
                    .min_by_key(|(_, mail, open, _)| (!open, mail.read));
                if let Some(&(key, mail, open, section)) = shown {
                    // Reading a message does not move its row while it is open.
                    let section = match section {
                        Some(Section::Starred) | None if open && inputs.reading_new => Section::New,
                        section => section.unwrap_or(Section::New),
                    };
                    listed.push((section, t.id, key, mail));
                }
                // Power through steps through a qualifying copy the search accepts, whichever
                // copy the row shows: keeping the open copy listed is for display. One step
                // deals with a whole returned conversation, at its newest message.
                let step = copies.iter().find(|(key, mail, _, section)| {
                    section.is_some() && (back || !mail.read) && searched(key, mail)
                });
                if let Some(&(key, mail, ..)) = step.filter(|_| !back_queued) {
                    queue.push((!back, key, mail));
                    back_queued = back;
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
        listed.sort_by(|(a_section, _, a, a_mail), (b_section, _, b, b_mail)| {
            a_section
                .cmp(b_section)
                .then_with(|| newest_first((a, a_mail), (b, b_mail)))
        });
        queue.sort_by(|(a_new, a, a_mail), (b_new, b, b_mail)| {
            a_new
                .cmp(b_new)
                .then_with(|| newest_first((a, a_mail), (b, b_mail)))
        });
        let mut seen = std::collections::HashSet::new();
        FocusList {
            rows: listed
                .iter()
                .filter(|(_, thread, ..)| !inputs.grouped || seen.insert(*thread))
                .map(|(section, _, key, _)| (*section, (*key).clone()))
                .collect(),
            queue: queue.into_iter().map(|(_, key, _)| key.clone()).collect(),
            badge,
        }
    }

    /// The first `limit` rows of Focus by section: one per conversation (its newest message in
    /// its first section) when the list groups conversations, otherwise one per message.
    pub(crate) fn focus_rows(&self, limit: usize) -> Vec<ListRow<'_>> {
        self.focus()
            .rows
            .iter()
            .take(limit)
            .filter_map(|(_, key)| self.book_row(key))
            .collect()
    }

    /// A message in the book as a list row, with its pending edits.
    pub(crate) fn book_row(&self, key: &MessageKey) -> Option<ListRow<'_>> {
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
    /// unread or of a returned conversation, qualifying for Focus and accepted by the applied
    /// search.
    fn focus_step_copy(&self, key: &MessageKey) -> Option<&Summary> {
        let thread = self.book.containing(key)?;
        let (_, mail) = self.book.copy(key)?;
        let mail = self.edits.in_book(key, mail)?;
        ((!mail.read || self.is_back(thread))
            && self.focus_section(thread, key, mail).is_some()
            && self.focus_search_accepts(self.shown_title(thread), key, mail))
        .then_some(mail)
    }

    /// A queued Focus message to step to, checked by the message rather than by the copy
    /// Focus happened to queue: the queued copy while it can be stepped to, otherwise another
    /// label of the same Gmail message that can (a newer label indexed meanwhile, or a new
    /// snapshot without the queued one).
    pub(crate) fn focus_step(&self, key: &MessageKey) -> Option<(MessageKey, &Summary)> {
        if let Some(mail) = self.focus_step_copy(key) {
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
            .find_map(|(other, _)| Some((other.clone(), self.focus_step_copy(other)?)))
    }

    /// Whether an account's folders are Gmail labels on one message with one ID.
    pub(crate) fn is_gmail(&self, account: Uuid) -> bool {
        self.accounts
            .iter()
            .any(|a| a.id == account && a.provider == mail_core::Provider::Gmail)
    }

    /// Unread Focus mail and returned conversations regardless of search filters, for the
    /// sidebar count.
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
                    .is_some_and(|mail| self.focus_section(thread, key, mail).is_some())
            })
        })
    }
}

#[cfg(test)]
mod tests;
