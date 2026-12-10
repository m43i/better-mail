//! Day and week time grid. Columns share one width so headers, the all-day lane and the
//! timed grid stay aligned; times are local wall-clock minutes.
use super::{
    Calendar, Period,
    views::{
        EVENT_TIME, EVENT_TITLE, clock, event_color, event_fill, event_hint, event_key, title_of,
    },
};
use crate::i18n::calendar_locale;
use crate::{
    i18n::Label as L,
    state::State,
    ui::{components::*, tags::tinted_ink},
};
use chrono::{Local, NaiveDate, Timelike};
use mail_core::{
    Uuid,
    calendar::{Appointment, When},
};
use mail_engine::tags::TagBook;
use rune::{El, TextStyle, col, el, row};

const HOUR: f32 = 56.;
const GUTTER: f32 = 58.;
/// Space above the first hour line so its label is not clipped.
const TOP: f32 = 10.;
const LANE: f32 = 26.;
/// Room for the scroll bar beside the timed grid.
const SCROLLBAR: f32 = 10.;
const HOUR_LABEL: TextStyle = TextStyle::new(11., 500.).features("'tnum' 1");

pub(super) struct Slot<'a> {
    pub source: Option<Uuid>,
    pub event: &'a Appointment,
    pub start: u32,
    pub end: u32,
    pub lane: usize,
    pub lanes: usize,
}

/// Timed appointments on a day, in minutes after local midnight, with side-by-side lanes for
/// overlaps. Each group of transitively overlapping appointments shares one lane count.
pub(super) fn slots<'a>(c: &'a Calendar, tags: &'a TagBook, day: NaiveDate) -> Vec<Slot<'a>> {
    let mut slots: Vec<_> = c
        .day_events(day, tags)
        .filter_map(|(source, event)| {
            let When::Timed { start, end } = event.when else {
                return None;
            };
            let start = start.with_timezone(&Local);
            let end = end.with_timezone(&Local);
            let start = if start.date_naive() < day {
                0
            } else {
                start.num_seconds_from_midnight() / 60
            };
            let end = if end.date_naive() > day {
                1440
            } else {
                end.num_seconds_from_midnight().div_ceil(60)
            };
            Some(Slot {
                source: *source,
                event,
                start,
                end: end.max(start + 1),
                lane: 0,
                lanes: 1,
            })
        })
        .collect();
    slots.sort_by_key(|s| (s.start, std::cmp::Reverse(s.end), &s.event.id));
    let mut group = 0;
    while group < slots.len() {
        let mut edges = Vec::new();
        let mut i = group;
        let mut group_end = slots[group].end;
        while i < slots.len() && slots[i].start < group_end {
            let slot = &mut slots[i];
            let lane = edges
                .iter()
                .position(|&end| end <= slot.start)
                .unwrap_or(edges.len());
            if lane == edges.len() {
                edges.push(slot.end);
            } else {
                edges[lane] = slot.end;
            }
            slot.lane = lane;
            group_end = group_end.max(slot.end);
            i += 1;
        }
        for slot in &mut slots[group..i] {
            slot.lanes = edges.len();
        }
        group = i;
    }
    slots
}

/// An all-day appointment spanning visible columns `first..=last` on lane `lane`.
pub(super) struct Bar<'a> {
    pub source: Option<Uuid>,
    pub event: &'a Appointment,
    pub first: usize,
    pub last: usize,
    pub lane: usize,
}

pub(super) fn bars<'a>(c: &'a Calendar, tags: &'a TagBook, days: &[NaiveDate]) -> Vec<Bar<'a>> {
    let mut bars: Vec<_> = c
        .events
        .iter()
        .filter(|(source, e)| matches!(e.when, When::AllDay { .. }) && c.visible(tags, *source, e))
        .filter_map(|(source, event)| {
            let (start, end) = event.when.days();
            let inside = |d: &NaiveDate| *d >= start && *d < end;
            Some(Bar {
                source: *source,
                event,
                first: days.iter().position(inside)?,
                last: days.iter().rposition(inside)?,
                lane: 0,
            })
        })
        .collect();
    // Wider bars first, then the one that began earlier, so a continuing bar keeps its lane.
    bars.sort_by_cached_key(|b| {
        (
            b.first,
            std::cmp::Reverse(b.last),
            b.event.when.days().0,
            b.event.title.clone(),
            b.event.id.clone(),
        )
    });
    let mut ends: Vec<usize> = Vec::new();
    for bar in &mut bars {
        let lane = ends
            .iter()
            .position(|&end| end < bar.first)
            .unwrap_or(ends.len());
        if lane == ends.len() {
            ends.push(bar.last);
        } else {
            ends[lane] = bar.last;
        }
        bar.lane = lane;
    }
    bars
}

/// The system zone's abbreviation, such as CET, for the gutter header.
fn zone_name() -> String {
    let now = chrono::Utc::now();
    mail_engine::system_calendar_zone()
        .map(|zone| now.with_timezone(&zone).format("%Z").to_string())
        .filter(|name| !name.starts_with(['+', '-']))
        .unwrap_or_else(|| now.with_timezone(&Local).format("%:z").to_string())
}

fn block(s: &State, p: Palette, slot: &Slot<'_>, date: NaiveDate, width: f32, height: f32) -> El {
    let color = event_color(s, slot.source, slot.event, p);
    let ink = tinted_ink(color, p);
    let time_ink = color.mix(p.ink, 0.22);
    let title = title_of(slot.event);
    // Narrow overlapping lanes give the text every point they can.
    let mut body = col()
        .grow(1.)
        .min_w(0.)
        .px(if width < 72. { 4. } else { 6. })
        .py(3.)
        .gap(1.);
    if height < 36. || width < 44. {
        body = body.center_y().child(
            row()
                .w_full()
                .gap(5.)
                .center_y()
                .child(label(title, EVENT_TITLE, ink).min_w(0.).shrink().truncate())
                .children((width >= 110.).then(|| {
                    label(clock(slot.event), EVENT_TIME, time_ink)
                        .shrink()
                        .truncate()
                })),
        );
    } else {
        let lines = (((height - 8. - 15.) / 16.).floor() as usize).max(1);
        body = body
            .child(label(title, EVENT_TITLE, ink).wrap().max_lines(lines))
            .child(label(clock(slot.event), EVENT_TIME, time_ink).truncate());
        if height >= 76. && !slot.event.location.is_empty() {
            body = body.child(label(&slot.event.location, EVENT_TIME, p.muted).truncate());
        }
    }
    let event = slot.event.clone();
    let source = slot.source;
    let hint = event_hint(s, source, &event);
    press(
        row()
            .radius(4.)
            .clip_rounded(4.)
            .fill(event_fill(color, p))
            .hover(p.bg.mix(color, 0.26))
            .child(el().w(3.).h_full().fill(color))
            .child(body),
        event_key(source, &event, date),
        &hint,
        move |s: &mut State| s.calendar.detail = Some((source, event.clone())),
    )
    .help(hint)
}

pub(super) fn view(s: &State, p: Palette, width: f32) -> El {
    let c = &s.calendar;
    let tags = &s.tags.book;
    let Some(range) = c.range() else { return col() };
    let days: Vec<NaiveDate> = range
        .start
        .iter_days()
        .take_while(|d| *d < range.end)
        .filter(|d| c.show_day(*d))
        .collect();
    let day_slots: Vec<_> = days.iter().map(|d| slots(c, tags, *d)).collect();
    let (first, last) = if c.preferences.full_day {
        (0, 24)
    } else {
        (
            day_slots
                .iter()
                .flatten()
                .map(|s| s.start / 60)
                .min()
                .unwrap_or(8)
                .min(8),
            day_slots
                .iter()
                .flatten()
                .map(|s| s.end.div_ceil(60))
                .max()
                .unwrap_or(19)
                .clamp(19, 24),
        )
    };
    let count = days.len().max(1) as f32;
    let day_width = ((width - GUTTER - SCROLLBAR) / count).floor().max(24.);
    let total = day_width * count;
    let height = (last - first) as f32 * HOUR;
    let today = Local::now().date_naive();
    let single = c.period == Period::Day;

    let mut headers = row()
        .w_full()
        .h(40.)
        .border_sides([0., 0., 1., 0.], p.rule)
        .child(
            row()
                .w(GUTTER)
                .h_full()
                .pr(10.)
                .justify_end()
                .items_end()
                .pb(7.)
                .child(label(zone_name(), CAPTION, p.faint).help(L::TimeNow.get())),
        );
    for (i, date) in days.iter().copied().enumerate() {
        let is_today = date == today;
        let weekday = date
            .format_localized(if single { "%A" } else { "%a" }, calendar_locale())
            .to_string()
            .trim_end_matches('.')
            .to_uppercase();
        let full = date
            .format_localized("%A, %-d %B %Y", calendar_locale())
            .to_string();
        let ink = if is_today { p.accent } else { p.ink };
        let cell = row()
            .w(day_width)
            .h_full()
            .gap(5.)
            .center()
            .border_sides([0., 0., 0., if i == 0 { 0. } else { 1. }], p.rule)
            .child(
                label(
                    weekday,
                    TextStyle::new(12., 600.).tracking(0.4),
                    if is_today { p.accent } else { p.muted },
                )
                .shrink()
                .truncate(),
            )
            .child(super::views::day_number(p, date, ink, 24.));
        headers = headers.child(
            press(cell, format!("day-{date}"), &full, move |s| {
                s.visit_calendar(date, Period::Day)
            })
            .help(full),
        );
    }

    let bars = bars(c, tags, &days);
    let lanes = bars.iter().map(|b| b.lane + 1).max().unwrap_or(0);
    let lane_height = lanes.max(1) as f32 * LANE + 6.;
    let mut lane_area = el().w(total).h(lane_height);
    for i in 1..days.len() {
        lane_area = lane_area.child(
            el().absolute(i as f32 * day_width, 0.)
                .size(1., lane_height)
                .fill(p.rule),
        );
    }
    for bar in &bars {
        let color = event_color(s, bar.source, bar.event, p);
        let source = bar.source;
        let event = bar.event.clone();
        let hint = event_hint(s, source, &event);
        lane_area = lane_area.child(
            press(
                row()
                    .px(8.)
                    .gap(6.)
                    .center_y()
                    .radius(5.)
                    .fill(event_fill(color, p))
                    .border(
                        1.,
                        p.bg.mix(color, if crate::ui::tags::dark(p) { 0.22 } else { 0.3 }),
                    )
                    .hover(p.bg.mix(color, 0.26))
                    .child(
                        label(title_of(&event), EVENT_TITLE, tinted_ink(color, p))
                            .min_w(0.)
                            .shrink()
                            .truncate(),
                    ),
                event_key(source, &event, days[bar.first]),
                &hint,
                move |s: &mut State| s.calendar.detail = Some((source, event.clone())),
            )
            .help(hint)
            .absolute(
                bar.first as f32 * day_width + 3.,
                3. + bar.lane as f32 * LANE,
            )
            .size(
                ((bar.last - bar.first + 1) as f32 * day_width - 6.).max(1.),
                LANE - 4.,
            ),
        );
    }
    let all_day = row()
        .key("all-day-lane")
        .w_full()
        .border_sides([0., 0., 1., 0.], p.rule)
        .child(
            label(L::AllDay.get(), CAPTION, p.faint)
                .w(GUTTER)
                .pr(10.)
                .pt(8.)
                .wrap(),
        )
        .child(lane_area);

    let grid_height = height + TOP * 2.;
    let now = Local::now();
    let minute = now.hour() * 60 + now.minute();
    let now_index = days.iter().position(|d| *d == today);
    let now_shown = now_index.is_some() && minute >= first * 60 && minute <= last * 60;
    let mut times = el().w(GUTTER).h(grid_height);
    for hour in first..=last {
        // The current time label replaces an hour label it would collide with.
        if now_shown && (minute as i64 - hour as i64 * 60).abs() < 16 {
            continue;
        }
        times = times.child(
            label(format!("{:02}:00", hour % 24), HOUR_LABEL, p.faint)
                .absolute(0., TOP + (hour - first) as f32 * HOUR - 7.)
                .w(GUTTER - 10.)
                .align(rune::Align::End),
        );
    }
    let mut columns = el().w(total).h(grid_height);
    let quiet = p.bg.mix(p.rule, 0.7);
    for hour in first..=last {
        columns = columns.child(
            el().absolute(0., TOP + (hour - first) as f32 * HOUR)
                .size(total, 1.)
                .fill(quiet),
        );
    }
    for i in 0..days.len() {
        columns = columns.child(
            el().absolute(i as f32 * day_width, 0.)
                .size(1., grid_height)
                .fill(p.rule),
        );
    }
    for (i, (date, slots)) in days.iter().zip(&day_slots).enumerate() {
        for slot in slots {
            let span = (day_width - 6.) / slot.lanes as f32;
            let top = TOP + (slot.start as f32 - first as f32 * 60.) * HOUR / 60.;
            let block_height = ((slot.end - slot.start) as f32 * HOUR / 60.).max(20.) - 2.;
            let block_width = (span - 2.).max(1.);
            columns = columns.child(
                block(s, p, slot, *date, block_width, block_height)
                    .absolute(
                        i as f32 * day_width + 3. + span * slot.lane as f32,
                        top + 1.,
                    )
                    .size(block_width, block_height),
            );
        }
    }
    if let Some(index) = now_index.filter(|_| now_shown) {
        let y = TOP + (minute - first * 60) as f32 * HOUR / 60.;
        let x = index as f32 * day_width;
        columns = columns
            .child(
                el().absolute(0., y)
                    .size(total, 1.)
                    .fill(p.accent.alpha(0.35)),
            )
            .child(el().absolute(x, y - 0.5).size(day_width, 2.).fill(p.accent))
            .child(
                el().key("calendar-now")
                    .label(L::TimeNow.get())
                    .absolute(x - 4., y - 4.)
                    .size(9., 9.)
                    .radius(4.5)
                    .fill(p.accent),
            );
        times = times.child(
            row()
                .absolute(4., y - 9.)
                .w(GUTTER - 10.)
                .h(18.)
                .justify_end()
                .center_y()
                .fill(p.bg)
                .child(label(now.format("%H:%M").to_string(), HOUR_LABEL, p.accent)),
        );
    }
    let body = row().w_full().child(times).child(columns);
    col()
        .key("calendar-timeline")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(headers)
        .child(all_day)
        .child(scroll(col().w_full().child(body)).grow(1.))
}

#[cfg(test)]
mod tests;
