mod delivery;
use crate::{forms::Composer, i18n::Label, state::State};
pub use delivery::PendingSend;
use mail_core::{Draft, Letter, MailError, ReplyMode, Result, Uuid};
use mail_engine::Engine;
use mail_engine::threads::MessageKey;
use std::{
    sync::{Arc, Mutex},
    thread::JoinHandle,
};

#[derive(Default, Clone)]
pub struct DraftWriter(Arc<Mutex<Option<JoinHandle<Result<()>>>>>);
impl DraftWriter {
    pub fn finish(&self) -> Result<()> {
        let mut job = self.0.lock().unwrap_or_else(|e| e.into_inner());
        finish_write(job.take())
    }
    fn running(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|job| !job.is_finished())
    }
    fn submit(&self, work: impl FnOnce() -> Result<()> + Send + 'static) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::thread::spawn(work));
    }
}
fn finish_write(writer: Option<JoinHandle<Result<()>>>) -> Result<()> {
    if let Some(writer) = writer {
        writer
            .join()
            .map_err(|_| MailError::Invalid("Draft writer stopped.".into()))??;
    }
    Ok(())
}
impl State {
    pub fn autosave(&mut self) -> bool {
        if self.busy.is_some() || self.draft_write.running() {
            return false;
        }
        let failed = if let Err(e) = self.draft_write.finish() {
            self.notice = e.to_string();
            self.dirty = true;
            true
        } else {
            false
        };
        let Some(w) = self.draft_window else {
            return failed;
        };
        if !self.dirty {
            return failed;
        }
        let draft = self.composer.draft();
        self.dirty = false;
        self.draft_write
            .submit(move || Engine::open()?.update_draft(w.account, w.id, &draft));
        failed
    }
    pub fn flush_draft(&mut self) {
        self.cancel_send_on_close();
        let last = self.draft_write.finish();
        if let Some(w) = self.draft_window
            && (self.dirty || last.is_err())
        {
            if let Err(err) =
                Engine::open().and_then(|e| e.update_draft(w.account, w.id, &self.composer.draft()))
            {
                eprintln!("{err}");
            } else {
                self.dirty = false;
            }
        }
    }
    pub fn new_draft_sender(&self) -> Option<Uuid> {
        let default = self
            .preferences
            .default_sender
            .as_deref()
            .and_then(|id| Uuid::parse_str(id).ok());
        [default, self.active]
            .into_iter()
            .flatten()
            .find(|id| self.accounts.iter().any(|a| a.id == *id))
            .or_else(|| self.accounts.first().map(|a| a.id))
    }

    pub fn reply_modes(&self) -> [ReplyMode; 3] {
        if self.preferences.reply_all_by_default {
            [ReplyMode::All, ReplyMode::Reply, ReplyMode::Forward]
        } else {
            [ReplyMode::Reply, ReplyMode::All, ReplyMode::Forward]
        }
    }

    pub fn respond_to(&mut self, key: MessageKey, mode: ReplyMode) {
        let Some(account) = self.accounts.iter().find(|a| a.id == key.account) else {
            return;
        };
        let sender = account.email.clone();
        let quote = self.preferences.quote_replies;
        let response = move |letter: &Letter| letter.response_with_quote(mode, &sender, quote);
        let id = key.account;
        if self.selected_key.as_ref() == Some(&key)
            && !(matches!(mode, ReplyMode::Forward)
                && self
                    .reader
                    .disk_sizes
                    .as_ref()
                    .is_some_and(|s| !s.is_empty()))
            && let Some((_, letter)) = &self.selected
        {
            self.compose_from(id, response(letter));
        } else {
            // A secondary action can target an unopened row in a different account.
            self.run(
                Label::Working,
                move |engine| Ok(response(&engine.letter(id, &key.folder, &key.id)?.value)),
                move |s, draft| s.compose_from(id, draft),
            );
        }
    }
    fn account_signature(&self, account: Uuid) -> &str {
        self.preferences
            .signatures
            .get(&account.to_string())
            .map_or("", String::as_str)
    }

    pub fn with_signature(&self, account: Uuid, mut draft: Draft) -> Draft {
        draft.initialize_signature(self.account_signature(account));
        draft
    }

    pub fn select_sender(&mut self, to: Uuid) {
        if self.pending_send.is_some() {
            return;
        }
        let Some(w) = self.draft_window else { return };
        self.choose_sender = false;
        if w.account == to {
            return;
        }
        let mut draft = self.composer.draft();
        let selection = draft
            .change_signature(self.account_signature(to))
            .map(|old| {
                let body = &self.composer.body;
                let replacement_len = draft.body.len() - (body.text.len() - old.len());
                let remap = |pos| {
                    if pos <= old.start {
                        pos
                    } else if pos < old.end {
                        old.start
                    } else {
                        pos - old.len() + replacement_len
                    }
                };
                (remap(body.anchor), remap(body.focus))
            });
        let finish = move |s: &mut Self, draft: Draft| {
            if let Some(open) = &mut s.draft_window {
                open.account = to;
            }
            if let Some((anchor, focus)) = selection {
                let revised = Composer::from(draft);
                s.composer.body = revised.body;
                s.composer.body.set_selection(anchor, focus);
                s.composer.signature = revised.signature;
                s.composer.link_editor = None;
            } else {
                s.composer.signature = draft.signature;
            }
            s.update_collection_draft(to, w.id, Some(s.composer.subject.text.clone()));
            s.dirty = false;
        };
        if self.handle.is_none() {
            finish(self, draft);
            return;
        }
        self.run(
            Label::Working,
            move |e| {
                e.change_draft_sender(w.account, to, w.id, &draft)?;
                Ok(draft)
            },
            finish,
        );
    }
}
