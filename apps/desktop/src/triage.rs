//! Power through: open each returned conversation and unread message of Focus (or the unread ones
//! of Inboxes) in turn and decide on it: archive, delete, move, file for later, or go on.
use crate::{
    mail_edits::Choice,
    state::{Action, Screen, State},
};
use mail_core::Summary;
use mail_engine::threads::{MessageKey, Pile};

/// The messages captured when the session started, so arriving mail cannot reorder it.
/// Each is checked again against the open list before it opens.
pub struct Triage {
    pub queue: Vec<MessageKey>,
    pub position: usize,
    /// The current message has not opened yet, because other work held the app when it came
    /// up. Steps wait until it opens, so a step never acts on a message the reader does not show.
    pub waiting: bool,
}

impl Triage {
    pub fn new(queue: Vec<MessageKey>) -> Self {
        Self {
            queue,
            position: 0,
            waiting: false,
        }
    }
    pub fn finished(&self) -> bool {
        self.position >= self.queue.len()
    }
    pub(crate) fn current(&self) -> Option<&MessageKey> {
        self.queue.get(self.position)
    }
}

/// What to do with the open message before moving on.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Step {
    /// Mark it read. A returned conversation is done.
    Next,
    /// Leave it as it was, for the next session.
    Skip,
    /// File it, and return it to the inbox at a time in Unix milliseconds if there is one.
    File(Pile, Option<i64>),
    /// Archive, delete or move it.
    Remove(Action),
}

impl State {
    /// The messages Power through would step through from the open list, in its order. Empty
    /// outside Focus and Inboxes. Inboxes lists messages rather than conversations here, so older
    /// unread replies count even when a conversation starts with read mail.
    pub fn power_through_queue(&self) -> Vec<MessageKey> {
        if !self.inbox_view_open() {
            Vec::new()
        } else if self.in_focus() {
            self.focus().queue.clone()
        } else {
            self.inbox_messages(false)
                .filter(|(_, m, _, _)| !m.read)
                .map(|(.., key)| key)
                .collect()
        }
    }

    /// How many messages Power through would step through, without building the queue.
    pub fn power_through_count(&self) -> usize {
        if !self.inbox_view_open() {
            0
        } else if self.in_focus() {
            self.focus().queue.len()
        } else {
            self.inbox_messages(false)
                .filter(|(_, m, ..)| !m.read)
                .count()
        }
    }

    /// A queued message as the open list shows it now, if it still waits there, with the
    /// key to open it under: in Focus another label of a Gmail message can stand in for the
    /// queued one.
    fn still_queued(&self, key: &MessageKey) -> Option<(MessageKey, Summary)> {
        if !self.inbox_view_open() {
            None
        } else if self.in_focus() {
            self.focus_step(key).map(|(key, mail)| (key, mail.clone()))
        } else {
            self.inbox_messages(false)
                .find(|(.., k)| k == key)
                .and_then(|(_, m, ..)| (!m.read).then(|| (key.clone(), m.clone())))
        }
    }

    /// Starts Power through on the open list. The message that was open closes; while other
    /// work holds the app, the first queued message opens when that work finishes.
    pub fn start_triage(&mut self) {
        let queue = self.power_through_queue();
        if queue.is_empty() {
            return;
        }
        self.selection.clear();
        self.clear_reader();
        self.screen = Screen::Mail;
        self.show_folders = false;
        self.message_menu = None;
        self.triage = Some(Triage::new(queue));
        self.open_triage();
    }

    /// Opens the current Power through message if a busy moment kept it from opening.
    pub(crate) fn resume_triage(&mut self) {
        if self.triage.as_ref().is_some_and(|t| t.waiting) {
            self.open_triage();
        }
    }

    pub fn stop_triage(&mut self) {
        self.triage = None;
    }

    /// Opens the current entry as the list shows it now, passing over messages that were read,
    /// dealt with, filed or removed meanwhile. While other work holds the app the entry waits.
    fn open_triage(&mut self) {
        let busy = self.busy.is_some();
        if let Some(triage) = &mut self.triage {
            triage.waiting = busy;
        }
        if busy {
            return;
        }
        loop {
            let Some(key) = self.triage.as_ref().and_then(Triage::current).cloned() else {
                self.clear_reader();
                return;
            };
            if let Some((key, mail)) = self.still_queued(&key) {
                if let Some(triage) = &mut self.triage {
                    triage.queue[triage.position] = key.clone();
                }
                self.open_mail_at(key, mail);
                return;
            }
            if let Some(triage) = &mut self.triage {
                triage.position += 1;
            }
        }
    }

    fn advance_triage(&mut self) {
        if let Some(triage) = &mut self.triage {
            triage.position += 1;
        }
        self.open_triage();
    }

    /// A message left its folder (moved, archived or deleted): the session moves on when it
    /// was the current one. Later entries stay queued and are checked when they come up, so a
    /// Gmail message still unread under another label is not dropped.
    pub(crate) fn removed_from_triage(&mut self, key: &MessageKey) {
        if self.triage.as_ref().and_then(Triage::current) == Some(key) {
            self.advance_triage();
        }
    }

    pub fn triage(&mut self, step: Step) {
        if self.busy.is_some() || self.triage.as_ref().is_none_or(|t| t.waiting) {
            return;
        }
        let Some(key) = self.triage.as_ref().and_then(|t| t.current()).cloned() else {
            return;
        };
        // The message the reader shows (loaded, or still opening), if it is the current one.
        // A selection summary takes the reader's place.
        let shown = self
            .selected
            .as_ref()
            .map(|(mail, _)| mail)
            .or(self.reader.opening.as_ref())
            .filter(|_| self.selected_key.as_ref() == Some(&key) && !self.selecting());
        let open = shown.map(|mail| mail.read);
        let (thread, back) = self
            .thread_for(&key)
            .map_or((None, false), |t| (Some(t.id), self.is_back(t)));
        let read = match step {
            Step::Next if open != Some(true) => Some(true),
            // Opening may have marked it read. Skipping keeps it new: it was unread when it
            // opened, unless it is queued because it returned.
            Step::Skip if open == Some(true) && !back => Some(false),
            _ => None,
        };
        let choice = thread.and_then(|id| match step {
            Step::File(pile, until) => Some(Choice::Pile(id, pile, until)),
            Step::Next if back => Some(Choice::Pile(id, Pile::Inbox, None)),
            _ => None,
        });
        let removal = match step {
            Step::Remove(action) => Some(action),
            _ => None,
        };
        if read.is_none() && choice.is_none() && removal.is_none() {
            self.advance_triage();
            return;
        }
        if shown.is_none() {
            // Never change a message the reader does not show (its request failed, or
            // something else closed it): open it again instead.
            self.open_triage();
            return;
        }
        if let Some(action) = removal {
            // Goes on by itself once the message leaves, so a declined or pointless change
            // (asking before a permanent deletion, archiving an archived message) stays here.
            self.change_at(key, action);
            return;
        }
        if let Some(read) = read {
            self.change_at(key, Action::Read(read));
        }
        if let Some(choice) = choice {
            self.save_choice(choice);
        }
        self.advance_triage();
    }

    /// Whether Power through is at this message.
    pub fn stepping_at(&self, key: &MessageKey) -> bool {
        self.triage.as_ref().and_then(Triage::current) == Some(key)
    }

    /// Archives, deletes or moves the message the reader shows, going on to the next one during
    /// Power through.
    pub fn remove_open_message(&mut self, action: Action) {
        match self.selected_key.clone() {
            Some(key) if self.stepping_at(&key) => self.triage(Step::Remove(action)),
            Some(_) => self.change(action),
            None => {}
        }
    }

    /// Asks which folder the open message moves to.
    pub fn open_move(&mut self) {
        self.folder_filter = Default::default();
        self.screen = Screen::Move;
    }

    /// Single-key steps while the reader or its controls have focus.
    pub fn triage_key(&mut self, event: &rune::KeyEvent) -> bool {
        use rune::Key;
        let drafting = self
            .draft_window
            .is_some_and(|w| w.size != crate::state::ComposeSize::Minimized);
        if self.triage.is_none() || self.busy.is_some() || event.mods.cmd || drafting {
            return false;
        }
        if self.triage.as_ref().is_some_and(Triage::finished) {
            return match event.key {
                Key::Escape => {
                    self.stop_triage();
                    true
                }
                _ => false,
            };
        }
        let step = match &event.key {
            Key::Escape => {
                self.stop_triage();
                return true;
            }
            Key::Right => Step::Next,
            Key::Text(t) => match t.to_lowercase().as_str() {
                "j" => Step::Next,
                "s" => Step::Skip,
                "e" => Step::Remove(Action::Archive),
                "d" | "#" => Step::Remove(Action::Trash),
                "m" => {
                    self.open_move();
                    return true;
                }
                "l" => {
                    self.file_open_message(Pile::ReplyLater);
                    return true;
                }
                "a" => {
                    self.file_open_message(Pile::SetAside);
                    return true;
                }
                _ => return false,
            },
            Key::Delete | Key::Backspace => Step::Remove(Action::Trash),
            _ => return false,
        };
        self.triage(step);
        true
    }
}
