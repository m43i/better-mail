//! One mail alert per sync cycle. Each account keeps its own last successful inbox boundary.
mod banner;
#[cfg(target_os = "linux")]
mod hyprland;
mod native;
use crate::{
    i18n::Label,
    state::{ComposeSize, Screen, State},
};
pub(crate) use banner::{overlay, scene};
use mail_core::{Page, Summary, Uuid};
use mail_engine::threads::{MessageKey, Pile};
use mail_engine::{Engine, Snapshot};
pub(crate) use native::{install, request_permission};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;

pub type InboxChecks = HashMap<Uuid, InboxCheck>;

pub struct InboxCheck {
    account: Uuid,
    started: i64,
    results: mpsc::Sender<Observation>,
}

impl InboxCheck {
    pub fn observe(self, inbox: &str, page: &Snapshot<Page>) {
        if page.warning.is_none() {
            let _ = self.results.send(Observation {
                account: self.account,
                inbox: inbox.into(),
                started: self.started,
                messages: page.value.messages.clone(),
            });
        }
    }
}

struct Observation {
    account: Uuid,
    inbox: String,
    started: i64,
    messages: Vec<Summary>,
}

struct Boundary {
    inbox: String,
    started: i64,
    ids: HashSet<String>,
}

#[derive(Default)]
pub struct Notifications {
    pub(crate) window: Option<rune::WindowHandle>,
    pub(crate) focused: bool,
    pub(crate) compact: bool,
    banner: Option<banner::Banner>,
    unread: u32,
    shown: Option<u32>,
    pending: std::collections::VecDeque<(native::Click, bool)>,
    active: Option<Uuid>,
    boundaries: HashMap<Uuid, Boundary>,
}

#[derive(Default)]
struct Arrivals {
    previews: Vec<(i64, String, String, MessageKey)>,
}

struct Alert {
    title: String,
    body: String,
    target: Option<MessageKey>,
}

impl Notifications {
    pub(crate) fn checking(&self) -> bool {
        self.active.is_some()
    }

    pub fn reset(&mut self) {
        self.active = None;
        self.boundaries.clear();
        self.dismiss_banner();
    }

    pub fn seed(&mut self, id: Uuid, inbox: &str, started: i64, page: &Page) {
        self.observe(id, inbox, started, &page.messages, None);
    }

    fn observe(
        &mut self,
        id: Uuid,
        inbox: &str,
        started: i64,
        messages: &[Summary],
        arrivals: Option<&mut Arrivals>,
    ) {
        let previous = self.boundaries.get(&id);
        if previous.is_some_and(|p| p.started > started) {
            return;
        }
        let mut ids = HashSet::new();
        let mut arrivals = arrivals;
        for mail in messages {
            let stable = mail
                .internet_id
                .as_ref()
                .filter(|v| !v.is_empty())
                .unwrap_or(&mail.id);
            if !ids.insert(stable.clone()) {
                continue;
            }
            if let (Some(last), Some(arrivals), Some(received)) =
                (previous, arrivals.as_deref_mut(), mail.timestamp_ms())
                && last.inbox == inbox && !mail.read && !last.ids.contains(stable)
                // IMAP internal dates have second precision. Suppress older messages exposed by
                // moves, deletes, pagination and historical imports, even after an empty inbox.
                && received >= last.started.div_euclid(1000) * 1000
                && received <= started.saturating_add(5 * 60 * 1000)
            {
                arrivals.previews.push((
                    received,
                    single_line(&mail.from),
                    single_line(&mail.subject),
                    MessageKey {
                        account: id,
                        folder: inbox.into(),
                        id: mail.id.clone(),
                    },
                ));
            }
        }
        self.boundaries.insert(
            id,
            Boundary {
                inbox: inbox.into(),
                started,
                ids,
            },
        );
    }
}

fn single_line(text: &str) -> String {
    text.split_whitespace()
        .flat_map(|word| std::iter::once(' ').chain(word.chars()))
        .skip(1)
        .filter(|c| {
            !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
        .take(120)
        .collect()
}

impl Arrivals {
    fn post(self, preview: bool, poster: impl FnOnce(Alert)) {
        let mut rows = self.previews;
        let count = rows.len();
        if count == 0 {
            return;
        }
        let count_text = if count == 1 {
            Label::OneNewMessage.get().into()
        } else {
            format!("{count} {}", Label::NewMessages.get())
        };
        let target = (count == 1).then(|| rows[0].3.clone());
        let alert = if !preview {
            Alert {
                title: Label::NewMail.get().into(),
                body: count_text,
                target,
            }
        } else if let [(_, sender, subject, _)] = rows.as_slice() {
            Alert {
                target,
                title: if sender.is_empty() {
                    Label::NewMail.get().into()
                } else {
                    sender.clone()
                },
                body: if subject.is_empty() {
                    Label::NoSubject.get().into()
                } else {
                    subject.clone()
                },
            }
        } else {
            rows.sort_unstable_by_key(|row| std::cmp::Reverse(row.0));
            let body = rows
                .into_iter()
                .take(3)
                .map(|(_, sender, subject, _)| {
                    [sender, subject]
                        .into_iter()
                        .filter(|v| !v.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ")
                })
                .collect::<Vec<_>>()
                .join("\n");
            Alert {
                target: None,
                title: count_text,
                body,
            }
        };
        poster(alert);
    }
}

impl State {
    fn viewing_inbox(&self, key: Option<&MessageKey>) -> bool {
        if !self.notifications.focused
            || self.screen != Screen::Mail
            || self.settings.origin.is_some()
            || self.universal.session.is_some()
            || self.filters.open
            || !self.query.is_empty()
            || self.tags.mail.is_some()
            || self.collection.role.is_some()
            || self
                .draft_window
                .is_some_and(|w| w.size != ComposeSize::Minimized)
            || self.reminders.editing()
            || !self.message_list_visible(self.notifications.compact)
        {
            return false;
        }
        if self.unified {
            return self.pile == Pile::Inbox;
        }
        key.is_some_and(|k| self.active == Some(k.account) && self.folder == k.folder)
    }

    /// Advance every boundary, including the inbox being read. Filtering before
    /// grouping keeps a single arrival from a different account actionable.
    fn mail_arrivals(&mut self, pages: Vec<Observation>) -> Arrivals {
        let mut arrived = Arrivals::default();
        self.notifications
            .boundaries
            .retain(|id, _| self.accounts.iter().any(|a| a.id == *id));
        for page in pages {
            if self.accounts.iter().any(|a| a.id == page.account) {
                self.notifications.observe(
                    page.account,
                    &page.inbox,
                    page.started,
                    &page.messages,
                    Some(&mut arrived),
                );
            }
        }
        arrived
            .previews
            .retain(|(_, _, _, key)| !self.viewing_inbox(Some(key)));
        arrived
    }

    /// Called once per automatic sync. A visible inbox refresh supplies its own notification
    /// observations, while searches, paged folders and other contexts retain their current view.
    pub fn check_mail(&mut self, all_inboxes: bool) {
        if self.notifications.active.is_some() {
            return;
        }
        if self.accounts.is_empty() {
            self.refresh_idle(&mut InboxChecks::new());
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let batch = Uuid::new_v4();
        self.notifications.active = Some(batch);
        let started = chrono::Utc::now().timestamp_millis();
        let (sender, receiver) = mpsc::channel();
        let mut checks: InboxChecks = self
            .accounts
            .iter()
            .map(|a| {
                (
                    a.id,
                    InboxCheck {
                        account: a.id,
                        started,
                        results: sender.clone(),
                    },
                )
            })
            .collect();
        drop(sender);

        self.refresh_idle(&mut checks);
        for (account, check) in checks {
            if self
                .sections
                .get(&account)
                .is_some_and(|group| group.loading.is_some())
            {
                continue;
            }
            let downloads = self.downloads.clone();
            let deliver = handle.clone();
            let check_inbox = all_inboxes || self.preferences.watches_new_mail();
            std::thread::spawn(move || {
                let Ok(mut e) = Engine::open() else { return };
                let Ok(folders) = e.folders(account) else {
                    return;
                };
                let Some(inbox) = folders.value.iter().find(|f| f.inbox).map(|f| f.id.clone())
                else {
                    return;
                };
                if folders.warning.is_none() {
                    let _ = downloads.discover(&mut e, account, &folders.value, deliver.clone());
                    deliver.update(move |s, _| s.apply_folder_list(account, folders.value));
                }
                if check_inbox && let Ok(page) = downloads.page(&mut e, account, &inbox, "", None) {
                    check.observe(&inbox, &page);
                }
            });
        }
        let notify = self.preferences.watches_new_mail();
        let book_request = self.book_request;
        std::thread::spawn(move || {
            // Dropping a check also completes failed account requests. Slow accounts coalesce
            // with their peers without blocking the native UI or spawning overlapping batches.
            let mut pages = receiver.into_iter().collect::<Vec<_>>();
            let fetched = !pages.is_empty();
            let engine = fetched.then(Engine::open).and_then(Result::ok);
            let unread = engine.as_ref().and_then(|db| db.unread_inbox_count().ok());
            if notify {
                if let Some(engine) = engine {
                    // A routing lookup must succeed before sender or subject reaches the desktop.
                    pages.retain_mut(|page| {
                        let Ok(routed) = engine.routed_messages(page.account, &page.inbox) else {
                            return false;
                        };
                        page.messages.retain(|m| !routed.contains(&m.id));
                        true
                    });
                } else {
                    pages.clear();
                }
            }
            handle.update(move |s, _| {
                if s.notifications.active != Some(batch) {
                    return;
                }
                s.notifications.active = None;
                if fetched {
                    s.last_synced = Some(chrono::Local::now());
                }
                // Visible inbox loads already refresh their conversation snapshot and badge.
                if s.book_request == book_request
                    && let Some(count) = unread
                {
                    s.set_unread_count(count);
                }
                if !s.preferences.watches_new_mail() {
                    s.notifications.reset();
                    return;
                }
                let arrived = s.mail_arrivals(pages);
                s.announce_mail(arrived, native::post);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mail(id: &str, time: i64, read: bool) -> Summary {
        Summary {
            id: id.into(),
            internet_id: Some(format!("{id}@example.org")),
            received_at_ms: Some(time),
            read,
            from: "Avery <avery@example.org>".into(),
            subject: "Private proof".into(),
            ..Default::default()
        }
    }

    #[test]
    fn only_new_unread_messages_in_successful_background_heads_reach_the_fake_poster() {
        let id = Uuid::new_v4();
        let other = Uuid::new_v4();
        let mut tracker = Notifications::default();
        let first = mail("first", 1200, false);
        let mut alerts = Vec::new();
        let mut baseline = Arrivals::default();
        tracker.observe(
            id,
            "INBOX",
            2000,
            std::slice::from_ref(&first),
            Some(&mut baseline),
        );
        tracker.observe(other, "Inbox-1", 2000, &[], Some(&mut baseline));
        baseline.post(true, |v| alerts.push(v));
        assert!(alerts.is_empty());
        let next = mail("second", 3500, false);
        let read = mail("archive", 3400, true);
        let old = mail("older import", 900, false);
        let mut arrived = Arrivals::default();
        tracker.observe(
            id,
            "INBOX",
            4000,
            &[next.clone(), read.clone(), old, first],
            Some(&mut arrived),
        );
        tracker.observe(
            other,
            "Inbox-1",
            4000,
            std::slice::from_ref(&next),
            Some(&mut arrived),
        );
        arrived.post(false, |v| alerts.push(v));
        assert_eq!(alerts.len(), 1);
        assert!(alerts[0].target.is_none());
        assert!(alerts[0].body.starts_with('2'));
        assert!(!alerts[0].body.contains("Avery"));
        assert!(!alerts[0].title.contains("Private"));
        let mut repeated = Arrivals::default();
        tracker.observe(
            id,
            "INBOX",
            7000,
            &[
                next.clone(),
                Summary {
                    read: false,
                    ..read
                },
            ],
            Some(&mut repeated),
        );
        tracker.observe(
            other,
            "Inbox-1",
            7000,
            std::slice::from_ref(&next),
            Some(&mut repeated),
        );
        // A changed inbox identity starts a fresh baseline.
        tracker.observe(
            other,
            "Inbox-2",
            8000,
            &[mail("new folder", 7800, false)],
            Some(&mut repeated),
        );
        repeated.post(true, |v| alerts.push(v));
        assert_eq!(alerts.len(), 1);
        let mut preview = Arrivals::default();
        tracker.observe(
            id,
            "INBOX",
            9000,
            &[mail("third", 8500, false)],
            Some(&mut preview),
        );
        preview.post(true, |v| alerts.push(v));
        assert_eq!(alerts[1].title, "Avery <avery@example.org>");
        assert_eq!(alerts[1].body, "Private proof");
        assert_eq!(
            alerts[1].target,
            Some(MessageKey {
                account: id,
                folder: "INBOX".into(),
                id: "third".into()
            })
        );
    }

    #[test]
    fn cache_fallback_and_superseded_checks_do_not_raise_an_alert_after_manual_reload() {
        let id = Uuid::new_v4();
        let (results, receiver) = mpsc::channel();
        let check = InboxCheck {
            account: id,
            started: 1000,
            results,
        };
        check.observe(
            "INBOX",
            &Snapshot {
                value: Page {
                    messages: vec![mail("cached", 1500, false)],
                    next: None,
                },
                warning: Some("offline".into()),
            },
        );
        assert!(receiver.into_iter().next().is_none());

        let mut tracker = Notifications::default();
        let page = Page {
            messages: vec![mail("manual", 1500, false)],
            next: Some("next".into()),
        };
        tracker.seed(id, "INBOX", 2000, &page);
        let mut arrived = Arrivals::default();
        tracker.observe(
            id,
            "INBOX",
            1000,
            &[mail("old request", 1800, false)],
            Some(&mut arrived),
        );
        tracker.observe(id, "INBOX", 3000, &page.messages, Some(&mut arrived));
        assert!(arrived.previews.is_empty());
        tracker.reset();
        tracker.observe(
            id,
            "INBOX",
            4000,
            &[mail("initial", 3800, false)],
            Some(&mut arrived),
        );
        assert!(arrived.previews.is_empty());
    }
}
