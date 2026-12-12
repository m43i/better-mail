//! Day and week time grid. Columns share one width so headers, the all-day lane and the
//! timed grid stay aligned; times are local wall-clock minutes.
use super::gesture::{Edge, Gesture, Phase, SHORTEST, SNAP, locked};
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
use rune::{Cursor, Drag, El, TextStyle, Tx, col, el, row};

const HOUR_HEIGHTS: [f32; 5] = [32., 44., 56., 72., 96.];
pub(super) const DEFAULT_ZOOM: usize = 2;
#[cfg(test)]
pub(super) const HOUR: f32 = HOUR_HEIGHTS[DEFAULT_ZOOM];
const SCROLLER: &str = "calendar-time-scroll";
pub(super) const GUTTER: f32 = 58.;
/// Space above the first hour line so its label is not clipped.
pub(super) const TOP: f32 = 10.;
const LANE: f32 = 26.;
/// Room for the scroll bar beside the timed grid.
pub(super) const SCROLLBAR: f32 = 10.;
const HOUR_LABEL: TextStyle = TextStyle::new(11., 500.).features("'tnum' 1");

pub(super) struct Slot<'a> {
    pub source: Option<Uuid>,
    pub event: &'a Appointment,
    pub start: u32,
    pub end: u32,
    /// The appointment began on an earlier day.
    pub before: bool,
    /// The appointment continues on a later day.
    pub after: bool,
    pub lane: usize,
    pub lanes: usize,
}

/// The minutes after local midnight that `when` covers on `day`, clipped to the day, with
/// whether it began before the day and whether it continues after it.
pub(super) fn span_on(when: &When, day: NaiveDate) -> Option<(u32, u32, bool, bool)> {
    let When::Timed { start, end } = *when else {
        return None;
    };
    let (first, last) = when.days();
    if day < first || day >= last {
        return None;
    }
    let start = start.with_timezone(&Local);
    let end = end.with_timezone(&Local);
    let before = start.date_naive() < day;
    let after = end.date_naive() > day;
    let from = if before {
        0
    } else {
        start.num_seconds_from_midnight() / 60
    };
    let to = if after {
        1440
    } else {
        end.num_seconds_from_midnight().div_ceil(60)
    };
    Some((from, to.max(from + 1), before, after))
}

/// Timed appointments on a day, in minutes after local midnight, with side-by-side lanes for
/// overlaps. Each group of transitively overlapping appointments shares one lane count.
pub(super) fn slots<'a>(c: &'a Calendar, tags: &'a TagBook, day: NaiveDate) -> Vec<Slot<'a>> {
    let mut slots: Vec<_> = c
        .day_events(day, tags)
        .filter_map(|(source, event)| {
            let (start, end, before, after) = span_on(&event.when, day)?;
            Some(Slot {
                source: *source,
                event,
                start,
                end,
                before,
                after,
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

/// Geometry shared by drawing, hit-testing, and drag gestures.
#[derive(Clone, Copy)]
struct Grid {
    hour: f32,
    day_width: f32,
    columns: usize,
    single: bool,
}

impl Grid {
    fn y(self, minute: u32) -> f32 {
        TOP + minute as f32 * self.hour / 60.
    }
    fn minute(self, y: f32) -> f32 {
        (y - TOP) * 60. / self.hour
    }
    fn height(self, start: u32, end: u32) -> f32 {
        ((end - start) as f32 * self.hour / 60.).max(20.) - 2.
    }
    /// Whole columns the pointer travelled, kept inside the visible days.
    fn days(self, dx: f32, column: usize) -> i64 {
        if self.single {
            return 0;
        }
        ((dx / self.day_width).round() as i64)
            .clamp(-(column as i64), (self.columns - 1 - column) as i64)
    }
}

/// The text inside a block: title, time and, when tall enough, the place.
fn block_body(
    p: Palette,
    color: rune::Color,
    title: &str,
    time: String,
    location: &str,
    width: f32,
    height: f32,
) -> El {
    let ink = tinted_ink(color, p);
    let time_ink = color.mix(p.ink, 0.22);
    // Narrow overlapping lanes give the text every point they can.
    let body = col()
        .grow(1.)
        .min_w(0.)
        .px(if width < 72. { 4. } else { 6. })
        .py(3.)
        .gap(1.);
    if height < 36. || width < 44. {
        return body.center_y().child(
            row()
                .w_full()
                .gap(5.)
                .center_y()
                .child(label(title, EVENT_TITLE, ink).min_w(0.).shrink().truncate())
                .children((width >= 110.).then(|| {
                    label(time.clone(), EVENT_TIME, time_ink)
                        .shrink()
                        .truncate()
                })),
        );
    }
    let lines = (((height - 8. - 15.) / 16.).floor() as usize).max(1);
    let mut body = body
        .child(label(title, EVENT_TITLE, ink).wrap().max_lines(lines))
        .child(label(time, EVENT_TIME, time_ink).truncate());
    if height >= 76. && !location.is_empty() {
        body = body.child(label(location, EVENT_TIME, p.muted).truncate());
    }
    body
}

/// A grab strip along one edge of a block that changes the appointment's length.
fn resize_handle(
    slot: &Slot<'_>,
    edge: Edge,
    key: &str,
    grid: Grid,
    [width, height]: [f32; 2],
) -> El {
    let (start, end) = (i64::from(slot.start), i64::from(slot.end));
    let bounds = match edge {
        Edge::Start => (-start, end - start - SHORTEST),
        _ => (start + SHORTEST - end, 1440 - end),
    };
    let source = slot.source;
    let event = slot.event.clone();
    let y = if edge == Edge::Start { 0. } else { height - 6. };
    let suffix = if edge == Edge::Start { "start" } else { "end" };
    el().key(format!("{key}-{suffix}"))
        .absolute(0., y)
        .size(width, 6.)
        .cursor(Cursor::ResizeRow)
        .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            s.adjust_gesture(
                source,
                &event,
                edge,
                bounds,
                (0, d.dy * 60. / grid.hour),
                Phase::of(d),
            );
        })
}

fn block(
    s: &State,
    p: Palette,
    slot: &Slot<'_>,
    (column, date): (usize, NaiveDate),
    grid: Grid,
    [width, height]: [f32; 2],
) -> El {
    let color = event_color(s, slot.source, slot.event, p);
    let event = slot.event.clone();
    let source = slot.source;
    let key = event_key(source, &event, date);
    let held = s
        .calendar
        .gesture
        .as_ref()
        .is_some_and(|g| g.holds(source, &event));
    let lock = locked(s, source, &event);
    let mut hint = event_hint(s, source, &event);
    if let Some(reason) = lock {
        hint = format!("{hint} · {}", reason.get());
    }
    let open = event.clone();
    let mut block = press(
        row()
            .radius(4.)
            .clip_rounded(4.)
            .fill(event_fill(color, p))
            .hover(p.bg.mix(color, 0.26))
            .opacity(if held { 0.35 } else { 1. })
            .child(el().w(3.).h_full().fill(color))
            .child(block_body(
                p,
                color,
                title_of(&event),
                clock(&event),
                &super::views::where_of(&event),
                width,
                height,
            )),
        key.clone(),
        &hint,
        move |s: &mut State| s.calendar.detail = Some((source, open.clone())),
    )
    .help(hint);
    if let Some(reason) = lock {
        // A drag on a locked appointment explains itself instead of moving nothing silently.
        return block.on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            if let Phase::Up {
                cancelled: false,
                moved: true,
            } = Phase::of(d)
            {
                s.notice = reason.get().into();
            }
        });
    }
    let (start, end) = (i64::from(slot.start), i64::from(slot.end));
    let bounds = (
        if slot.before { -1440 } else { -start },
        if slot.after {
            1440 - SNAP - start
        } else {
            1440 - end
        },
    );
    if matches!(event.when, When::Timed { .. }) && height >= 22. {
        if !slot.before {
            block = block.child(resize_handle(
                slot,
                Edge::Start,
                &key,
                grid,
                [width, height],
            ));
        }
        if !slot.after {
            block = block.child(resize_handle(slot, Edge::End, &key, grid, [width, height]));
        }
    }
    block
        .cursor(if held { Cursor::Grabbing } else { Cursor::Grab })
        .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            s.adjust_gesture(
                source,
                &event,
                Edge::Move,
                bounds,
                (grid.days(d.dx, column), d.dy * 60. / grid.hour),
                Phase::of(d),
            );
        })
}

/// Where an appointment would land: drawn over the grid while a drag lasts, and while the form
/// for a new appointment is open. It never takes the pointer.
fn proposal(
    p: Palette,
    color: rune::Color,
    title: &str,
    when: &When,
    [width, height]: [f32; 2],
) -> El {
    row()
        .radius(5.)
        .clip_rounded(5.)
        .fill(p.bg.mix(color, 0.32))
        .border(1.5, color)
        .shadow(4., 14., rune::Color::BLACK.alpha(0.25))
        .child(block_body(
            p,
            color,
            title,
            clock_of(when),
            "",
            width,
            height,
        ))
        .inert()
}

fn clock_of(when: &When) -> String {
    clock(&Appointment {
        calendar_id: None,
        id: String::new(),
        title: String::new(),
        location: String::new(),
        scheduling: Default::default(),
        meeting: None,
        when: when.clone(),
    })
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
    let hour = HOUR_HEIGHTS[c.zoom];
    let count = days.len().max(1) as f32;
    let day_width = ((width - GUTTER - SCROLLBAR) / count).floor().max(24.);
    let total = day_width * count;
    let height = 24. * hour;
    let today = Local::now().date_naive();
    let single = c.period == Period::Day;
    let grid = Grid {
        hour,
        day_width,
        columns: days.len().max(1),
        single,
    };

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
    let bar_surface = |color: rune::Color, title: &str| {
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
            .child(
                label(title, EVENT_TITLE, tinted_ink(color, p))
                    .min_w(0.)
                    .shrink()
                    .truncate(),
            )
    };
    let mut moving_bar = None;
    for bar in &bars {
        let color = event_color(s, bar.source, bar.event, p);
        let source = bar.source;
        let event = bar.event.clone();
        let held = c.gesture.as_ref().is_some_and(|g| g.holds(source, &event));
        let lock = locked(s, source, &event);
        let mut hint = event_hint(s, source, &event);
        if let Some(reason) = lock {
            hint = format!("{hint} · {}", reason.get());
        }
        let open = event.clone();
        let x = bar.first as f32 * day_width + 3.;
        let y = 3. + bar.lane as f32 * LANE;
        let mut chip = press(
            bar_surface(color, title_of(&event)).opacity(if held { 0.35 } else { 1. }),
            event_key(source, &event, days[bar.first]),
            &hint,
            move |s: &mut State| s.calendar.detail = Some((source, open.clone())),
        )
        .help(hint);
        if held
            && let Some(When::AllDay { start, end }) = c.gesture.as_ref().and_then(|g| g.preview())
        {
            let inside = |d: &NaiveDate| *d >= start && *d < end;
            if let (Some(a), Some(b)) =
                (days.iter().position(inside), days.iter().rposition(inside))
            {
                moving_bar = Some(
                    bar_surface(color, title_of(&event))
                        .key("calendar-drag-preview")
                        .border(1.5, color)
                        .shadow(4., 14., rune::Color::BLACK.alpha(0.25))
                        .inert()
                        .absolute(a as f32 * day_width + 3., y)
                        .size(((b - a + 1) as f32 * day_width - 6.).max(1.), LANE - 4.),
                );
            }
        }
        if lock.is_none() {
            let column = bar.first;
            chip = chip
                .cursor(if held { Cursor::Grabbing } else { Cursor::Grab })
                .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
                    s.adjust_gesture(
                        source,
                        &event,
                        Edge::Move,
                        (0, 0),
                        (grid.days(d.dx, column), 0.),
                        Phase::of(d),
                    );
                });
        }
        lane_area = lane_area.child(chip.absolute(x, y).size(
            ((bar.last - bar.first + 1) as f32 * day_width - 6.).max(1.),
            LANE - 4.,
        ));
    }
    let lane_area = lane_area.children(moving_bar);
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
    let now_shown = now_index.is_some();
    let mut times = el().w(GUTTER).h(grid_height);
    for hour in 0..=24 {
        // The current time label replaces an hour label it would collide with.
        if now_shown && (minute as i64 - hour as i64 * 60).abs() < 16 {
            continue;
        }
        times = times.child(
            label(format!("{hour:02}:00"), HOUR_LABEL, p.faint)
                .key(format!("calendar-hour-{hour}"))
                .absolute(0., grid.y(hour * 60) - 7.)
                .w(GUTTER - 10.)
                .align(rune::Align::End),
        );
    }
    let first_day = days.first().copied().unwrap_or(range.start);
    let day_list = days.clone();
    let mut columns = el()
        .key("calendar-grid")
        .w(total)
        .h(grid_height)
        .cursor(Cursor::Default)
        .on_drag(move |s: &mut State, d: &mut Drag, _tx: &mut Tx| {
            let column = ((d.start_x / day_width).floor().max(0.) as usize)
                .min(day_list.len().saturating_sub(1));
            let day = day_list.get(column).copied().unwrap_or(first_day);
            s.create_gesture(day, grid.minute(d.y), Phase::of(d));
        });
    let quiet = p.bg.mix(p.rule, 0.7);
    for hour in 0..=24 {
        columns = columns.child(
            el().absolute(0., grid.y(hour * 60))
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
            let top = grid.y(slot.start);
            let block_height = grid.height(slot.start, slot.end);
            let block_width = (span - 2.).max(1.);
            columns = columns.child(
                block(s, p, slot, (i, *date), grid, [block_width, block_height])
                    .absolute(
                        i as f32 * day_width + 3. + span * slot.lane as f32,
                        top + 1.,
                    )
                    .size(block_width, block_height),
            );
        }
    }
    // The proposal: a held appointment at its new time, or the span of a new one.
    let proposed = match &c.gesture {
        Some(Gesture::Adjust {
            source, original, ..
        }) => c.gesture.as_ref().and_then(|g| g.preview()).map(|when| {
            (
                event_color(s, *source, original, p),
                title_of(original).to_owned(),
                when,
                "calendar-drag-preview",
            )
        }),
        Some(Gesture::Create { .. }) => c.gesture.as_ref().and_then(|g| g.preview()).map(|when| {
            (
                p.accent,
                L::NewEvent.get().to_owned(),
                when,
                "calendar-new-preview",
            )
        }),
        None => c
            .editor
            .as_ref()
            .filter(|f| f.is_new())
            .and_then(|f| Some((f, f.preview()?)))
            .map(|(f, when)| {
                let title = f.title.text.trim();
                let title = if title.is_empty() {
                    L::NewEvent.get()
                } else {
                    title
                };
                (p.accent, title.to_owned(), when, "calendar-new-preview")
            }),
    };
    if let Some((color, title, when, key)) = proposed {
        for (i, date) in days.iter().enumerate() {
            let Some((a, b, ..)) = span_on(&when, *date) else {
                continue;
            };
            let size = [day_width - 6., grid.height(a, b)];
            columns = columns.child(
                proposal(p, color, &title, &when, size)
                    .key(format!("{key}-{date}"))
                    .absolute(i as f32 * day_width + 3., grid.y(a) + 1.)
                    .size(size[0], size[1]),
            );
        }
    }
    if let Some(index) = now_index.filter(|_| now_shown) {
        let y = grid.y(minute);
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
    let offset = c.time_offset.clone();
    let body = row()
        .key(if c.preferences.full_day {
            "midnight-grid"
        } else {
            "workday-grid"
        })
        .w_full()
        .h(grid_height)
        .min_h(grid_height)
        .on_mount(|s: &mut State, tx| {
            let start = if s.calendar.preferences.full_day {
                0.
            } else {
                8.
            };
            tx.scroll_to_instant(SCROLLER, 0., start * HOUR_HEIGHTS[s.calendar.zoom]);
        })
        .child(times)
        .child(columns);
    col()
        .key("calendar-timeline")
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(headers)
        .child(all_day)
        .children(crate::reminders::lane(s, p, &days, GUTTER, day_width))
        .child(
            scroll(col().w_full().child(body))
                .key(SCROLLER)
                .grow(1.)
                .on_scroll_offset(move |pos| offset.set(pos.offset[1])),
        )
}

glyph!(ZOOM_OUT, "M5 12h14");
glyph!(ZOOM_IN, "M5 12h14 M12 5v14");

pub(super) fn zoom_controls(s: &State, p: Palette) -> El {
    let zoom = s.calendar.zoom;
    row().center_y().children(
        [
            (
                "calendar-zoom-out",
                L::CalendarZoomOut,
                &ZOOM_OUT,
                zoom.checked_sub(1),
            ),
            (
                "calendar-zoom-in",
                L::CalendarZoomIn,
                &ZOOM_IN,
                (zoom + 1 < HOUR_HEIGHTS.len()).then_some(zoom + 1),
            ),
        ]
        .into_iter()
        .map(|(key, name, glyph, next)| {
            el().key(key)
                .label(name.get())
                .help(name.get())
                .role("button")
                .cursor(Cursor::Pointer)
                .size(26., 28.)
                .center()
                .radius(6.)
                .hover(p.hover)
                .focusable(true)
                .disabled(next.is_none())
                .child(rune::icon(glyph, 15.).color(if next.is_some() { p.muted } else { p.faint }))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    if let Some(next) = next {
                        let offset = s.calendar.time_offset.get();
                        let scale = HOUR_HEIGHTS[next] / HOUR_HEIGHTS[s.calendar.zoom];
                        let anchored = if offset > TOP {
                            TOP + (offset - TOP) * scale
                        } else {
                            offset
                        };
                        s.calendar.zoom = next;
                        tx.scroll_to_instant(SCROLLER, 0., anchored);
                    }
                })
        }),
    )
}

#[cfg(test)]
mod tests;
