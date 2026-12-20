//! Speculative mailbox edits live above the last confirmed pages. Dropping a failed
//! edit exposes the current server state, including any intervening refresh.
use crate::{
    selection::ListRow,
    state::{Action, State},
};
use mail_core::{FolderRole, Result, Summary, Uuid};
use mail_engine::{
    Engine,
    comeback::Comeback,
    tags::{Tag, TagTarget},
    threads::{MessageKey, Pile},
};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc,
};

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(crate) struct MailEdits {
    writer: Option<mpsc::Sender<Job>>,
    next: u64,
    messages: HashMap<MessageKey, PendingMessage>,
    /// Pending changes that reach a Gmail message under every label, by account and Gmail
    /// ID, so they apply to whichever label copies a loaded book holds.
    labels: HashMap<(Uuid, String), PendingMessage>,
    arrivals: Vec<Arrival>,
    refresh: HashSet<(Uuid, String)>,
    choices: Vec<(u64, Choice)>,
    /// Changes whenever the projection of pending edits does; see [`MailEdits::revision`].
    revision: u64,
}

struct PendingMessage {
    base: Summary,
    visible: Option<Summary>,
    actions: Vec<(u64, Action)>,
}
impl PendingMessage {
    fn new(base: Summary) -> Self {
        Self {
            base,
            visible: None,
            actions: Vec::new(),
        }
    }
    fn push(&mut self, ticket: u64, action: &Action) {
        self.actions.push((ticket, action.clone()));
        self.project();
    }
    fn project(&mut self) {
        let mut row = self.base.clone();
        let visible = self
            .actions
            .iter()
            .all(|(_, action)| action.update_row(&mut row));
        self.visible = visible.then_some(row);
    }
    /// Ends a pending action; whether the message still has any.
    fn finish(&mut self, ticket: u64, action: &Action, success: bool) -> bool {
        let count = self.actions.len();
        self.actions.retain(|(n, _)| *n != ticket);
        if count != self.actions.len() {
            if success {
                action.update_row(&mut self.base);
            }
            self.project();
        }
        !self.actions.is_empty()
    }
}
struct Arrival {
    ticket: u64,
    key: MessageKey,
    mail: Summary,
    confirmed: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Choice {
    /// File, and return to the inbox at a time in Unix milliseconds if there is one.
    Pile(Uuid, Pile, Option<i64>),
    Rename(Uuid, String),
    Tag(TagTarget, Uuid, bool),
}

impl Choice {
    /// Where this files the conversation `thread`, and when it returns.
    fn place(&self, thread: Uuid) -> Option<(Pile, Comeback)> {
        match self {
            Self::Pile(id, pile, until) if *id == thread => {
                Some((*pile, until.map_or(Comeback::None, Comeback::At)))
            }
            _ => None,
        }
    }
}

impl MailEdits {
    fn ticket(&mut self) -> u64 {
        self.changed();
        self.next = self.next.wrapping_add(1);
        self.next
    }
    fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    /// Changes whenever a pending edit is staged or finished, so views that project edits
    /// (Focus) can be cached.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
    pub fn visible<'a>(&'a self, key: &MessageKey, original: &'a Summary) -> Option<&'a Summary> {
        self.messages
            .get(key)
            .map_or(Some(original), |m| m.visible.as_ref())
    }
    /// A copy as the conversation book shows it: like [`MailEdits::visible`], with the
    /// pending changes made through any label of the same Gmail message. Gmail labels show
    /// one message with one summary, and the changes only a copy's own label takes (Archive,
    /// Move) remove that copy, so the message's projection stands for every copy left.
    pub(crate) fn in_book<'a>(
        &'a self,
        key: &MessageKey,
        original: &'a Summary,
    ) -> Option<&'a Summary> {
        if self.removing(key) {
            return None;
        }
        match self.labels.get(&(key.account, key.id.clone())) {
            Some(message) => message.visible.as_ref(),
            None => self.visible(key, original),
        }
    }
    pub(crate) fn removing(&self, key: &MessageKey) -> bool {
        self.messages.get(key).is_some_and(|p| p.visible.is_none())
    }
    pub fn is_arrival(&self, key: &MessageKey) -> bool {
        key.id.starts_with("pending-") && self.arrivals.iter().any(|a| a.key == *key)
    }
    /// Whether the provider has yet to accept a move, so where its message shows is open.
    pub(crate) fn moving(&self) -> bool {
        self.arrivals.iter().any(|a| !a.confirmed)
    }
    pub fn refreshed(&mut self, account: Uuid, folder: &str) {
        self.arrivals
            .retain(|a| !(a.confirmed && a.key.account == account && a.key.folder == folder));
    }
}

impl State {
    /// Mailbox writes run in click order without taking the application's busy lock.
    pub(crate) fn write_mail<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&mut Engine) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut State, Result<T>) + Send + 'static,
    ) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let writer = self.edits.writer.get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel::<Job>();
            std::thread::spawn(move || {
                for job in rx {
                    job();
                }
            });
            tx
        });
        let job: Job = Box::new(move || {
            let result = Engine::open().and_then(|mut e| work(&mut e));
            handle.update(move |s, _| done(s, result));
        });
        if let Err(failed) = writer.send(job) {
            self.edits.writer = None;
            std::thread::spawn(failed.0);
        }
    }

    fn known_mail(&self, key: &MessageKey) -> Option<&Summary> {
        if self.selected_key.as_ref() == Some(key)
            && let Some((mail, _)) = &self.selected
        {
            return Some(mail);
        }
        let inbox = self
            .sections
            .get(&key.account)
            .filter(|s| s.inbox == key.folder)
            .map(|s| &s.page);
        let collection = self
            .collection
            .accounts
            .get(&key.account)
            .filter(|g| g.folder == key.folder)
            .map(|g| &g.page);
        let page = (!self.unified && self.active == Some(key.account) && self.folder == key.folder)
            .then_some(&self.page);
        [page, inbox, collection]
            .into_iter()
            .flatten()
            .find_map(|p| p.messages.iter().find(|m| m.id == key.id))
            .or_else(|| self.book.copy(key).map(|(_, mail)| mail))
    }

    pub(crate) fn stage_message(&mut self, key: &MessageKey, action: &Action) -> u64 {
        let ticket = self.edits.ticket();
        let destination = match action {
            Action::Move(folder) => Some(folder.clone()),
            Action::Archive | Action::Trash => {
                let role = if *action == Action::Trash {
                    FolderRole::Trash
                } else {
                    FolderRole::Archive
                };
                let folders = self.account_folders(key.account);
                folders
                    .iter()
                    .find(|f| f.effective_role() == role)
                    .or_else(|| {
                        (role == FolderRole::Archive)
                            .then(|| {
                                folders
                                    .iter()
                                    .find(|f| f.effective_role() == FolderRole::AllMail)
                            })
                            .flatten()
                    })
                    .map(|f| f.id.clone())
            }
            _ => None,
        };
        if !self.edits.messages.contains_key(key)
            && let Some(mail) = self.known_mail(key).cloned()
        {
            self.edits
                .messages
                .insert(key.clone(), PendingMessage::new(mail));
        }
        if let Some(m) = self.edits.messages.get_mut(key) {
            if let Some(folder) = destination.filter(|f| *f != key.folder) {
                let mut mail = m.visible.as_ref().unwrap_or(&m.base).clone();
                // Providers can assign a different ID in the destination (including IMAP UIDs).
                mail.id = format!("pending-{}", Uuid::new_v4());
                self.edits.arrivals.push(Arrival {
                    ticket,
                    key: MessageKey {
                        account: key.account,
                        folder,
                        id: mail.id.clone(),
                    },
                    mail,
                    confirmed: false,
                });
            }
            m.push(ticket, action);
        }
        // Gmail labels share the message's flags and its Trash, but not a move.
        if action.reaches_every_label()
            && self.is_gmail(key.account)
            && let Some(mail) = self.known_mail(key).cloned()
        {
            self.edits
                .labels
                .entry((key.account, key.id.clone()))
                .or_insert_with(|| PendingMessage::new(mail))
                .push(ticket, action);
        }
        ticket
    }

    pub(crate) fn finish_message(
        &mut self,
        ticket: u64,
        key: &MessageKey,
        action: &Action,
        success: bool,
    ) {
        self.edits.changed();
        // The action is pending on its copy and, for Gmail, on the message under every label.
        if let Some(m) = self.edits.messages.get_mut(key)
            && !m.finish(ticket, action, success)
        {
            self.edits.messages.remove(key);
        }
        let message = (key.account, key.id.clone());
        if let Some(m) = self.edits.labels.get_mut(&message)
            && !m.finish(ticket, action, success)
        {
            self.edits.labels.remove(&message);
        }
        if !success {
            self.edits.arrivals.retain(|a| a.ticket != ticket);
            return;
        }
        self.apply_message_change(key, action);
        // Reject older source-folder snapshots that may have started before this edit.
        if self.active == Some(key.account) && self.folder == key.folder && !self.unified {
            self.revision = self.revision.wrapping_add(1);
            if self.page_loading.take().is_some() {
                self.edits.refresh.insert((key.account, key.folder.clone()));
            }
        }
        if let Some(a) = self.edits.arrivals.iter_mut().find(|a| a.ticket == ticket) {
            a.confirmed = true;
            self.edits
                .refresh
                .insert((a.key.account, a.key.folder.clone()));
        }
    }

    pub(crate) fn reader_leaving(&self) -> bool {
        self.selected_key.as_ref().is_some_and(|key| {
            self.edits.removing(key)
                || self.unified
                    && self.tags.mail.is_none()
                    && self.thread_for(key).is_some_and(|t| {
                        self.edits
                            .choices
                            .iter()
                            .rev()
                            .any(|(_, c)| c.place(t.id).is_some())
                            && !self.keeps_in_view(t)
                    })
        })
    }

    pub(crate) fn refresh_after_edits(&mut self) {
        // A moved message Focus keeps may need its destination scanned for its new ID.
        if !self.edits.refresh.is_empty() {
            self.downloads.wake();
        }
        self.reload_book();
        // Ask the destination for its real message IDs; never send a source UID there.
        let mut folder = false;
        let mut collection = false;
        for (account, destination) in std::mem::take(&mut self.edits.refresh) {
            if self
                .sections
                .get(&account)
                .is_some_and(|g| g.inbox == destination)
            {
                self.load_inbox(account, false);
            }
            folder |= !self.unified
                && self.collection.role.is_none()
                && self.active == Some(account)
                && self.folder == destination;
            collection |= self
                .collection
                .accounts
                .get(&account)
                .is_some_and(|g| g.folder == destination);
        }
        // Keep only recent previews for folders the user never visits. Opening an older
        // destination always fetches the provider's page using its real identifiers.
        if self.edits.arrivals.len() > mail_core::PAGE_SIZE * 8 {
            let mut retained = 0;
            self.edits.arrivals.reverse();
            self.edits.arrivals.retain(|a| {
                if !a.confirmed {
                    return true;
                }
                retained += 1;
                retained <= mail_core::PAGE_SIZE * 8
            });
            self.edits.arrivals.reverse();
        }
        if folder {
            self.load_page(false);
        }
        if collection {
            self.load_collection(false, false);
        }
    }

    pub(crate) fn destination_rows<'a>(&'a self, rows: &mut Vec<ListRow<'a>>) {
        let mut added = false;
        for a in &self.edits.arrivals {
            let account = a.key.account;
            let folder = &a.key.folder;
            let in_view = if self.collection.role.is_some() {
                self.collection
                    .accounts
                    .get(&account)
                    .is_some_and(|g| g.folder == *folder)
            } else if self.unified {
                self.tags.mail.is_none()
                    && self.pile == Pile::Inbox
                    && !self.in_focus()
                    && self
                        .sections
                        .get(&account)
                        .is_some_and(|g| g.inbox == *folder)
            } else {
                self.active == Some(account) && self.folder == *folder
            };
            let Some(owner) = self.accounts.iter().find(|o| o.id == account) else {
                continue;
            };
            if !in_view
                || !self.filters.applied.accepts_account(&owner.email)
                || !self
                    .filters
                    .applied
                    .matches_saved(&a.mail, &a.mail.subject, "")
            {
                continue;
            }
            if a.mail.internet_id.is_some()
                && rows
                    .iter()
                    .any(|r| r.key.account == account && r.mail.internet_id == a.mail.internet_id)
            {
                continue;
            }
            rows.push(ListRow {
                key: a.key.clone(),
                mail: &a.mail,
                date: a.mail.timestamp_ms(),
                address: self.unified.then_some(owner.email.as_str()),
            });
            added = true;
        }
        if added {
            // Returned conversations stay above the others in Inboxes.
            let back = |row: &ListRow<'_>| {
                self.inbox_view_open() && self.thread_for(&row.key).is_some_and(|t| self.is_back(t))
            };
            rows.sort_by_key(|row| (!back(row), std::cmp::Reverse(row.date)));
        }
    }
}

#[cfg(test)]
mod tests;

mod choices;
