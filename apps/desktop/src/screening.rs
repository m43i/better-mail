//! Desktop state for sender screening and per-sender routing. Decisions live in the engine.
use crate::{i18n::Label, state::State};
use mail_core::Uuid;
use mail_engine::{
    Engine,
    screener::{Screening, sender_address},
    threads::{Conversation, Pile},
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct SenderScreening {
    /// Accounts that screen first-time senders.
    pub accounts: HashSet<Uuid>,
    /// Remembered destinations by lower-case sender address.
    pub routes: HashMap<String, Screening>,
}

/// The sender of a conversation's earliest message.
pub fn origin(thread: &Conversation) -> Option<&str> {
    thread
        .members
        .iter()
        .min_by_key(|m| m.mail.timestamp_ms().unwrap_or(i64::MAX))
        .map(|m| m.mail.from.as_str())
}

impl State {
    pub fn reload_screening(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        std::thread::spawn(move || {
            let result =
                Engine::open().and_then(|e| Ok((e.screened_accounts()?, e.sender_decisions()?)));
            handle.update(move |s, _| match result {
                Ok((accounts, decisions)) => {
                    s.screening.accounts = accounts.into_iter().collect();
                    s.screening.routes = decisions
                        .into_iter()
                        .map(|d| (d.sender, d.screening))
                        .collect();
                }
                Err(err) => s.notice = err.to_string(),
            });
        });
    }

    /// The Screener appears once an account screens or mail is waiting or screened out.
    pub fn shows_screener(&self) -> bool {
        !self.screening.accounts.is_empty()
            || self
                .book
                .conversations()
                .any(|t| matches!(t.pile, Pile::Screener | Pile::ScreenedOut))
    }

    pub fn set_screening(&mut self, account: Uuid, enabled: bool) {
        let scope = self.conversation_scope();
        self.run(
            Label::Working,
            move |e| {
                e.set_screening(account, enabled)?;
                e.conversation_snapshot(&scope)
            },
            move |s, book| {
                if enabled {
                    s.screening.accounts.insert(account);
                } else {
                    s.screening.accounts.remove(&account);
                }
                s.book_request = s.book_request.wrapping_add(1);
                s.book = book;
            },
        );
    }

    pub fn sender_route(&self, from: &str) -> Option<Screening> {
        self.screening.routes.get(&sender_address(from)?).copied()
    }

    /// Remember where a sender's mail goes. In the Screener the next waiting conversation opens.
    pub fn route_sender(&mut self, from: String, screening: Screening) {
        let Some(sender) = sender_address(&from) else {
            return;
        };
        let pile = self.pile;
        let reviewing = self.unified && matches!(pile, Pile::Screener | Pile::ScreenedOut);
        let current = self.current_thread().map(|t| t.id);
        self.message_menu = None;
        let scope = self.conversation_scope();
        self.run(
            Label::Working,
            move |e| {
                e.screen_sender(&from, screening)?;
                e.conversation_snapshot(&scope)
            },
            move |s, book| {
                s.screening.routes.insert(sender, screening);
                s.book_request = s.book_request.wrapping_add(1);
                s.book = book;
                let moved = current.is_some_and(|id| {
                    s.book
                        .conversations()
                        .find(|t| t.id == id)
                        .is_none_or(|t| t.pile != s.pile)
                });
                if s.unified && s.pile != Pile::Inbox && moved {
                    s.clear_reader();
                    if reviewing && s.pile == pile {
                        s.open_first_in_pile();
                    }
                }
            },
        );
    }

    /// Open the newest conversation in the current pile view.
    pub fn open_first_in_pile(&mut self) {
        let first = self
            .pile_rows()
            .into_iter()
            .next()
            .map(|m| (m.key.clone(), m.mail.clone()));
        if let Some((key, mail)) = first {
            self.open_mail_at(key, mail);
        }
    }
}
