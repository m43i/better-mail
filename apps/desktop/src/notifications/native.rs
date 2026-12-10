//! Native notifications carry only an account, mailbox and message ID. Recheck that target
//! against the local index when the user acts, since mail can move while a toast is visible.
use super::{Alert, Label, State, Uuid};
use crate::state::Action;
use mail_core::ReplyMode;
use mail_engine::threads::MessageKey;
use rune::{AppHandle, WindowHandle};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Click {
    Inbox,
    Open(MessageKey),
    Reply(MessageKey),
    Read(MessageKey),
}

impl Click {
    fn parse<'a>(action: Option<&str>, get: impl Fn(&str) -> Option<&'a str>) -> Option<Self> {
        let open = matches!(action, None | Some("default"));
        if get("view") == Some("inbox") {
            return open.then_some(Self::Inbox);
        }
        let key = MessageKey {
            account: get("account")?.parse().ok()?,
            folder: get("folder")?.into(),
            id: get("message")?.into(),
        };
        match action {
            _ if open => Some(Self::Open(key)),
            Some("reply") => Some(Self::Reply(key)),
            Some("read") => Some(Self::Read(key)),
            _ => None,
        }
    }
}

pub(crate) fn install(app: AppHandle<State>) {
    let identity = rune_notify::Identity::new(crate::tray::APP_ID, "Better Mail")
        .icon_name("com.bettermail.Desktop");
    #[cfg(target_os = "windows")]
    let identity = if let Some(icon) = windows_icon() {
        identity.icon(icon)
    } else {
        identity
    };
    if let Err(error) = rune_notify::register(&identity) {
        eprintln!("Desktop notification identity: {error}");
    }
    rune_notify::on_click(move |event| {
        let Some(click) = Click::parse(event.action(), |key| event.get(key)) else {
            return;
        };
        if !matches!(click, Click::Read(_)) {
            if let Some(token) = event.activation_token() {
                app.activate(token.to_owned());
            } else {
                app.open();
            }
        }
        app.update(move |s, _| {
            s.notifications.pending.push_back((click, false));
            s.drain_notification_clicks();
        });
    });
}

#[cfg(target_os = "windows")]
fn windows_icon() -> Option<std::path::PathBuf> {
    let project = directories::ProjectDirs::from("", "Better Mail", "better-mail")?;
    let directory = project.data_local_dir();
    let path = directory.join("notification-envelope.png");
    if !path.is_file() {
        std::fs::create_dir_all(directory).ok()?;
        std::fs::write(&path, include_bytes!("../../assets/tray.png")).ok()?;
    }
    Some(path)
}

pub(crate) fn request_permission() {
    rune_notify::request_permission(|_| {});
}

pub(super) fn post(alert: Alert) {
    let mut notification =
        rune_notify::Notification::new(Uuid::new_v4().to_string(), alert.title).body(alert.body);
    if let Some(key) = alert.target {
        notification = notification
            .info("account", key.account.to_string())
            .info("folder", key.folder)
            .info("message", key.id)
            .action("reply", Label::Reply.get())
            .action("read", Label::MarkRead.get());
    } else {
        notification = notification.info("view", "inbox");
    }
    rune_notify::post(&notification);
}

impl State {
    pub(crate) fn drain_notification_clicks(&mut self) {
        while self.handle.is_some() && self.busy.is_none() {
            let Some((click, closing_settings)) = self.notifications.pending.pop_front() else {
                break;
            };
            if !matches!(click, Click::Read(_)) && self.settings.origin.is_some() {
                if closing_settings {
                    // A failed settings save leaves the modal and its error visible.
                    continue;
                }
                self.close_settings();
                if self.busy.is_some() {
                    self.notifications.pending.push_front((click, true));
                    break;
                }
            }
            if click == Click::Inbox {
                self.all_inboxes();
                continue;
            }
            let key = match &click {
                Click::Inbox => unreachable!(),
                Click::Open(k) | Click::Reply(k) | Click::Read(k) => k.clone(),
            };
            if !self.accounts.iter().any(|a| a.id == key.account) {
                continue;
            }
            self.run(
                Label::Working,
                move |engine| engine.indexed_summary(&key),
                move |s, summary| {
                    let Some(summary) = summary else { return };
                    match click {
                        Click::Open(key) => {
                            s.all_inboxes();
                            s.open_mail_at(key, summary);
                        }
                        Click::Reply(key) => {
                            s.all_inboxes();
                            s.respond_to(key, ReplyMode::Reply);
                        }
                        Click::Read(key) if !summary.read => s.change_at(key, Action::Read(true)),
                        _ => {}
                    }
                },
            );
        }
    }

    pub(crate) fn attach_notification_window(&mut self, window: WindowHandle) {
        self.notifications.window = Some(window);
        self.restore_unread_indicator();
    }

    pub(crate) fn restore_unread_indicator(&mut self) {
        self.notifications.shown = None;
        self.refresh_unread_indicator();
    }

    pub(crate) fn set_unread_count(&mut self, unread: u32) {
        self.notifications.unread = unread;
        self.refresh_unread_indicator();
    }

    pub(crate) fn refresh_unread_indicator(&mut self) {
        let count = if self.preferences.notify_badge {
            self.notifications.unread
        } else {
            0
        };
        let old = self.notifications.shown.replace(count);
        if old == Some(count) {
            return;
        }
        let label = if count == 0 {
            "Better Mail".to_owned()
        } else {
            format!(
                "Better Mail · {count} {}",
                if count == 1 {
                    Label::UnreadMessage
                } else {
                    Label::UnreadMessages
                }
                .get()
            )
        };
        if let Some(window) = &self.notifications.window {
            window.set_taskbar(rune::Taskbar::new().badge(count, &label));
        }
        if let Some(tray) = &self.tray {
            tray.set_tooltip(&label);
            tray.set_accessibility_label(&label);
            if old.is_none_or(|n| (n == 0) != (count == 0)) {
                crate::tray::set_mark(tray, count > 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn click_actions_require_an_exact_target_and_grouped_alerts_only_open_the_inbox() {
        let account = Uuid::new_v4();
        let id = account.to_string();
        let lookup = |key: &str| match key {
            "account" => Some(id.as_str()),
            "folder" => Some("INBOX-1"),
            "message" => Some("123"),
            _ => None,
        };
        let key = MessageKey {
            account,
            folder: "INBOX-1".into(),
            id: "123".into(),
        };
        assert_eq!(Click::parse(None, lookup), Some(Click::Open(key.clone())));
        assert_eq!(
            Click::parse(Some("reply"), lookup),
            Some(Click::Reply(key.clone()))
        );
        assert_eq!(Click::parse(Some("read"), lookup), Some(Click::Read(key)));
        let grouped = |k: &str| (k == "view").then_some("inbox");
        assert_eq!(Click::parse(None, grouped), Some(Click::Inbox));
        assert_eq!(Click::parse(Some("read"), grouped), None);
        assert_eq!(Click::parse(Some("read"), |_| None), None);
        assert_eq!(Click::parse(Some("delete"), lookup), None);
    }

    /// The harness supplies a private session bus, fake daemon and synthetic mail.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run via bun run test:notifications"]
    fn freedesktop_notification_action_roundtrip() {
        use std::{
            sync::mpsc,
            time::{Duration, Instant},
        };
        assert_eq!(
            std::env::var("BETTER_MAIL_NOTIFICATION_TEST").as_deref(),
            Ok("1")
        );
        rune_notify::register(&rune_notify::Identity::new(
            crate::tray::APP_ID,
            "Better Mail",
        ))
        .unwrap();
        let (tx, rx) = mpsc::channel();
        rune_notify::on_click(move |event| {
            let _ = tx.send(Click::parse(event.action(), |key| event.get(key)));
        });
        let until = Instant::now() + Duration::from_secs(8);
        while !rune_notify::available() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(25));
        }
        let key = MessageKey {
            account: Uuid::new_v4(),
            folder: "Inbox".into(),
            id: "one".into(),
        };
        post(Alert {
            title: "Fixture".into(),
            body: "One < Two".into(),
            target: Some(key.clone()),
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(8)).unwrap(),
            Some(Click::Read(key))
        );
    }
}
