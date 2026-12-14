//! Focus: the cross-account view Better Mail opens on. It lists what still needs attention
//! (unread inbox mail, Set aside conversations and starred mail) and empties toward inbox zero.
//!
//! Focus is a variant of the unified inbox view ([`InboxView`]): it refreshes the same inbox
//! sections and reads its rows from the conversation book, whose mailbox snapshot includes the
//! starred and unread inbox mail of pages that are not loaded.
use crate::state::State;
use mail_core::{FolderRole, Summary};
use mail_engine::threads::{Conversation, Member, MessageKey, Pile};

/// Which messages the cross-account inbox view (`unified` with [`Pile::Inbox`]) lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InboxView {
    /// Unread inbox mail, Set aside conversations and starred mail. The app opens here.
    #[default]
    Focus,
    /// Every inbox message, newest first.
    Inboxes,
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

    /// Every Focus message after search filters, newest first, each with the projection of
    /// pending edits. The open message stays listed until another opens, even once it no
    /// longer qualifies.
    pub(crate) fn focus_members(&self) -> Vec<(&Member, &Summary)> {
        let q = &self.filters.applied;
        let mut members: Vec<_> = self
            .book
            .conversations()
            .flat_map(|t| {
                t.members.iter().filter_map(move |m| {
                    let account = self.accounts.iter().find(|a| a.id == m.key.account)?;
                    let mail = self.edits.visible(&m.key, &m.mail)?;
                    (q.accepts_account(&account.email)
                        && q.matches_saved(mail, self.shown_title(t), "")
                        && (self.belongs_in_focus(t, &m.key, mail)
                            || (self.selected.is_some()
                                && self.selected_key.as_ref() == Some(&m.key))))
                    .then_some((m, mail))
                })
            })
            .collect();
        members.sort_by(|(a, _), (b, _)| {
            b.mail
                .timestamp_ms()
                .cmp(&a.mail.timestamp_ms())
                .then_with(|| a.key.account.cmp(&b.key.account))
                .then_with(|| a.key.folder.cmp(&b.key.folder))
                .then_with(|| a.key.id.cmp(&b.key.id))
        });
        members
    }

    /// Rows of Focus: one per conversation (its newest Focus message) when the list groups
    /// conversations, otherwise one per message.
    pub fn focus_rows(&self) -> Vec<&Member> {
        let mut seen = std::collections::HashSet::new();
        self.focus_members()
            .into_iter()
            .filter(|(m, _)| {
                !self.preferences.group_by_conversation
                    || self.thread_for(&m.key).is_none_or(|t| seen.insert(t.id))
            })
            .map(|(m, _)| m)
            .collect()
    }

    /// Unread messages Focus lists, for its sidebar count.
    pub fn focus_unread(&self) -> usize {
        self.book
            .conversations()
            .flat_map(|t| t.members.iter().map(move |m| (t, m)))
            .filter(|(t, m)| {
                self.edits
                    .visible(&m.key, &m.mail)
                    .is_some_and(|mail| !mail.read && self.belongs_in_focus(t, &m.key, mail))
            })
            .count()
    }

    /// Whether the open unified view still lists a conversation in the pile it is shown in.
    pub(crate) fn keeps_in_view(&self, thread: &Conversation) -> bool {
        if !self.in_focus() {
            return self.shown_pile(thread) == self.pile;
        }
        thread.members.iter().any(|m| {
            self.edits
                .visible(&m.key, &m.mail)
                .is_some_and(|mail| self.belongs_in_focus(thread, &m.key, mail))
        })
    }
}

#[cfg(test)]
mod tests;
