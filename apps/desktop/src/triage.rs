//! Power through new: open each unread All inboxes conversation in turn and decide on it.
use crate::{
    i18n::Label,
    state::{Action, Screen, State},
};
use mail_core::{Change, Summary};
use mail_engine::threads::{MessageKey, Pile, ThreadEdit};

/// The unread rows captured when the session started, so arriving mail cannot reorder it.
pub struct Triage {
    pub queue: Vec<(MessageKey, Summary)>,
    pub position: usize,
}

impl Triage {
    pub fn finished(&self) -> bool {
        self.position >= self.queue.len()
    }
    pub(crate) fn current(&self) -> Option<&(MessageKey, Summary)> {
        self.queue.get(self.position)
    }
}

/// What to do with the open message before moving on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    /// Mark it read.
    Next,
    /// Leave it unread.
    Skip,
    File(Pile),
}

impl State {
    pub fn has_unread_inbox(&self) -> bool {
        self.inbox_messages(false).any(|(_, m, _, _)| !m.read)
    }

    /// Keep older unread replies eligible even when a collapsed conversation starts with read mail.
    pub fn unread_inbox(&self) -> Vec<(MessageKey, Summary)> {
        self.inbox_messages(false)
            .filter(|(_, m, _, _)| !m.read)
            .map(|(_, m, _, key)| (key, m.clone()))
            .collect()
    }

    pub fn start_triage(&mut self) {
        let queue = self.unread_inbox();
        if queue.is_empty() || self.busy.is_some() {
            return;
        }
        self.screen = Screen::Mail;
        self.show_folders = false;
        self.message_menu = None;
        self.triage = Some(Triage { queue, position: 0 });
        self.open_triage();
    }

    pub fn stop_triage(&mut self) {
        self.triage = None;
    }

    /// Open the current entry, passing over conversations that have left the inbox meanwhile.
    fn open_triage(&mut self) {
        let Some(triage) = &mut self.triage else {
            return;
        };
        while let Some((key, _)) = triage.current() {
            if self
                .book
                .containing(key)
                .is_none_or(|t| t.pile == Pile::Inbox)
            {
                break;
            }
            triage.position += 1;
        }
        match triage.current().cloned() {
            Some((key, mail)) => self.open_mail_at(key, mail),
            None => {
                self.selected = None;
                self.selected_key = None;
            }
        }
    }

    fn advance_triage(&mut self) {
        if let Some(triage) = &mut self.triage {
            triage.position += 1;
        }
        self.open_triage();
    }

    pub(crate) fn removed_from_triage(&mut self, key: &MessageKey) {
        let Some(triage) = self.triage.as_mut() else {
            return;
        };
        if triage.current().is_some_and(|(current, _)| current == key) {
            self.advance_triage();
        } else if let Some(offset) = triage.queue[triage.position..]
            .iter()
            .position(|(next, _)| next == key)
        {
            triage.queue.remove(triage.position + offset);
        }
    }

    pub fn triage(&mut self, step: Step) {
        if self.busy.is_some() {
            return;
        }
        let Some((key, original)) = self.triage.as_ref().and_then(|t| t.current()).cloned() else {
            return;
        };
        let open = self
            .selected
            .as_ref()
            .filter(|_| self.selected_key.as_ref() == Some(&key))
            .map(|(mail, _)| mail.read);
        let read = match step {
            Step::Next if open != Some(true) => Some(true),
            // Opening may have marked it read. Skipping keeps it new.
            Step::Skip if !original.read && open == Some(true) => Some(false),
            _ => None,
        };
        let thread = match step {
            Step::File(pile) => self.thread_for(&key).map(|t| (t.id, pile)),
            _ => None,
        };
        if read.is_none() && thread.is_none() {
            self.advance_triage();
            return;
        }
        let target = key.clone();
        self.run(
            Label::Working,
            move |e| {
                if let Some(read) = read {
                    e.change(
                        target.account,
                        &target.folder,
                        &target.id,
                        Change::Read(read),
                    )?;
                }
                if let Some((id, pile)) = thread {
                    e.edit_conversation(id, ThreadEdit::File(pile))?;
                }
                e.conversations()
            },
            move |s, book| {
                if let Some(read) = read {
                    s.apply_message_change(&key, &Action::Read(read));
                }
                s.book_request = s.book_request.wrapping_add(1);
                s.book = book;
                s.advance_triage();
            },
        );
    }

    /// Single-key triage while the reader or its controls have focus.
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
                "l" => Step::File(Pile::ReplyLater),
                "a" => Step::File(Pile::SetAside),
                _ => return false,
            },
            _ => return false,
        };
        self.triage(step);
        true
    }
}
