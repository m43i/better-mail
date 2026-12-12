use super::{
    actions,
    editor::{EventForm, frequency_label},
    views::clock,
};
use crate::{i18n::Label as L, state::State, ui::components::*};
use mail_core::{
    Uuid,
    calendar::{Appointment, MeetingLink, When, find_meeting_link},
};
use mail_engine::LocalAppointment;
use rune::{El, TextStyle, Tx, col, el, icon, row};

glyph!(VIDEO, "M3 7h12v10H3z M15 10.5l6-3.5v10l-6-3.5");
glyph!(COPY_LINK, "M8 8h12v13H8z M15 5V3H4v13h1");

/// The join button for an appointment's meeting link, its address and a copy control.
fn meeting(p: Palette, link: &MeetingLink) -> El {
    let name = L::JoinMeeting
        .get()
        .replace("{service}", super::views::service_name(link.service));
    let join = link.url.clone();
    let copy = link.url.clone();
    row()
        .key("event-meeting")
        .w_full()
        .gap(10.)
        .center_y()
        .child(
            row()
                .key("join-meeting")
                .h(32.)
                .px(12.)
                .gap(7.)
                .center()
                .radius(7.)
                .fill(p.accent)
                .hover(p.accent.mix(rune::Color::WHITE, 0.1))
                .press(rune::Color::BLACK.alpha(0.08))
                .child(icon(&VIDEO, 16.).color(p.on_accent))
                .child(label(&name, TextStyle::new(14., 600.), p.on_accent))
                .label(&name)
                .role("button")
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Err(e) = tx.open_url(&join) {
                        s.notice = e.to_string();
                    }
                }),
        )
        .child(
            label(&link.url, META, p.muted)
                .key("meeting-address")
                .grow(1.)
                .min_w(0.)
                .truncate()
                .selectable(true)
                .help(&link.url),
        )
        .child(
            row()
                .key("copy-meeting-link")
                .size(28., 28.)
                .radius(6.)
                .center()
                .hover(p.hover)
                .press(p.line)
                .child(icon(&COPY_LINK, 15.).color(p.muted))
                .label(L::CopyMeetingLink.get())
                .help(L::CopyMeetingLink.get())
                .role("button")
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(copy.clone())),
        )
}

pub(super) fn view(s: &State, p: Palette, source: Option<Uuid>, event: &Appointment) -> El {
    let source_name = super::views::calendar_name(s, source, event);
    let (first, end) = event.when.days();
    let last = end.pred_opt().unwrap_or(first);
    let day = |d: chrono::NaiveDate| {
        d.format_localized("%a, %-d %b %Y", crate::i18n::calendar_locale())
            .to_string()
    };
    let date = if first == last {
        day(first)
    } else {
        format!("{} – {}", day(first), day(last))
    };
    let mut card = col()
        .w_full()
        .max_w(448.)
        .padding(22.)
        .gap(12.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .child(
            row()
                .gap(7.)
                .center_y()
                .child(dot(super::views::event_color(s, source, event, p), 8.))
                .child(label(source_name, META, p.muted).min_w(0.).truncate()),
        )
        .child(label(&event.title, TITLE, p.ink).wrap())
        .child(label(format!("{date} · {}", clock(event)), BODY, p.ink).wrap());
    if let Some(minutes) = event.scheduling.alert {
        card = card.child(
            row()
                .gap(7.)
                .center_y()
                .child(icon(&CLOCK, 15.).color(p.muted))
                .child(label(super::editor::alert_label(minutes), NAV, p.muted)),
        );
    }
    if let Some(host) = &event.scheduling.organizer {
        card = card.child(
            label(format!("{} · {host}", L::EventHost.get()), META, p.muted)
                .selectable(true)
                .wrap_anywhere(),
        );
    }
    let master = LocalAppointment::master_id(&event.id);
    let record = source
        .is_none()
        .then(|| s.calendar.local_records.get(master))
        .flatten();
    let place = event.place();
    if !place.is_empty() {
        card = card.child(label(&place, BODY, p.muted).wrap_anywhere());
    }
    // An on-device appointment's notes may hold the link when its location names the room.
    let link = event
        .meeting_link()
        .or_else(|| record.and_then(|r| find_meeting_link(&r.notes)));
    if let Some(link) = link {
        card = card.child(meeting(p, &link));
    }
    if let Some(map) = super::place_map::view(s, p, &place) {
        card = card.child(map);
    }
    card = card.children(super::invites::pending(s, p, source, event));
    if !event.scheduling.guests.is_empty() {
        card = card.child(guests(s, p, event));
    }
    let series = record.and_then(|r| r.recurrence.as_ref());
    if let Some(rule) = series {
        let mut description = frequency_label(Some(rule.frequency)).get().to_owned();
        if let Some(last) = rule.until {
            description = format!("{description} {} {last}", L::CalendarUntil.get());
        }
        if matches!(event.when, When::Timed { .. }) {
            description = format!("{description} · {}", rule.timezone);
        }
        card = card.child(label(description, META, p.muted).wrap());
    }
    if let Some(record) = record
        && !record.notes.trim().is_empty()
    {
        card = card.child(el().w_full().h(1.).fill(p.line)).child(
            label(&record.notes, BODY, p.ink)
                .wrap_anywhere()
                .selectable(true),
        );
    }
    card = card.child(crate::ui::tags::tag_field(
        s,
        p,
        &mail_engine::tags::TagTarget::appointment(source, &event.id),
        "event",
    ));
    let confirm = s
        .calendar
        .delete_prompt
        .as_ref()
        .is_some_and(|(owner, id)| *owner == source && id == &event.id);
    if confirm {
        let question = if series.is_some() {
            L::ConfirmSeriesDelete
        } else {
            L::ConfirmEventDelete
        };
        let action = if series.is_some() {
            L::DeleteSeries
        } else {
            L::Delete
        };
        let id = event.id.clone();
        card = card
            .child(label(question.get(), STRONG, p.ink).wrap())
            .child(
                row()
                    .gap(6.)
                    .child(button(p, "cancel-calendar-delete", L::Cancel, false, |s| {
                        s.calendar.delete_prompt = None
                    }))
                    .child(button(
                        p,
                        "confirm-calendar-delete",
                        action,
                        true,
                        move |s| {
                            s.calendar.delete_prompt = None;
                            if let Some(account) = source {
                                s.delete_cloud_event(account, id.clone());
                                return;
                            }
                            let master = LocalAppointment::master_id(&id).to_owned();
                            s.run(
                                L::Working,
                                move |e| e.remove_appointment(&master),
                                |s, ()| {
                                    s.calendar.detail = None;
                                    s.mirror_calendar_edit();
                                    s.reload_calendar();
                                },
                            );
                        },
                    )),
            );
    } else {
        let mut buttons = row()
            .gap(6.)
            .center_y()
            .child(icon_button(p, "back-calendar", L::Back, &CLOSE, |s| {
                s.calendar.detail = None;
                s.calendar.delete_prompt = None;
                s.notice.clear();
            }))
            .child(el().grow(1.));
        if s.can_edit_appointment(source, event) {
            let edit = move |s: &mut State| {
                let Some((source, event)) = &s.calendar.detail else {
                    return;
                };
                let mut form = if let (None, Some(master)) = (
                    source,
                    s.calendar
                        .local_records
                        .get(LocalAppointment::master_id(&event.id)),
                ) {
                    EventForm::edit_local(master)
                } else {
                    EventForm::edit(event)
                };
                form.source = *source;
                s.calendar.editor = Some(form);
                s.notice.clear();
            };
            buttons = buttons.child(if series.is_some() {
                button(p, "edit-event", L::EditSeries, false, edit)
            } else {
                icon_button(p, "edit-event", L::Edit, &PEN, edit)
            });
            let id = event.id.clone();
            buttons = buttons.child(icon_button(
                p,
                "delete-event",
                if series.is_some() {
                    L::DeleteSeries
                } else {
                    L::Delete
                },
                &TRASH,
                move |s| s.calendar.delete_prompt = Some((source, id.clone())),
            ));
        }
        card = card.child(buttons);
    }
    card.child(actions::reconnect(s, p, source))
        .child(notice(s, p))
}

fn guests(s: &State, p: Palette, event: &Appointment) -> El {
    use crate::ui::tags::{tag_color, tinted_ink};
    use mail_core::invitations::Rsvp;
    let guests = &event.scheduling.guests;
    let accepted = guests
        .iter()
        .filter(|g| g.reply == Some(Rsvp::Accept))
        .count();
    let mut list = col()
        .key("event-guests-list")
        .gap(8.)
        .w_full()
        .pt(10.)
        .border_sides([1., 0., 0., 0.], p.rule)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(
                    label(L::Guests.get(), NAV_ON, p.ink)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(label(
                    format!("{accepted}/{} · {}", guests.len(), L::Accepted.get()),
                    META,
                    p.muted,
                ))
                .child(
                    icon_button(
                        p,
                        "refresh-guests",
                        L::Refresh,
                        &REFRESH,
                        State::reload_calendar,
                    )
                    .disabled(s.calendar.pending > 0 || s.busy.is_some()),
                ),
        );
    for guest in guests {
        let (reply, color) = match guest.reply {
            Some(Rsvp::Accept) => (
                L::Accepted,
                tag_color(mail_engine::tags::TagColor::Green, p),
            ),
            Some(Rsvp::Tentative) => (L::Tentative, p.warning),
            Some(Rsvp::Decline) => (L::Declined, p.danger),
            None => (L::AwaitingReply, p.muted),
        };
        let mut person = col().grow(1.).min_w(0.);
        if !guest.name.is_empty() {
            person = person.child(label(&guest.name, NAV, p.ink).truncate());
        }
        list = list.child(
            row()
                .key(format!("guest-{}", guest.email))
                .w_full()
                .gap(8.)
                .center_y()
                .child(
                    person.child(
                        label(
                            &guest.email,
                            if guest.name.is_empty() { NAV } else { META },
                            if guest.name.is_empty() {
                                p.ink
                            } else {
                                p.muted
                            },
                        )
                        .selectable(true)
                        .truncate()
                        .help(&guest.email),
                    ),
                )
                .child(dot(color, 7.))
                .child(label(reply.get(), META, tinted_ink(color, p))),
        );
    }
    list
}
