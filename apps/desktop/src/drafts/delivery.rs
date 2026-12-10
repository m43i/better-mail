use crate::{
    forms::Composer,
    i18n::Label,
    state::{DraftWindow, State},
};
use mail_core::{Draft, Result, Uuid};
use mail_engine::Submission;
use std::time::Duration;

/// Exists only in the open application. On disk, a waiting message is an ordinary draft.
#[derive(Clone, Copy)]
pub struct PendingSend {
    request: Uuid,
    window: DraftWindow,
    pub seconds_left: u8,
    pub saved: bool,
    deadline: Option<f64>,
}

impl PendingSend {
    fn new(window: DraftWindow, seconds: u8) -> Self {
        Self {
            request: Uuid::new_v4(),
            window,
            seconds_left: seconds,
            saved: false,
            deadline: None,
        }
    }

    /// The grace period starts on the first frame after the draft is durable.
    fn advance(&mut self, now: f64) -> Duration {
        let deadline = *self
            .deadline
            .get_or_insert(now + f64::from(self.seconds_left));
        let left = (deadline - now).max(0.);
        self.seconds_left = left.ceil() as u8;
        Duration::from_secs_f64(if left > 0. {
            left - f64::from(self.seconds_left - 1)
        } else {
            0.25
        })
    }
}

impl State {
    pub fn send(&mut self) {
        let Some(window) = self.draft_window else {
            return;
        };
        if self.busy.is_some() || self.pending_send.is_some() || self.handle.is_none() {
            return;
        }
        let draft = self.composer.draft();
        let seconds = self.preferences.undo_send_seconds;
        if !matches!(seconds, 5 | 10 | 30) {
            self.submit_draft(window, Some(draft));
            return;
        }
        let pending = PendingSend::new(window, seconds);
        self.pending_send = Some(pending);
        self.run_with_result(
            Label::Working,
            move |e| e.save_draft(window.account, window.id, &draft),
            move |s, result| s.prepared_send(pending.request, result),
        );
    }

    fn prepared_send(&mut self, request: Uuid, result: Result<()>) {
        let Some(pending) = self.pending_send.as_mut().filter(|p| p.request == request) else {
            return;
        };
        match result {
            Ok(()) => {
                self.dirty = false;
                pending.saved = true;
            }
            Err(error) => {
                self.pending_send = None;
                self.dirty = true;
                self.notice = error.to_string();
            }
        }
    }

    pub fn poll_delivery(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        let Some(pending) = self.pending_send.as_mut().filter(|p| p.saved) else {
            return false;
        };
        let previous = pending.seconds_left;
        let next = pending.advance(now);
        if pending.seconds_left == 0 && self.busy.is_none() {
            self.send_now();
            return true;
        }
        tx.wake_after(next);
        previous != pending.seconds_left
    }

    pub fn undo_send(&mut self) {
        self.pending_send = None;
    }

    pub(super) fn cancel_send_on_close(&mut self) {
        if let Some(pending) = self.pending_send.take() {
            self.dirty |= !pending.saved;
        }
    }

    pub fn send_now(&mut self) {
        if self.busy.is_some() {
            return;
        }
        let Some(pending) = self.pending_send.filter(|p| p.saved) else {
            return;
        };
        self.pending_send = None;
        if self
            .draft_window
            .is_some_and(|w| w.id == pending.window.id && w.account == pending.window.account)
        {
            self.submit_draft(pending.window, None);
        }
    }

    fn submit_draft(&mut self, window: DraftWindow, unsaved: Option<Draft>) {
        self.run(
            Label::Working,
            move |e| {
                if let Some(draft) = unsaved {
                    e.save_draft(window.account, window.id, &draft)?;
                }
                e.send_saved_draft(window.account, window.id)
            },
            move |s, receipt| {
                s.update_collection_draft(window.account, window.id, None);
                s.draft_window = None;
                s.composer = Composer::default();
                s.dirty = false;
                s.notice = Label::Sent.get().into();
                if let Submission::SentWithoutCopy(e) = receipt.submission {
                    s.notice.push_str(&format!(" · {e}"));
                }
                if let Some(e) = receipt.cleanup_error {
                    s.notice.push_str(&format!(" · {e}"));
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{scenes, ui};
    use rune::{Env, Key, KeyEvent, Runtime};

    fn composer() -> State {
        let mut s = State::default();
        scenes::compose_rich(&mut s);
        s.composer.attachments.push(mail_core::Attachment {
            name: "notes.txt".into(),
            bytes: vec![1, 2, 3],
        });
        s
    }

    fn queue(s: &mut State, seconds: u8) -> Uuid {
        let pending = PendingSend::new(s.draft_window.unwrap(), seconds);
        s.pending_send = Some(pending);
        pending.request
    }

    #[test]
    fn closing_or_undoing_cancels_the_intent_even_when_save_finishes_later() {
        let mut s = composer();
        let original = serde_json::to_value(s.composer.draft()).unwrap();
        let request = queue(&mut s, 5);
        let mut tx = rune::Tx::default();
        assert!(!s.poll_delivery(100., &mut tx));
        assert!(s.pending_send.unwrap().deadline.is_none());
        s.cancel_send_on_close();
        assert!(s.dirty);
        s.prepared_send(request, Ok(()));
        assert!(s.pending_send.is_none());
        assert!(!s.poll_delivery(200., &mut tx));

        let next = queue(&mut s, 10);
        s.prepared_send(request, Ok(()));
        assert!(!s.pending_send.unwrap().saved);
        s.prepared_send(
            next,
            Err(mail_core::MailError::Invalid("Storage full".into())),
        );
        assert!(s.pending_send.is_none());
        assert!(s.dirty && s.notice.contains("Storage full"));

        let request = queue(&mut s, 30);
        s.prepared_send(request, Ok(()));
        s.poll_delivery(200., &mut tx);
        s.cancel_send_on_close();
        assert!(!s.dirty);
        assert!(s.pending_send.is_none());
        assert_eq!(serde_json::to_value(s.composer.draft()).unwrap(), original);
    }

    #[test]
    fn grace_period_uses_the_window_clock_and_undo_restores_the_original_editor() {
        let mut s = composer();
        let request = queue(&mut s, 5);
        s.prepared_send(request, Ok(()));
        let original = serde_json::to_value(s.composer.draft()).unwrap();
        let mut rt = Runtime::new(s, ui::view, (1180., 760.), Env::default());
        rt.on_key = Some(crate::shortcut);
        rt.poll = Some(State::poll_delivery);
        rt.frame(0.);
        let first = rt.state.pending_send.unwrap();
        assert_eq!(first.seconds_left, 5);
        for key in [Key::Command('r'), Key::Command('s'), Key::Enter] {
            rt.key(KeyEvent {
                key,
                mods: rune::Mods {
                    cmd: true,
                    ..Default::default()
                },
            });
            rt.frame(0.);
            let current = rt.state.pending_send.unwrap();
            assert_eq!(current.request, first.request);
            assert_eq!(current.deadline, first.deadline);
        }
        let (x, y) = rt.find("body").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..5 {
            rt.frame(1. / 60.);
        }
        rt.key(KeyEvent {
            key: Key::Text("do not insert".into()),
            mods: Default::default(),
        });
        rt.frame(0.);
        assert_eq!(
            serde_json::to_value(rt.state.composer.draft()).unwrap(),
            original
        );
        let mut tx = rune::Tx::default();
        let end = first.deadline.unwrap();
        rt.state.poll_delivery(end - 0.01, &mut tx);
        assert_eq!(rt.state.pending_send.unwrap().seconds_left, 1);
        let (x, y) = rt.find("undo-send").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.);
        assert!(rt.state.pending_send.is_none());
        assert!(!rt.state.poll_delivery(end + 1., &mut tx));
        assert_eq!(
            serde_json::to_value(rt.state.composer.draft()).unwrap(),
            original
        );
        assert!(rt.find("send").is_some());
        assert!(rt.find("pending-send").is_none());
        for _ in 0..3 {
            rt.frame(1. / 60.);
        }
        assert!(
            rt.state.composer.body.focused,
            "Undo returns keyboard input to the editor"
        );
        rt.key(KeyEvent {
            key: Key::Text("One more detail. ".into()),
            mods: Default::default(),
        });
        rt.frame(0.);
        assert!(rt.state.composer.body.text.contains("One more detail. "));
    }

    #[test]
    fn expired_timer_or_send_now_releases_only_one_delivery() {
        let mut s = composer();
        let mut tx = rune::Tx::default();
        for seconds in [5, 10, 30] {
            let request = queue(&mut s, seconds);
            s.prepared_send(request, Ok(()));
            assert!(!s.poll_delivery(20., &mut tx));
            let expires = 20. + f64::from(seconds);
            s.poll_delivery(expires - 0.001, &mut tx);
            assert_eq!(s.pending_send.unwrap().seconds_left, 1);
            // A busy application retries the due operation on its next timer tick.
            s.busy = Some(Label::Working);
            s.poll_delivery(expires, &mut tx);
            assert_eq!(s.pending_send.unwrap().seconds_left, 0);
            s.busy = None;
            assert!(s.poll_delivery(expires + 0.25, &mut tx));
            assert!(s.pending_send.is_none());
            assert!(!s.poll_delivery(expires + 1., &mut tx));
        }
        let request = queue(&mut s, 30);
        s.send_now();
        assert_eq!(s.pending_send.unwrap().request, request);
        s.prepared_send(request, Ok(()));
        s.send_now();
        assert!(s.pending_send.is_none());
        s.send_now();
        assert!(!s.poll_delivery(200., &mut tx));
    }
}
