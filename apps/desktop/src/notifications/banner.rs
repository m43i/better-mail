//! Foreground mail shares the native notification's grouping, privacy and click target.
use super::{Alert, Arrivals, Notifications, native::Click};
use crate::{i18n::Label as L, state::State, ui::components::*};
use rune::{Color, El, Tx, col, icon, row};
use std::time::{Duration, Instant};

pub(super) struct Banner {
    alert: Alert,
    until: Instant,
}

impl Notifications {
    pub(crate) fn dismiss_banner(&mut self) {
        self.banner = None;
    }
}

impl State {
    pub(crate) fn notification_focus(&mut self, focused: bool, _: &mut Tx) {
        self.notifications.focused = focused;
        if !focused {
            self.notifications.dismiss_banner();
        }
    }

    pub(super) fn announce_mail(&mut self, arrived: Arrivals, desktop: impl FnOnce(Alert)) {
        if self.notifications.focused {
            if self.preferences.notify_in_app {
                arrived.post(self.preferences.notify_preview, |alert| {
                    self.notifications.banner = Some(Banner {
                        alert,
                        until: Instant::now() + Duration::from_secs(8),
                    });
                });
            }
        } else if self.preferences.notify_new_mail {
            arrived.post(self.preferences.notify_preview, |alert| {
                desktop(alert);
                if self.preferences.notify_attention
                    && let Some(window) = &self.notifications.window
                {
                    window.flash(true);
                }
            });
        }
    }

    pub(crate) fn poll_banner(&mut self, tx: &mut Tx) -> bool {
        let Some(banner) = &self.notifications.banner else {
            return false;
        };
        let wait = banner.until.saturating_duration_since(Instant::now());
        if wait.is_zero() || self.viewing_inbox(banner.alert.target.as_ref()) {
            self.notifications.dismiss_banner();
            return true;
        }
        tx.wake_after(wait);
        false
    }

    fn open_banner(&mut self) {
        let Some(banner) = self.notifications.banner.take() else {
            return;
        };
        let click = banner.alert.target.map_or(Click::Inbox, Click::Open);
        self.notifications.pending.push_back((click, false));
        self.drain_notification_clicks();
    }
}

pub(crate) fn overlay(s: &State, p: Palette, width: f32, root: El) -> El {
    let Some(banner) = &s.notifications.banner else {
        return root;
    };
    let alert = &banner.alert;
    let open = row()
        .key("open-mail-banner")
        .role("button")
        .label(format!("{} · {}", alert.title, alert.body))
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .on_press(State::open_banner)
        .min_w(0.)
        .grow(1.)
        .gap(11.)
        .center_y()
        .padding(11.)
        .radius(9.)
        .hover(p.hover)
        .child(
            row()
                .size(34., 34.)
                .radius(9.)
                .center()
                .fill(p.selected)
                .child(icon(&MAIL, 19.).color(p.accent)),
        )
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .gap(3.)
                .child(label(&alert.title, NAV_ON, p.ink).truncate())
                .child(
                    label(&alert.body, NAV, p.muted)
                        .wrap_anywhere()
                        .max_lines(3),
                ),
        );
    let card = row()
        .key("mail-banner")
        .pin(
            None,
            (width >= 540.).then_some(56.),
            Some(if width < 540. { 10. } else { 68. }),
            (width < 540.).then_some(38.),
        )
        .w((width - 20.).clamp(1., 360.))
        .pr(6.)
        .center_y()
        .radius(11.)
        .fill(p.card)
        .border(1., p.line)
        .shadow(6., 22., Color::BLACK.alpha(0.20))
        .child(open)
        .child(icon_button(
            p,
            "dismiss-mail-banner",
            L::DismissNotification,
            &CLOSE,
            |s| s.notifications.dismiss_banner(),
        ));
    root.child(card)
}

pub(crate) fn scene(s: &mut State) {
    crate::reminders::scene(s);
    s.notifications.focused = true;
    s.preferences.notify_preview = true;
    s.announce_mail(
        Arrivals {
            previews: vec![(
                1,
                "Avery Chen".into(),
                "Re: Field notes from the coast".into(),
                mail_engine::threads::MessageKey {
                    account: s.accounts[0].id,
                    folder: "Inbox".into(),
                    id: "0".into(),
                },
            )],
        },
        |_| {},
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notifications::Observation;
    use crate::{scenes, state::Screen};
    use mail_core::{Page, Summary, Uuid};
    use rune::{App, AppSpec, Env, Runtime};

    fn session(width: f32) -> Runtime<State> {
        let size = (width, 760.);
        let mut spec = AppSpec::new("Mail", size, State::default, crate::ui::view);
        spec.poll = Some(|s, _, tx| s.poll_banner(tx));
        let mut rt = App::new(spec)
            .on_focus(State::notification_focus)
            .headless_runtime(size, Env::new(true, 1.));
        scenes::mailbox(&mut rt.state);
        rt.state.preferences.notify_new_mail = true;
        for account in &rt.state.accounts {
            rt.state
                .notifications
                .seed(account.id, "Inbox", 1000, &Page::default());
        }
        rt.window_focus(true);
        for _ in 0..5 {
            rt.frame(1. / 60.);
        }
        assert!(rt.state.notifications.focused);
        rt
    }

    fn page(account: Uuid, n: i64) -> Observation {
        Observation {
            account,
            inbox: "Inbox".into(),
            started: n * 1000,
            messages: vec![Summary {
                id: n.to_string(),
                received_at_ms: Some(n * 1000),
                subject: "Private subject".into(),
                from: "Avery".into(),
                ..Default::default()
            }],
        }
    }

    fn deliver(rt: &mut Runtime<State>, pages: Vec<Observation>) {
        rt.update(move |s, _| {
            let arrivals = s.mail_arrivals(pages);
            s.announce_mail(arrivals, |_| panic!("unexpected desktop notification"));
        });
        for _ in 0..5 {
            rt.frame(1. / 60.);
        }
    }

    fn click(rt: &mut Runtime<State>, key: &str) {
        let (x, y) = rt.find(key).expect(key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
    }

    #[test]
    fn reading_all_inboxes_should_consume_arrivals_without_replaying_them_in_a_folder() {
        let mut rt = session(1180.);
        let id = rt.state.accounts[0].id;
        deliver(&mut rt, vec![page(id, 2)]);
        assert!(rt.find("mail-banner").is_none());
        rt.state.account_folder(id, "Archive".into());
        deliver(&mut rt, vec![page(id, 2)]);
        assert!(rt.find("mail-banner").is_none());
        deliver(&mut rt, vec![page(id, 3)]);
        assert!(rt.find("open-mail-banner").is_some());
        let banner = &rt.state.notifications.banner.as_ref().unwrap().alert;
        assert!(!banner.title.contains("Avery") && !banner.body.contains("Private"));
        click(&mut rt, "dismiss-mail-banner");
        assert!(rt.find("mail-banner").is_none());
        assert_eq!(rt.state.folder, "Archive");
    }

    #[test]
    fn reading_one_inbox_should_keep_the_other_accounts_single_message_actionable() {
        let mut rt = session(1180.);
        let first = rt.state.accounts[0].id;
        let other = rt.state.accounts[1].id;
        rt.state.account_folder(first, "Inbox".into());
        deliver(&mut rt, vec![page(first, 2), page(other, 2)]);
        click(&mut rt, "open-mail-banner");
        assert!(
            matches!(rt.state.notifications.pending.front(),Some((Click::Open(k),false)) if k.account == other)
        );
    }

    #[test]
    fn a_background_inbox_should_receive_only_a_native_alert() {
        let mut rt = session(1180.);
        let id = rt.state.accounts[0].id;
        rt.window_focus(false);
        rt.frame(0.);
        let arrivals = rt.state.mail_arrivals(vec![page(id, 2)]);
        let mut native = None;
        rt.state
            .announce_mail(arrivals, |alert| native = Some(alert));
        assert_eq!(native.unwrap().target.unwrap().account, id);
        assert!(rt.state.notifications.banner.is_none());
    }

    #[test]
    fn a_narrow_reader_should_show_the_banner_until_the_list_is_visible() {
        let mut rt = session(375.);
        let id = rt.state.accounts[0].id;
        deliver(&mut rt, vec![page(id, 2)]);
        assert!(rt.find("mail-banner").is_some());
        click(&mut rt, "back-list");
        assert!(rt.state.selected.is_none());
        assert!(rt.state.notifications.pending.is_empty());
        for _ in 0..4 {
            rt.frame(1. / 60.);
        }
        assert!(rt.find("mail-banner").is_none());
    }

    #[test]
    fn focused_views_should_show_only_the_enabled_in_app_alert() {
        let mut rt = session(1180.);
        let id = rt.state.accounts[0].id;
        rt.state.preferences.notify_new_mail = false;
        rt.state.preferences.notify_preview = true;
        for (n, screen) in [
            (2, Screen::Calendar),
            (3, Screen::Reminders),
            (4, Screen::Contacts),
        ] {
            rt.state.screen = screen;
            deliver(&mut rt, vec![page(id, n)]);
            assert_eq!(
                rt.state.notifications.banner.as_ref().unwrap().alert.title,
                "Avery"
            );
            click(&mut rt, "dismiss-mail-banner");
        }
        rt.state.preferences.notify_in_app = false;
        rt.state.preferences.notify_new_mail = true;
        deliver(&mut rt, vec![page(id, 5)]);
        assert!(rt.state.notifications.banner.is_none());
    }

    #[test]
    fn a_grouped_banner_should_open_all_inboxes() {
        let mut rt = session(1180.);
        rt.state.visit_reminders();
        let pages = rt.state.accounts.iter().map(|a| page(a.id, 2)).collect();
        deliver(&mut rt, pages);
        click(&mut rt, "open-mail-banner");
        assert_eq!(
            rt.state.notifications.pending.front(),
            Some(&(Click::Inbox, false))
        );
    }
}
