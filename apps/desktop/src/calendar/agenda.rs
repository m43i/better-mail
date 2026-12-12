//! The selected day beside the month grid: how full it is, its all-day appointments, its
//! schedule in time order and the free working time between appointments.
use super::{
    EventForm, Period,
    timeline::span_on,
    views::{event_color, event_hint, event_key, title_of, where_of},
};
use crate::{
    i18n::{Label as L, calendar_locale},
    state::State,
    ui::{
        components::*,
        tags::{dark, tinted_ink},
    },
};
use chrono::{Local, NaiveDate, Timelike};
use mail_core::calendar::{Appointment, When};
use rune::{El, TextStyle, col, el, row};

pub(super) const WIDTH: f32 = 316.;
/// The working day free time is counted in, in minutes after midnight.
const WORK: (u32, u32) = (9 * 60, 18 * 60);
/// The day bar spans 08:00 to 20:00.
const BAR: (u32, u32) = (8 * 60, 20 * 60);
/// Gaps shorter than this aren't offered as free time: half an hour between meetings is a
/// breather, not a slot.
const SHORTEST_FREE: u32 = 45;
const DAY_TITLE: TextStyle = TextStyle::new(16., 650.);
const ROW_TIME: TextStyle = TextStyle::new(13., 600.).features("'tnum' 1");

/// A length such as 1h 30m.
pub(super) fn duration(minutes: u32) -> String {
    let (h, m) = (minutes / 60, minutes % 60);
    let label = match (h, m) {
        (0, _) => L::MinutesOnly,
        (_, 0) => L::HoursOnly,
        _ => L::HoursMinutes,
    };
    label
        .get()
        .replace("{h}", &h.to_string())
        .replace("{m}", &m.to_string())
}

fn hm(minutes: u32) -> String {
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

/// Merged busy minutes on `day`, from the visible timed appointments.
fn busy(spans: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut sorted = spans.to_vec();
    sorted.sort_unstable();
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (a, b) in sorted {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// Free stretches of the working day from `from` on, at least [`SHORTEST_FREE`] minutes long.
pub(super) fn free(spans: &[(u32, u32)], from: u32) -> Vec<(u32, u32)> {
    let mut gaps = Vec::new();
    let mut cursor = WORK.0.max(from);
    for (a, b) in busy(spans) {
        if a > cursor {
            gaps.push((cursor, a.min(WORK.1)));
        }
        cursor = cursor.max(b);
    }
    gaps.push((cursor, WORK.1));
    gaps.into_iter()
        .filter(|(a, b)| b > a && b - a >= SHORTEST_FREE)
        .collect()
}

/// "6 appointments · 4h booked · 3h 45m free", counting free time from `from` on, or none.
pub(super) fn summary(count: usize, spans: &[(u32, u32)], from: Option<u32>) -> String {
    let mut parts = vec![if count == 1 {
        L::OneEvent.get().to_owned()
    } else {
        L::EventCount.get().replace("{count}", &count.to_string())
    }];
    let booked: u32 = busy(spans).iter().map(|(a, b)| b - a).sum();
    if booked > 0 {
        parts.push(L::BookedTime.get().replace("{time}", &duration(booked)));
    }
    let open: u32 = from.map_or(0, |from| free(spans, from).iter().map(|(a, b)| b - a).sum());
    if open > 0 {
        parts.push(L::FreeTime.get().replace("{time}", &duration(open)));
    }
    parts.join(" · ")
}

fn caption(p: Palette, name: L) -> El {
    label(name.get(), CAPTION, p.faint).pt(6.)
}

/// The day from 08:00 to 20:00 with each appointment as a colored stroke.
fn day_bar(
    s: &State,
    p: Palette,
    day: NaiveDate,
    width: f32,
    timed: &[&(Option<mail_core::Uuid>, Appointment)],
) -> El {
    let span = (BAR.1 - BAR.0) as f32;
    let x = |m: u32| (m.clamp(BAR.0, BAR.1) - BAR.0) as f32 / span * width;
    let mut track = el().key("agenda-day-bar").w(width).h(10.).child(
        el().absolute(0., 2.)
            .size(width, 6.)
            .radius(3.)
            .fill(p.hover),
    );
    for (source, event) in timed {
        let Some((a, b, ..)) = span_on(&event.when, day) else {
            continue;
        };
        if b <= BAR.0 || a >= BAR.1 {
            continue;
        }
        let left = x(a);
        track = track.child(
            el().absolute(left, 2.)
                .size((x(b) - left - 2.).max(5.), 6.)
                .radius(3.)
                .fill(event_color(s, *source, event, p)),
        );
    }
    let now = Local::now();
    if now.date_naive() == day {
        let minute = now.hour() * 60 + now.minute();
        if (BAR.0..=BAR.1).contains(&minute) {
            track = track.child(
                el().key("agenda-now")
                    .absolute(x(minute) - 1., -2.)
                    .size(2., 14.)
                    .radius(1.)
                    .fill(p.ink),
            );
        }
    }
    let mut ticks = el().w(width).h(14.);
    for hour in [8, 12, 16, 20] {
        ticks = ticks.child(
            label(format!("{hour:02}"), FIGURE, p.faint)
                .absolute((x(hour * 60) - 8.).clamp(0., width - 16.), 0.),
        );
    }
    col().gap(6.).child(track).child(ticks)
}

/// One appointment in the schedule: its start, a colored mark, its title, and its length
/// with where it happens.
fn schedule_row(
    s: &State,
    p: Palette,
    source: Option<mail_core::Uuid>,
    e: &Appointment,
    day: NaiveDate,
) -> El {
    let color = event_color(s, source, e, p);
    let (start, length) = match (&e.when, span_on(&e.when, day)) {
        (When::Timed { start, end }, Some((a, ..))) => (
            hm(a),
            duration(((*end - *start).num_minutes().max(0)) as u32),
        ),
        _ => (L::AllDay.get().to_owned(), String::new()),
    };
    // The length sits under the title, where a long translation ("1 Std. 30 Min.") has room.
    let detail = [length, where_of(e)]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    let open = e.clone();
    let mut text = col()
        .grow(1.)
        .min_w(0.)
        .gap(2.)
        .child(label(title_of(e), NAV_ON, p.ink).wrap().max_lines(2));
    if !detail.is_empty() {
        text = text.child(label(detail, META, p.muted).truncate());
    }
    press(
        row()
            .w_full()
            .px(8.)
            .py(8.)
            .gap(10.)
            .radius(8.)
            .hover(p.hover)
            .child(label(start, ROW_TIME, p.ink).min_w(44.))
            .child(el().w(3.).h(30.).radius(1.5).fill(color))
            .child(text),
        format!("agenda-{}", event_key(source, e, day)),
        &event_hint(s, source, e),
        move |s: &mut State| s.calendar.detail = Some((source, open.clone())),
    )
}

/// A free stretch of the working day, offered as focus time.
fn free_row(p: Palette, day: NaiveDate, (a, b): (u32, u32)) -> El {
    let text = L::FreeSlot
        .get()
        .replace("{start}", &hm(a))
        .replace("{end}", &hm(b));
    row()
        .key(format!("agenda-free-{a}"))
        .w_full()
        .min_h(40.)
        .px(12.)
        .gap(8.)
        .center_y()
        .radius(8.)
        .border(1., p.line)
        .border_dash(4., 3.)
        .child(
            label(&text, META, p.muted)
                .grow(1.)
                .min_w(0.)
                .truncate()
                .help(text),
        )
        .child(press(
            row()
                .h(26.)
                .px(8.)
                .center()
                .radius(6.)
                .hover(p.hover)
                .child(label(L::BlockFocusTime.get(), META, p.ink)),
            format!("block-focus-{a}"),
            L::BlockFocusTime.get(),
            move |s: &mut State| {
                let mut form = EventForm::slot(day, a.into(), b.into());
                form.title = rune::TextEdit::new(L::FocusTime.get());
                s.calendar.editor = Some(form);
                s.notice.clear();
            },
        ))
}

/// The selected day's details. `width` is the content width, for the day bar; `closable`
/// puts the panel's close button beside the heading.
pub(super) fn day(s: &State, p: Palette, day: NaiveDate, width: f32, closable: bool) -> El {
    let c = &s.calendar;
    let today = Local::now().date_naive();
    let events: Vec<_> = c.day_events(day, &s.tags.book).collect();
    let (all_day, timed): (Vec<_>, Vec<_>) = events
        .iter()
        .copied()
        .partition(|(_, e)| matches!(e.when, When::AllDay { .. }));
    let spans: Vec<(u32, u32)> = timed
        .iter()
        .filter_map(|(_, e)| span_on(&e.when, day).map(|(a, b, ..)| (a, b)))
        .collect();
    let title = day
        .format_localized("%A, %-d %B", calendar_locale())
        .to_string();
    // Free time counts from now on today, and not at all for days gone by.
    let from = match day.cmp(&today) {
        std::cmp::Ordering::Less => None,
        std::cmp::Ordering::Equal => {
            let now = Local::now();
            Some((now.hour() * 60 + now.minute()).div_ceil(15) * 15)
        }
        std::cmp::Ordering::Greater => Some(0),
    };
    let mut heading = row().w_full().gap(8.).center_y().child(
        press(
            label(&title, DAY_TITLE, p.ink).min_w(0.).wrap(),
            "agenda-open-day",
            &title,
            move |s: &mut State| s.visit_calendar(day, Period::Day),
        )
        .shrink()
        .min_w(0.)
        .help(L::Day.get()),
    );
    if day == today {
        heading = heading.child(
            row()
                .h(22.)
                .px(8.)
                .center()
                .radius(6.)
                .fill(p.bg.mix(p.accent, if dark(p) { 0.2 } else { 0.14 }))
                .child(label(L::Today.get(), META, tinted_ink(p.accent, p))),
        );
    }
    if closable {
        heading = heading.child(el().grow(1.)).child(glyph_button(
            p,
            "close-day-panel",
            L::DayPanel,
            &CLOSE,
            26.,
            |s| s.calendar.show_agenda = false,
        ));
    }
    let mut body = col()
        .key("calendar-agenda")
        .role("region")
        .label(&title)
        .w_full()
        .gap(10.)
        .child(heading)
        .child(
            label(summary(events.len(), &spans, from), META, p.muted)
                .key("agenda-summary")
                .wrap(),
        )
        .child(day_bar(s, p, day, width, &timed));
    if !all_day.is_empty() {
        body = body
            .child(el().w_full().h(1.).fill(p.rule))
            .child(caption(p, L::AllDay));
        for (source, e) in &all_day {
            let color = event_color(s, *source, e, p);
            let (first, end) = e.when.days();
            let last = end.pred_opt().unwrap_or(first);
            let fmt = |d: NaiveDate| d.format_localized("%-d %b", calendar_locale()).to_string();
            let range = (first != last).then(|| {
                L::DateSpan
                    .get()
                    .replace("{start}", &fmt(first))
                    .replace("{end}", &fmt(last))
            });
            let open = (*source, (*e).clone());
            body = body.child(press(
                row()
                    .w_full()
                    .min_h(38.)
                    .px(12.)
                    .gap(10.)
                    .center_y()
                    .radius(8.)
                    .fill(p.bg.mix(color, if dark(p) { 0.2 } else { 0.13 }))
                    .hover(p.bg.mix(color, 0.28))
                    .child(dot(color, 8.))
                    .child(
                        label(title_of(e), NAV_ON, tinted_ink(color, p))
                            .grow(1.)
                            .min_w(0.)
                            .truncate(),
                    )
                    .children(range.map(|r| label(r, META, p.muted))),
                format!("agenda-{}", event_key(*source, e, day)),
                &event_hint(s, *source, e),
                move |s: &mut State| s.calendar.detail = Some(open.clone()),
            ));
        }
    }
    body = body
        .child(el().w_full().h(1.).fill(p.rule))
        .child(caption(p, L::Schedule));
    let mut items: Vec<(u32, El)> = timed
        .iter()
        .map(|(source, e)| {
            let start = span_on(&e.when, day).map_or(0, |(a, ..)| a);
            (start, schedule_row(s, p, *source, e, day))
        })
        .collect();
    if let Some(from) = from.filter(|_| c.editor.is_none()) {
        for slot in free(&spans, from) {
            items.push((slot.0, free_row(p, day, slot)));
        }
    }
    items.sort_by_key(|(start, _)| *start);
    if items.is_empty() {
        body = body.child(label(L::NoEvents.get(), META, p.muted).px(8.));
    }
    let mut list = col().w_full().gap(4.);
    for (_, item) in items {
        list = list.child(item);
    }
    body.child(list).child(crate::reminders::agenda(s, p, day))
}

/// The panel beside the month grid.
pub(super) fn panel(s: &State, p: Palette) -> El {
    let inner = WIDTH - 2. * 18.;
    col()
        .key("calendar-day-panel")
        .w(WIDTH)
        .h_full()
        .radius(12.)
        .clip_rounded(12.)
        .border(1., p.rule)
        .fill(p.bg.mix(p.card, 0.5))
        .child(scroll(col().w_full().padding(18.).child(day(
            s,
            p,
            s.calendar.date,
            inner,
            true,
        ))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_time_is_the_working_day_left_between_appointments() {
        // The reference day: 9:15 stand-up, 10:00 crit, 12:30 lunch, 14:00 interviews, 16:30 go/no-go.
        let spans = [(555, 570), (600, 645), (750, 810), (840, 930), (990, 1020)];
        assert_eq!(free(&spans, 0), [(645, 750), (930, 990), (1020, 1080)]);
        assert_eq!(
            summary(6, &spans, Some(0)),
            "6 appointments · 4h booked · 3h 45m free"
        );
        // Later in the day only what's left counts.
        assert_eq!(
            free(&spans, 11 * 60),
            [(660, 750), (930, 990), (1020, 1080)]
        );
        assert_eq!(summary(1, &[], None), "1 appointment");
    }

    #[test]
    fn overlapping_appointments_count_their_shared_time_once() {
        assert_eq!(
            busy(&[(600, 660), (630, 700), (800, 820)]),
            [(600, 700), (800, 820)]
        );
        assert!(free(&[(480, 1200)], 0).is_empty());
    }
}
