//! The day overview: what today still holds, shown on the Mail page while no message is open,
//! and the one-line reminder of an appointment that is about to start, above the message list.
use super::{
    Period, agenda,
    timeline::span_on,
    views::{VIDEO, clock, event_color, event_hint, event_key, is_past, title_of, where_of},
    visible_in,
};
use crate::{
    i18n::{Label as L, calendar_locale},
    state::State,
    ui::components::*,
};
use chrono::{DateTime, Local, Timelike, Utc};
use mail_core::{
    Uuid,
    calendar::{Appointment, MeetingLink, When, find_meeting_link},
};
use rune::{El, TextStyle, Tx, col, el, icon, row};

const DAY_TITLE: TextStyle = TextStyle::new(25., 650.).lh(32.);
const NEXT_TITLE: TextStyle = TextStyle::new(17., 650.).lh(24.);
const ROW_TIME: TextStyle = TextStyle::new(13., 600.).features("'tnum' 1");

/// An appointment is announced above the list from this many minutes before it starts until
/// this many minutes after.
const ANNOUNCED: (i64, i64) = (15, 10);

type Entry = (Option<Uuid>, Appointment);

fn start_of(e: &Appointment) -> Option<DateTime<Utc>> {
    match e.when {
        When::Timed { start, .. } => Some(start),
        When::AllDay { .. } => None,
    }
}

/// How soon an appointment starts: whole minutes, rounded up, or 0 once it runs.
fn minutes_until(start: DateTime<Utc>, now: DateTime<Utc>) -> i64 {
    ((start - now).num_seconds() + 59).div_euclid(60).max(0)
}

fn soon(minutes: i64) -> String {
    if minutes == 0 {
        L::HappeningNow.get().to_owned()
    } else {
        let minutes = u32::try_from(minutes).unwrap_or(u32::MAX);
        L::StartsIn
            .get()
            .replace("{time}", &agenda::duration(minutes))
    }
}

impl State {
    /// Today's appointments that are not over, all-day ones first, then by start. Hidden
    /// calendars and tags stay hidden; the calendar's search does not apply here.
    fn rest_of_today(&self) -> Vec<&Entry> {
        let mut entries: Vec<_> = self
            .calendar
            .on_today()
            .filter(|(source, e)| {
                !is_past(e) && visible_in(&self.calendar.preferences, &self.tags.book, *source, e)
            })
            .collect();
        entries.sort_by_key(|(_, e)| start_of(e));
        entries
    }

    /// The link to join an appointment, from its own data or an on-device one's notes.
    pub(super) fn join_link(&self, e: &Appointment) -> Option<MeetingLink> {
        e.meeting_link().or_else(|| {
            self.calendar
                .local_record(&e.id)
                .and_then(|r| find_meeting_link(&r.notes))
        })
    }

    fn open_today(&mut self, entry: Option<Entry>) {
        self.visit_calendar(Local::now().date_naive(), self.calendar.period);
        self.calendar.detail = entry;
    }
}

/// Joins a meeting in the browser or its app.
fn join(p: Palette, key: &str, link: &MeetingLink, primary: bool) -> El {
    let spoken = L::JoinMeeting
        .get()
        .replace("{service}", super::views::service_name(link.service));
    let url = link.url.clone();
    let ink = if primary { p.on_accent } else { p.ink };
    let fill = if primary { p.accent } else { p.hover };
    row()
        .key(key)
        .h(32.)
        .px(11.)
        .gap(7.)
        .center()
        .radius(8.)
        .fill(fill)
        .hover(fill.mix(p.ink, 0.1))
        .label(&spoken)
        .help(spoken)
        .role("button")
        .focusable(true)
        .cursor(rune::Cursor::Pointer)
        .child(icon(&VIDEO, 15.).color(ink))
        .child(label(L::Join.get(), NAV_ON, ink))
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if let Err(e) = tx.open_url(&url) {
                s.notice = e.to_string();
            }
        })
}

/// Who or where, in a line.
fn detail_of(e: &Appointment) -> String {
    let place = where_of(e);
    if !place.is_empty() {
        return place;
    }
    e.scheduling
        .guests
        .iter()
        .map(|g| if g.name.is_empty() { &g.email } else { &g.name })
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ")
}

/// The next timed appointment, large enough to find at a glance.
fn next_card(s: &State, p: Palette, entry: &Entry, start: DateTime<Utc>) -> El {
    let (source, e) = entry;
    let mut text = col().grow(1.).min_w(0.).gap(3.).child(
        label(
            format!("{} · {}", soon(minutes_until(start, Utc::now())), clock(e)),
            META,
            p.muted,
        )
        .truncate(),
    );
    text = text.child(label(title_of(e), NEXT_TITLE, p.ink).wrap().max_lines(2));
    let detail = detail_of(e);
    if !detail.is_empty() {
        text = text.child(label(detail, META, p.muted).truncate());
    }
    let open = entry.clone();
    row()
        .key("overview-next")
        .w_full()
        .gap(12.)
        .pr(14.)
        .center_y()
        .radius(10.)
        .fill(p.card)
        .border(1., p.line)
        .child(
            press(
                row()
                    .grow(1.)
                    .min_w(0.)
                    .px(14.)
                    .py(13.)
                    .gap(13.)
                    .center_y()
                    .radius(10.)
                    .hover(p.hover)
                    .child(
                        el().w(4.)
                            .h(46.)
                            .radius(2.)
                            .fill(event_color(s, *source, e, p)),
                    )
                    .child(text),
                "overview-next-open",
                &event_hint(s, *source, e),
                move |s| s.open_today(Some(open.clone())),
            )
            .w(0.)
            .grow(1.),
        )
        .children(
            s.join_link(e)
                .map(|link| join(p, "overview-join", &link, true)),
        )
}

fn later_row(s: &State, p: Palette, entry: &Entry) -> El {
    let (source, e) = entry;
    let day = Local::now().date_naive();
    let key = event_key(*source, e, day);
    let start = match start_of(e) {
        Some(start) => start.with_timezone(&Local).format("%H:%M").to_string(),
        None => L::AllDay.get().to_owned(),
    };
    let detail = detail_of(e);
    let open = entry.clone();
    let text = col()
        .grow(1.)
        .min_w(0.)
        .gap(2.)
        .child(label(title_of(e), NAV_ON, p.ink).truncate())
        .children((!detail.is_empty()).then(|| label(detail, META, p.muted).truncate()));
    row()
        .w_full()
        .gap(8.)
        .center_y()
        .child(
            press(
                row()
                    .grow(1.)
                    .min_w(0.)
                    .px(8.)
                    .py(7.)
                    .gap(11.)
                    .center_y()
                    .radius(8.)
                    .hover(p.hover)
                    .child(label(start, ROW_TIME, p.muted).min_w(46.))
                    .child(
                        el().w(3.)
                            .h(30.)
                            .radius(1.5)
                            .fill(event_color(s, *source, e, p)),
                    )
                    .child(text),
                format!("overview-{key}"),
                &event_hint(s, *source, e),
                move |s| s.open_today(Some(open.clone())),
            )
            .w(0.)
            .grow(1.),
        )
        .children(
            s.join_link(e)
                .map(|link| join(p, &format!("overview-join-{key}"), &link, false)),
        )
}

fn heading(p: Palette, name: L) -> El {
    label(name.get(), CAPTION, p.muted)
        .role("heading")
        .px(8.)
        .pt(8.)
}

/// Today's date, the next appointment with its way in, the rest of the day and the reminders
/// that are due. `lead` comes above, such as that Power through is done.
pub(crate) fn view(s: &State, p: Palette, lead: Option<El>) -> El {
    let now = Local::now();
    let entries = s.rest_of_today();
    let next = entries
        .iter()
        .position(|(_, e)| start_of(e).is_some())
        .and_then(|at| Some((at, start_of(&entries[at].1)?)));
    let spans: Vec<_> = entries
        .iter()
        .filter_map(|(_, e)| span_on(&e.when, now.date_naive()).map(|(a, b, ..)| (a, b)))
        .collect();
    let summary = if entries.is_empty() {
        L::NoMoreToday.get().to_owned()
    } else {
        let minute = now.hour() * 60 + now.minute();
        agenda::summary(entries.len(), &spans, Some(minute))
    };
    let title = now
        .format_localized(L::DayHeading.get(), calendar_locale())
        .to_string();
    let mut body = col()
        .key("day-overview")
        .w_full()
        .max_w(620.)
        .px(28.)
        .py(26.)
        .gap(8.)
        .children(lead)
        .child(
            row()
                .w_full()
                .gap(8.)
                .pb(8.)
                .child(
                    col()
                        .grow(1.)
                        .min_w(0.)
                        .gap(2.)
                        .child(label(title, DAY_TITLE, p.ink).wrap())
                        .child(label(summary, NAV, p.muted).wrap()),
                )
                .child(icon_button(
                    p,
                    "overview-calendar",
                    L::Calendar,
                    &CALENDAR,
                    |s| s.open_today(None),
                )),
        );
    if let Some((at, start)) = next {
        body = body.child(next_card(s, p, entries[at], start));
    }
    let rest: Vec<_> = entries
        .iter()
        .enumerate()
        .filter(|(n, _)| next.is_none_or(|(at, _)| at != *n))
        .map(|(_, entry)| *entry)
        .collect();
    if !rest.is_empty() {
        body = body.child(heading(p, L::Today));
        for entry in rest {
            body = body.child(later_row(s, p, entry));
        }
    }
    body = body.child(crate::reminders::overview(s, p));
    scroll(col().w_full().items_center().child(body)).grow(1.)
}

/// One line about an appointment that is about to start or has just begun, with the way in.
pub(crate) fn announcement(s: &State, p: Palette) -> Option<El> {
    let now = Utc::now();
    let (entry, start) = s.rest_of_today().into_iter().find_map(|entry| {
        let start = start_of(&entry.1)?;
        let until = (start - now).num_minutes();
        (until <= ANNOUNCED.0 && until >= -ANNOUNCED.1).then_some((entry, start))
    })?;
    let (source, e) = entry;
    let open = entry.clone();
    Some(
        row()
            .key("next-appointment")
            .w_full()
            .pr(6.)
            .gap(6.)
            .center_y()
            .radius(9.)
            .border(1., p.line)
            .child(
                press(
                    row()
                        .grow(1.)
                        .min_w(0.)
                        .pl(12.)
                        .py(6.)
                        .gap(10.)
                        .center_y()
                        .radius(9.)
                        .hover(p.hover)
                        .child(
                            el().w(3.)
                                .h(28.)
                                .radius(1.5)
                                .fill(event_color(s, *source, e, p)),
                        )
                        .child(
                            col()
                                .grow(1.)
                                .min_w(0.)
                                .child(label(title_of(e), NAV_ON, p.ink).truncate())
                                .child(
                                    label(soon(minutes_until(start, now)), META, p.muted)
                                        .truncate(),
                                ),
                        ),
                    "next-appointment-open",
                    &event_hint(s, *source, e),
                    move |s| s.open_today(Some(open.clone())),
                )
                .w(0.)
                .grow(1.),
            )
            .children(
                s.join_link(e)
                    .map(|link| join(p, "next-appointment-join", &link, true)),
            ),
    )
}

/// Today with an online meeting in eight minutes, two more appointments and due reminders.
pub(crate) fn scene(s: &mut State) {
    use mail_engine::reminders::Reminder;
    crate::scenes::focus_returns(s);
    s.clear_reader();
    let now = Utc::now();
    let account = Some(s.accounts[0].id);
    // Just before midnight the meeting has begun instead, so it stays today's.
    let ahead = now.with_timezone(&Local) + chrono::Duration::minutes(8);
    let soon = if ahead.date_naive() == Local::now().date_naive() {
        8
    } else {
        -1
    };
    let timed = |id: &str, title: &str, place: &str, from: i64, minutes: i64| {
        let start = now + chrono::Duration::minutes(from);
        Appointment {
            calendar_id: None,
            id: id.into(),
            title: title.into(),
            location: place.into(),
            scheduling: Default::default(),
            meeting: None,
            when: When::Timed {
                start,
                end: start + chrono::Duration::minutes(minutes),
            },
        }
    };
    s.calendar.period = Period::Month;
    s.calendar.events = vec![
        (
            account,
            timed(
                "next",
                "Cover review",
                "https://meet.google.com/rju-wrdr-oeo",
                soon,
                30,
            ),
        ),
        (
            None,
            timed("visit", "Printer visit", "Hafenstraße 12", 20, 60),
        ),
        (
            account,
            timed("call", "Studio call", "https://zoom.us/j/123456789", 45, 45),
        ),
    ];
    let today = Local::now().date_naive();
    s.reminders.book.items = vec![
        Reminder {
            id: Uuid::from_u128(81),
            title: "Send the signed contract".into(),
            date: today.pred_opt(),
            ..Default::default()
        },
        Reminder {
            id: Uuid::from_u128(82),
            title: "Check the captions on pages 6 to 8".into(),
            date: Some(today),
            ..Default::default()
        },
    ];
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn minutes_round_up_until_an_appointment_starts() {
        let now = Utc::now();
        assert_eq!(minutes_until(now + Duration::seconds(61), now), 2);
        assert_eq!(minutes_until(now + Duration::seconds(60), now), 1);
        assert_eq!(minutes_until(now + Duration::seconds(1), now), 1);
        assert_eq!(minutes_until(now, now), 0);
        assert_eq!(minutes_until(now - Duration::minutes(5), now), 0);
    }
}
