use super::views::{clock, title_of};
use crate::ui::select::LightDismiss;
use crate::{
    i18n::{Label as L, calendar_locale},
    state::State,
    ui::components::*,
};
use mail_core::{
    MailError, Uuid,
    calendar::When,
    invitations::{Invitation, Rsvp},
};
use mail_engine::Engine;
use rune::{Color, El, col, row};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub(super) struct Inbox {
    pub(super) open: bool,
    rows: BTreeMap<Uuid, Vec<Invitation>>,
    checking: BTreeSet<Uuid>,
    warnings: BTreeMap<Uuid, String>,
    generation: u64,
    checked: Option<std::time::Instant>,
}
impl Inbox {
    fn count(&self) -> usize {
        self.rows.values().map(Vec::len).sum()
    }
}

pub(super) fn trigger(s: &State, p: Palette) -> El {
    let count = s.calendar.invites.count();
    let mut trigger = icon_button(p, "calendar-inbox", L::CalendarInbox, &INBOX, |s| {
        s.calendar.invites.open = true;
        s.check_invitations(false);
    })
    .expanded(s.calendar.invites.open);
    if count > 0 {
        trigger = trigger
            .child(dot(p.accent, 6.).pin(None, Some(2.), Some(2.), None))
            .label(format!("{} ({count})", L::CalendarInbox.get()));
    }
    trigger
}
impl State {
    pub(super) fn check_invitations(&mut self, force: bool) {
        let inbox = &mut self.calendar.invites;
        if self.busy.is_some()
            || !inbox.checking.is_empty()
            || (!force && inbox.checked.is_some_and(|t| t.elapsed().as_secs() < 300))
        {
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        inbox.checked = Some(std::time::Instant::now());
        inbox.generation = inbox.generation.wrapping_add(1);
        let generation = inbox.generation;
        inbox
            .rows
            .retain(|id, _| self.accounts.iter().any(|a| a.id == *id));
        inbox.warnings.clear();
        for a in &self.accounts {
            let id = a.id;
            inbox.checking.insert(id);
            let handle = handle.clone();
            std::thread::spawn(move || {
                let result = Engine::open().and_then(|mut e| e.calendar_invitations(id));
                handle.update(move |s, _| {
                    let inbox = &mut s.calendar.invites;
                    if inbox.generation != generation {
                        return;
                    }
                    inbox.checking.remove(&id);
                    if !s.accounts.iter().any(|a| a.id == id) {
                        inbox.rows.remove(&id);
                        return;
                    }
                    match result {
                        Ok(list) => {
                            inbox.rows.insert(id, list.value);
                            if let Some(w) = list.warning {
                                inbox.warnings.insert(id, w);
                            }
                        }
                        Err(e) => {
                            inbox.warnings.insert(id, e.to_string());
                        }
                    }
                });
            });
        }
    }
    fn answer_invite(&mut self, account: Uuid, invite: Invitation, answer: Rsvp) {
        if self.calendar.invites.checking.contains(&account) || self.busy.is_some() {
            return;
        }
        let key = invite.event.id.clone();
        self.run_with_result(
            L::Working,
            move |e| e.respond_to_invitation(account, &invite, answer),
            move |s, result| {
                let list = &mut s.calendar.invites;
                match result {
                    Ok(receipt) => {
                        if let Some(items) = list.rows.get_mut(&account) {
                            items.retain(|i| i.event.id != key);
                        }
                        list.warnings.remove(&account);
                        if let Some(note) = receipt.warning {
                            list.warnings.insert(account, note);
                        }
                        s.mirror_calendar_edit();
                        s.reload_calendar();
                    }
                    Err(e) => {
                        if matches!(e, MailError::CalendarConsent(_)) {
                            s.calendar.reconnect_calendar = Some(account);
                        }
                        list.warnings.insert(account, e.to_string());
                    }
                }
            },
        );
    }
}
fn close(s: &mut State) {
    s.calendar.invites.open = false;
}
pub(crate) fn overlay(s: &State, p: Palette, [width, height]: [f32; 2], root: El) -> El {
    let inbox = &s.calendar.invites;
    if !inbox.open {
        return root;
    }
    let header = row()
        .w_full()
        .gap(6.)
        .center_y()
        .child(
            label(L::CalendarInbox.get(), HEADING, p.ink)
                .grow(1.)
                .min_w(0.)
                .wrap(),
        )
        .child(
            icon_button(p, "refresh-invitations", L::Refresh, &REFRESH, |s| {
                s.check_invitations(true)
            })
            .disabled(!inbox.checking.is_empty() || s.busy.is_some()),
        )
        .child(icon_button(p, "close-invitations", L::CloseInbox, &CLOSE, close).autofocus());
    let mut content = col().w_full().min_w(0.).gap(12.);
    if !inbox.checking.is_empty() {
        content = content.child(label(L::CheckingInvites.get(), META, p.muted));
    }
    let mut ordered: Vec<_> = inbox
        .rows
        .iter()
        .flat_map(|(id, items)| items.iter().map(move |i| (*id, i)))
        .collect();
    ordered.sort_by_key(|(_, i)| {
        (
            i.event.when.days().0,
            match i.event.when {
                When::Timed { start, .. } => Some(start),
                _ => None,
            },
        )
    });
    if ordered.is_empty() && inbox.checking.is_empty() && inbox.warnings.is_empty() {
        content = content.child(label(L::NoInvites.get(), NAV, p.muted).py(16.));
    }
    let email = |id| {
        s.accounts
            .iter()
            .find(|a| a.id == id)
            .map_or("", |a| &a.email)
    };
    for (id, warning) in &inbox.warnings {
        content = content
            .child(label(format!("{} · {warning}", email(*id)), META, p.warning).wrap_anywhere());
        if s.calendar.reconnect_calendar == Some(*id) {
            let id = *id;
            content = content.child(button(
                p,
                "reconnect-invitations",
                L::Reconnect,
                false,
                move |s| {
                    s.run(
                        L::Browser,
                        move |e| e.reconnect(id),
                        |s, ()| {
                            s.calendar.reconnect_calendar = None;
                            s.check_invitations(true);
                        },
                    );
                },
            ));
        }
    }
    for (account, invite) in ordered {
        let event = &invite.event;
        let (start, exclusive_end) = event.when.days();
        let end = exclusive_end.pred_opt().unwrap_or(start);
        let day = |d: chrono::NaiveDate| {
            d.format_localized("%a, %e %b %Y", calendar_locale())
                .to_string()
        };
        let mut when = day(start);
        if start != end {
            when = format!("{when} – {}", day(end));
        }
        let mut item = col()
            .w_full()
            .min_w(0.)
            .gap(6.)
            .py(10.)
            .border_sides([1., 0., 0., 0.], p.rule)
            .child(label(title_of(event), NAV_ON, p.ink).wrap())
            .child(label(format!("{when} · {}", clock(event)), NAV, p.ink).wrap())
            .child(
                label(
                    format!("{}  →  {}", invite.organizer, email(account)),
                    META,
                    p.muted,
                )
                .wrap_anywhere(),
            );
        if !event.location.is_empty() {
            item = item.child(label(&event.location, META, p.muted).wrap_anywhere());
        }
        let mut actions = row().w_full().gap(6.).flex_wrap();
        for (text, answer, slug) in [
            (L::AcceptInvite, Rsvp::Accept, "accept"),
            (L::MaybeInvite, Rsvp::Tentative, "maybe"),
            (L::DeclineInvite, Rsvp::Decline, "decline"),
        ] {
            let invite = invite.clone();
            actions = actions.child(
                button(
                    p,
                    &format!("invite-{account}-{}-{slug}", invite.event.id),
                    text,
                    answer == Rsvp::Accept,
                    move |s| s.answer_invite(account, invite.clone(), answer),
                )
                .disabled(inbox.checking.contains(&account) || s.busy.is_some()),
            );
        }
        content = content.child(item.child(actions));
    }
    let card = col()
        .key("calendar-inbox-dialog")
        .role("dialog")
        .label(L::CalendarInbox.get())
        .w((width - 28.).clamp(1., 550.))
        .max_h((height - 34.).max(1.))
        .min_h(0.)
        .padding(17.)
        .gap(8.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .hit()
        .light_dismiss(close)
        .focus_return("calendar-inbox")
        .child(header)
        .child(scroll(content));
    root.child(
        col()
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .center()
            .fill(Color::BLACK.alpha(0.35))
            .child(card),
    )
}

pub(crate) fn scene(s: &mut State) {
    crate::scenes::calendar(s);
    let account = s.accounts[0].id;
    let mut event = s.calendar.events[0].1.clone();
    event.id = "studio-review".into();
    event.title = "Studio review".into();
    s.calendar.invites.rows.insert(
        account,
        vec![Invitation {
            event,
            attendee: s.accounts[0].email.clone(),
            organizer: "avery@example.org".into(),
            revision: "1".into(),
        }],
    );
    s.calendar.invites.open = true;
}
