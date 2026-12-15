//! Speculative mailbox edits live above the last confirmed pages. Dropping a failed
//! edit exposes the current server state, including any intervening refresh.
use crate::{
    selection::ListRow,
    state::{Action, State},
};
use mail_core::{FolderRole, Result, Summary, Uuid};
use mail_engine::{
    Engine,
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
    arrivals: Vec<Arrival>,
    refresh: HashSet<(Uuid, String)>,
    choices: Vec<(u64, Choice)>,
    /// Changes whenever the projection of pending edits does; see [`MailEdits::revision`].
    revision: u64,
}

struct PendingMessage {
    base: Summary,
    /// The copy as its own pending actions leave it, as folder pages show it.
    visible: Option<Summary>,
    /// The copy as every pending action leaves it, including those made through another
    /// label of the same Gmail message, as the conversation book shows it.
    in_book: Option<Summary>,
    /// Pending actions in click order, each marked whether it was made on this copy.
    actions: Vec<(u64, Action, bool)>,
}
impl PendingMessage {
    fn project(&mut self) {
        let apply = |own_only: bool| {
            let mut row = self.base.clone();
            self.actions
                .iter()
                .filter(|(.., own)| *own || !own_only)
                .all(|(_, action, _)| action.update_row(&mut row))
                .then_some(row)
        };
        self.visible = apply(true);
        self.in_book = apply(false);
    }
}
struct Arrival {
    ticket: u64,
    key: MessageKey,
    mail: Summary,
    confirmed: bool,
}
#[derive(Clone, PartialEq)]
pub(crate) enum Choice {
    Pile(Uuid, Pile),
    Rename(Uuid, String),
    Tag(TagTarget, Uuid, bool),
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
    /// A copy as the conversation book shows it: like [`MailEdits::visible`], but with the
    /// pending changes made through another label of the same Gmail message.
    pub(crate) fn in_book<'a>(
        &'a self,
        key: &MessageKey,
        original: &'a Summary,
    ) -> Option<&'a Summary> {
        self.messages
            .get(key)
            .map_or(Some(original), |m| m.in_book.as_ref())
    }
    pub(crate) fn removing(&self, key: &MessageKey) -> bool {
        self.messages.get(key).is_some_and(|p| p.visible.is_none())
    }
    pub fn is_arrival(&self, key: &MessageKey) -> bool {
        key.id.starts_with("pending-") && self.arrivals.iter().any(|a| a.key == *key)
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
        self.track_message(key);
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
            m.actions.push((ticket, action.clone(), true));
            m.project();
        }
        // Gmail labels share the message's flags and its Trash, but not a move.
        if action.reaches_every_label() {
            for label in self.other_labels(key) {
                self.track_message(&label);
                if let Some(m) = self.edits.messages.get_mut(&label) {
                    m.actions.push((ticket, action.clone(), false));
                    m.project();
                }
            }
        }
        ticket
    }

    /// Starts projecting pending edits over a copy's last confirmed state.
    fn track_message(&mut self, key: &MessageKey) {
        if !self.edits.messages.contains_key(key)
            && let Some(mail) = self.known_mail(key).cloned()
        {
            self.edits.messages.insert(
                key.clone(),
                PendingMessage {
                    base: mail,
                    visible: None,
                    in_book: None,
                    actions: Vec::new(),
                },
            );
        }
    }

    pub(crate) fn finish_message(
        &mut self,
        ticket: u64,
        key: &MessageKey,
        action: &Action,
        success: bool,
    ) {
        self.edits.changed();
        // The action is pending on its copy and, through Gmail labels, on others.
        self.edits.messages.retain(|_, m| {
            let count = m.actions.len();
            m.actions.retain(|(n, ..)| *n != ticket);
            if count == m.actions.len() {
                return true;
            }
            if success {
                action.update_row(&mut m.base);
            }
            m.project();
            !m.actions.is_empty()
        });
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
                            .any(|(_, c)| matches!(c,Choice::Pile(id,_) if *id==t.id))
                            && !self.keeps_in_view(t)
                    })
        })
    }

    pub(crate) fn refresh_after_edits(&mut self) {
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
            rows.sort_by_key(|row| std::cmp::Reverse(row.date));
        }
    }
}

#[cfg(test)]
mod tests;

mod choices;
