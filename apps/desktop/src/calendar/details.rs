use super::{
    actions,
    editor::{EventForm, frequency_label},
    views::{VIDEO, clock},
};
use crate::{i18n::Label as L, state::State, ui::components::*};
use mail_core::{
    Uuid,
    calendar::{Appointment, MeetingLink, When, find_meeting_link},
};
use mail_engine::LocalAppointment;
use rune::{El, TextStyle, Tx, col, el, icon, row};

glyph!(COPY_LINK, "M8 8h12v13H8z M15 5V3H4v13h1");
glyph!(
    PIN,
    "M12 21s-6.5-5.6-6.5-11a6.5 6.5 0 0 1 13 0c0 5.4-6.5 11-6.5 11z M12 7.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5"
);
glyph!(
    REPEAT,
    "M4 11V9a3 3 0 0 1 3-3h12l-3-3 M20 13v2a3 3 0 0 1-3 3H5l3 3"
);
const DETAIL_TITLE: TextStyle = TextStyle::new(24., 700.).lh(30.);
const SUMMARY_VALUE: TextStyle = TextStyle::new(14.5, 600.);
const FIELD: TextStyle = TextStyle::new(13.5, 450.);

/// The meeting link card: the address in a read-only field with a copy control, and the join
/// button beside the card's title, or under the address when the card is narrow.
fn meeting(p: Palette, link: &MeetingLink, narrow: bool) -> El {
    let name = L::JoinMeeting
        .get()
        .replace("{service}", super::views::service_name(link.service));
    let join = link.url.clone();
    let copy = link.url.clone();
    let join = row()
        .key("join-meeting")
        .h(if narrow { 38. } else { 32. })
        .px(12.)
        .gap(7.)
        .center()
        .radius(8.)
        .fill(p.accent)
        .hover(p.accent.mix(rune::Color::WHITE, 0.1))
        .press(rune::Color::BLACK.alpha(0.08))
        .child(icon(&VIDEO, 16.).color(p.on_accent))
        .child(label(&name, TextStyle::new(13.5, 600.), p.on_accent))
        .label(&name)
        .role("button")
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if let Err(e) = tx.open_url(&join) {
                s.notice = e.to_string();
            }
        });
    let field = row()
        .grow(1.)
        .min_w(0.)
        .h(38.)
        .px(12.)
        .center_y()
        .radius(8.)
        .fill(p.bg)
        .border(1., p.line)
        .child(
            label(&link.url, FIELD, p.muted)
                .key("meeting-address")
                .grow(1.)
                .min_w(0.)
                .truncate()
                .selectable(true)
                .help(&link.url),
        );
    let copy = row()
        .key("copy-meeting-link")
        .size(38., 38.)
        .radius(8.)
        .center()
        .fill(p.card)
        .border(1., p.line)
        .hover(p.hover)
        .press(p.line)
        .child(icon(&COPY_LINK, 16.).color(p.ink))
        .label(L::CopyMeetingLink.get())
        .help(L::CopyMeetingLink.get())
        .role("button")
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .on_press(move |_: &mut State, tx: &mut Tx| tx.copy(copy.clone()));
    let address = row().w_full().gap(8.).center_y().child(field).child(copy);
    if narrow {
        section_card(p, "event-meeting", L::MeetingLink.get(), None)
            .child(address)
            .child(join.w_full())
    } else {
        section_card(p, "event-meeting", L::MeetingLink.get(), Some(join)).child(address)
    }
}

/// How many people an appointment invites and how they replied.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct GuestSummary {
    pub people: usize,
    pub accepted: usize,
    pub maybe: usize,
    pub declined: usize,
    pub pending: usize,
}

impl GuestSummary {
    pub(super) fn of(guests: &[mail_core::calendar::Guest]) -> Self {
        use mail_core::invitations::Rsvp;
        let mut summary = Self {
            people: guests.len(),
            ..Self::default()
        };
        for guest in guests {
            match guest.reply {
                Some(Rsvp::Accept) => summary.accepted += 1,
                Some(Rsvp::Tentative) => summary.maybe += 1,
                Some(Rsvp::Decline) => summary.declined += 1,
                None => summary.pending += 1,
            }
        }
        summary
    }

    /// "4 people", then the replies that have someone, as "3 accepted · 1 pending".
    pub(super) fn lines(&self) -> (String, String) {
        let people = if self.people == 1 {
            L::OneGuestPerson.get().to_owned()
        } else {
            L::GuestPeople
                .get()
                .replace("{count}", &self.people.to_string())
        };
        let replies = [
            (self.accepted, L::GuestsAccepted),
            (self.maybe, L::GuestsMaybe),
            (self.declined, L::GuestsDeclined),
            (self.pending, L::GuestsPending),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, name)| name.get().replace("{count}", &count.to_string()))
        .collect::<Vec<_>>()
        .join(" · ");
        (people, replies)
    }
}

/// One column of the summary row: a caption, the value and a quieter line beneath. `spoken` is
/// the value as text, for its accessible name.
fn summary_column(
    p: Palette,
    key: &str,
    caption: L,
    (value, spoken): (El, &str),
    detail: String,
) -> El {
    let name = [caption.get(), spoken, &detail]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    col()
        .key(key)
        .role("group")
        .label(name)
        .w(0.)
        .grow(1.)
        .min_w(0.)
        .gap(3.)
        .child(label(caption.get(), META, p.muted).truncate())
        .child(value)
        .children((!detail.is_empty()).then(|| {
            label(&detail, META, p.muted)
                .wrap_anywhere()
                .selectable(true)
                .help(detail)
        }))
}

/// The day the summary names and the line beneath it: the clock times, or for an appointment
/// spanning days where it ends, with the end's year when it falls in another year.
fn when_lines(event: &Appointment) -> (chrono::NaiveDate, String) {
    use chrono::{Datelike, Local};
    let locale = crate::i18n::calendar_locale();
    let (first, end) = event.when.days();
    let last = end.pred_opt().unwrap_or(first);
    if first == last {
        return (first, clock(event));
    }
    match event.when {
        When::Timed { start, end } => {
            let (start, end) = (start.with_timezone(&Local), end.with_timezone(&Local));
            let until = if end.year() == start.year() {
                "%a %-d %b, %H:%M"
            } else {
                "%a %-d %b %Y, %H:%M"
            };
            (
                first,
                format!(
                    "{} – {}",
                    start.format("%H:%M"),
                    end.format_localized(until, locale)
                ),
            )
        }
        When::AllDay { .. } => {
            let day = |d: chrono::NaiveDate, year: bool| {
                d.format_localized(if year { "%-d %b %Y" } else { "%-d %b" }, locale)
                    .to_string()
            };
            let year = first.year() != last.year();
            (
                first,
                L::DateSpan
                    .get()
                    .replace("{start}", &day(first, false))
                    .replace("{end}", &day(last, year)),
            )
        }
    }
}

/// Below this card width the summary's columns stack and the meeting and guest cards put
/// their controls under the text, so nothing essential is cut short.
pub(super) const NARROW_BELOW: f32 = 460.;

/// Date and time, organizer and guests side by side, divided by hairlines; stacked one under
/// another when the card is narrower than [`NARROW_BELOW`].
fn summary(p: Palette, event: &Appointment, width: f32) -> El {
    let locale = crate::i18n::calendar_locale();
    let stacked = width < NARROW_BELOW;
    let (date, time) = when_lines(event);
    let date_value = row()
        .gap(5.)
        .min_w(0.)
        .child(
            label(
                format!("{},", date.format_localized("%a %-d %b", locale)),
                SUMMARY_VALUE,
                p.ink,
            )
            .shrink()
            .truncate(),
        )
        .child(label(date.format("%Y").to_string(), SUMMARY_VALUE, p.muted));
    let spoken_date = date.format_localized("%A, %-d %B %Y", locale).to_string();
    let mut columns = vec![summary_column(
        p,
        "event-summary-when",
        L::DateAndTime,
        (date_value, &spoken_date),
        time,
    )];
    if let Some(host) = &event.scheduling.organizer {
        let name = event
            .scheduling
            .guests
            .iter()
            .find(|g| g.email.eq_ignore_ascii_case(host) && !g.name.is_empty())
            .map(|g| g.name.clone());
        let shown = name.clone().unwrap_or_else(|| host.clone());
        let value = row()
            .gap(6.)
            .center_y()
            .min_w(0.)
            .child(person_avatar(p, &shown, host, 20., p.card))
            .child(
                label(&shown, SUMMARY_VALUE, p.ink)
                    .grow(1.)
                    .min_w(0.)
                    .wrap_anywhere()
                    .selectable(true)
                    .help(host),
            );
        let detail = if name.is_some() {
            host.clone()
        } else {
            String::new()
        };
        columns.push(summary_column(
            p,
            "event-summary-organizer",
            L::EventHost,
            (value, &shown),
            detail,
        ));
    }
    if !event.scheduling.guests.is_empty() {
        let (people, replies) = GuestSummary::of(&event.scheduling.guests).lines();
        columns.push(summary_column(
            p,
            "event-summary-guests",
            L::Guests,
            (label(&people, SUMMARY_VALUE, p.ink).wrap(), &people),
            replies,
        ));
    }
    let mut line = if stacked {
        col().gap(12.)
    } else {
        row().gap(16.)
    }
    .key("event-summary")
    .w_full();
    for (i, column) in columns.into_iter().enumerate() {
        if i > 0 {
            line = line.child(if stacked {
                el().w_full().h(1.).fill(p.rule)
            } else {
                el().w(1.).h(46.).self_center().fill(p.rule)
            });
        }
        line = line.child(if stacked {
            column.w_full().grow(0.)
        } else {
            column
        });
    }
    line
}

/// A small line of detail with its glyph, such as the alert or the place.
fn fact(p: Palette, glyph: &'static rune::Icon, text: impl Into<String>) -> El {
    row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(icon(glyph, 15.).color(p.muted))
        .child(
            label(text, NAV, p.ink)
                .grow(1.)
                .min_w(0.)
                .wrap_anywhere()
                .selectable(true),
        )
}

/// `width` is the width of the card's content.
pub(super) fn view(
    s: &State,
    p: Palette,
    source: Option<Uuid>,
    event: &Appointment,
    width: f32,
) -> El {
    let source_name = super::views::calendar_name(s, source, event);
    let color = super::views::event_color(s, source, event, p);
    let title = super::views::title_of(event);
    let narrow = width < NARROW_BELOW;
    let close = |s: &mut State| {
        s.calendar.detail = None;
        s.calendar.delete_prompt = None;
        s.notice.clear();
    };
    let breadcrumb = row()
        .key("event-breadcrumb")
        .w_full()
        .gap(7.)
        .center_y()
        .child(dot(color, 8.))
        .child(
            label(source_name, META, p.muted)
                .min_w(0.)
                .shrink()
                .truncate(),
        )
        .child(icon(&ARROW, 12.).color(p.faint))
        .child(label(title, META, p.ink).min_w(0.).shrink().truncate())
        .child(el().grow(1.))
        .child(glyph_button(
            p,
            "back-calendar",
            L::Back,
            &CLOSE,
            28.,
            close,
        ));
    let mut card = col()
        .key("event-details-card")
        .w_full()
        .padding(24.)
        .pt(16.)
        .gap(16.)
        .radius(16.)
        .border(1., p.line)
        .fill(p.bg.mix(p.side, 0.5))
        .child(breadcrumb)
        .child(
            col()
                .w_full()
                .gap(10.)
                .child(label(title, DETAIL_TITLE, p.ink).wrap().selectable(true))
                .children(event.meeting_link().map(|link| {
                    row()
                        .key("event-service")
                        .self_start()
                        .h(28.)
                        .px(10.)
                        .gap(6.)
                        .center_y()
                        .radius(8.)
                        .border(1., p.line)
                        .fill(p.card)
                        .child(icon(&VIDEO, 14.).color(p.accent))
                        .child(label(super::views::service_name(link.service), META, p.ink))
                })),
        )
        .child(summary(p, event, width));
    let master = LocalAppointment::master_id(&event.id);
    let record = source
        .is_none()
        .then(|| s.calendar.local_records.get(master))
        .flatten();
    let series = record.and_then(|r| r.recurrence.as_ref());
    let mut facts = col().key("event-facts").w_full().gap(8.);
    let mut has_facts = false;
    if let Some(minutes) = event.scheduling.alert {
        facts = facts.child(fact(p, &CLOCK, super::editor::alert_label(minutes)));
        has_facts = true;
    }
    if let Some(rule) = series {
        let mut description = frequency_label(Some(rule.frequency)).get().to_owned();
        if let Some(last) = rule.until {
            description = format!("{description} {} {last}", L::CalendarUntil.get());
        }
        if matches!(event.when, When::Timed { .. }) {
            description = format!("{description} · {}", rule.timezone);
        }
        facts = facts.child(fact(p, &REPEAT, description));
        has_facts = true;
    }
    let place = event.place();
    if !place.is_empty() {
        facts = facts.child(fact(p, &PIN, &place));
        has_facts = true;
    }
    if has_facts {
        card = card.child(facts);
    }
    if let Some(map) = super::place_map::view(s, p, &place) {
        card = card.child(map);
    }
    card = card.children(super::invites::pending(s, p, source, event));
    // An on-device appointment's notes may hold the link when its location names the room.
    let link = event
        .meeting_link()
        .or_else(|| record.and_then(|r| find_meeting_link(&r.notes)));
    if let Some(link) = link {
        card = card.child(meeting(p, &link, narrow));
    }
    if !event.scheduling.guests.is_empty() {
        card = card.child(guests(s, p, event, narrow));
    }
    if let Some(record) = record
        && !record.notes.trim().is_empty()
    {
        card = card.child(
            section_card(p, "event-notes", L::EventNotes.get(), None).child(
                label(&record.notes, BODY, p.ink)
                    .wrap_anywhere()
                    .selectable(true),
            ),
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
    } else if s.can_edit_appointment(source, event) {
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
        let id = event.id.clone();
        card = card.child(
            row()
                .key("event-actions")
                .w_full()
                .gap(8.)
                .pt(14.)
                .center_y()
                .border_sides([1., 0., 0., 0.], p.rule)
                .child(icon_button(
                    p,
                    "delete-event",
                    if series.is_some() {
                        L::DeleteSeries
                    } else {
                        L::Delete
                    },
                    &TRASH,
                    move |s| s.calendar.delete_prompt = Some((source, id.clone())),
                ))
                .child(el().grow(1.))
                .child(button(
                    p,
                    "edit-event",
                    if series.is_some() {
                        L::EditSeries
                    } else {
                        L::Edit
                    },
                    false,
                    edit,
                )),
        );
    }
    card.child(actions::reconnect(s, p, source))
        .child(notice(s, p))
}

/// A guest's reply as a colored chip: accepted in green, maybe in the warning color, declined
/// in the danger color, and pending in yellow.
fn reply_chip(p: Palette, reply: Option<mail_core::invitations::Rsvp>) -> El {
    use crate::ui::tags::tag_color;
    use mail_core::invitations::Rsvp;
    use mail_engine::tags::TagColor;
    let (name, color) = match reply {
        Some(Rsvp::Accept) => (L::Accepted, tag_color(TagColor::Green, p)),
        Some(Rsvp::Tentative) => (L::Tentative, tag_color(TagColor::Orange, p)),
        Some(Rsvp::Decline) => (L::Declined, p.danger),
        None => (L::AwaitingReply, tag_color(TagColor::Yellow, p)),
    };
    status_chip(p, name.get(), color)
}

/// The guest list; a narrow card puts each reply under the guest so addresses keep their room.
fn guests(s: &State, p: Palette, event: &Appointment, narrow: bool) -> El {
    let refresh = icon_button(
        p,
        "refresh-guests",
        L::Refresh,
        &REFRESH,
        State::reload_calendar,
    )
    .disabled(s.calendar.pending > 0 || s.busy.is_some());
    let mut list = section_card(p, "event-guests-list", L::Guests.get(), Some(refresh));
    let host = event.scheduling.organizer.as_deref();
    for guest in &event.scheduling.guests {
        let named = !guest.name.is_empty();
        let mut name = row().gap(5.).min_w(0.).child(
            label(
                if named { &guest.name } else { &guest.email },
                NAV_ON,
                p.ink,
            )
            .shrink()
            .truncate(),
        );
        if host.is_some_and(|h| h.eq_ignore_ascii_case(&guest.email)) {
            name = name.child(label(format!("({})", L::EventHost.get()), NAV, p.muted));
        }
        let mut person = col().grow(1.).min_w(0.).gap(1.).child(name);
        if named {
            person = person.child(
                label(&guest.email, META, p.muted)
                    .selectable(true)
                    .truncate()
                    .help(&guest.email),
            );
        }
        let chip = reply_chip(p, guest.reply);
        let row = row()
            .key(format!("guest-{}", guest.email))
            .w_full()
            .gap(10.)
            .child(person_avatar(p, &guest.name, &guest.email, 34., p.card));
        list = list.child(if narrow {
            row.child(person.gap(4.).child(chip.self_start()))
        } else {
            row.center_y().child(person).child(chip)
        });
    }
    list
}

#[cfg(test)]
mod tests {
    use super::{GuestSummary, when_lines};
    use chrono::{Local, NaiveDate, TimeZone};
    use mail_core::calendar::{Appointment, Guest, When};

    fn timed(from: (i32, u32, u32, u32), to: (i32, u32, u32, u32)) -> Appointment {
        let at = |(y, m, d, h)| Local.with_ymd_and_hms(y, m, d, h, 0, 0).unwrap().to_utc();
        Appointment {
            calendar_id: None,
            id: "late".into(),
            title: "Late shift".into(),
            location: String::new(),
            scheduling: Default::default(),
            meeting: None,
            when: When::Timed {
                start: at(from),
                end: at(to),
            },
        }
    }

    #[test]
    fn an_appointment_past_midnight_should_show_when_it_starts_and_ends() {
        let event = timed((2026, 12, 15, 22), (2026, 12, 16, 2));
        assert_eq!(
            when_lines(&event),
            (
                NaiveDate::from_ymd_opt(2026, 12, 15).unwrap(),
                "22:00 – Wed 16 Dec, 02:00".to_owned()
            )
        );
    }

    #[test]
    fn an_appointment_into_the_new_year_should_name_the_year_it_ends() {
        let event = timed((2026, 12, 31, 22), (2027, 1, 1, 2));
        assert_eq!(when_lines(&event).1, "22:00 – Fri 1 Jan 2027, 02:00");
    }

    #[test]
    fn the_guest_summary_should_count_people_and_their_replies() {
        let guests = [
            Guest::new("mira@example.org".into(), "Mira".into(), "accepted"),
            Guest::new("lee@example.org".into(), "Lee".into(), "accepted"),
            Guest::new("ana@example.org".into(), "Ana".into(), "accepted"),
            Guest::new("sam@example.org".into(), String::new(), "needsAction"),
        ];
        let summary = GuestSummary::of(&guests);
        assert_eq!(
            summary,
            GuestSummary {
                people: 4,
                accepted: 3,
                pending: 1,
                ..GuestSummary::default()
            }
        );
        assert_eq!(
            summary.lines(),
            ("4 people".to_owned(), "3 accepted · 1 pending".to_owned())
        );
    }

    #[test]
    fn a_single_guest_should_read_as_one_person() {
        let guests = [Guest::new(
            "lee@example.org".into(),
            "Lee".into(),
            "declined",
        )];
        assert_eq!(
            GuestSummary::of(&guests).lines(),
            ("1 person".to_owned(), "1 declined".to_owned())
        );
    }
}
