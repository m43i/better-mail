use super::{EventForm, Period, editor, sidebar};
use crate::i18n::calendar_locale;
use crate::{
    i18n::Label as L,
    state::State,
    ui::{
        components::*,
        tags::{dark, tag_color, tinted_ink},
    },
};
use chrono::{Datelike, Days, Local, NaiveDate};
use mail_core::{
    Uuid,
    calendar::{Appointment, When},
};
use mail_engine::tags::TagTarget;
use rune::{Color, El, TextStyle, col, el, row};

glyph!(OPTIONS, "M3 7h8m4 0h6M3 17h3m4 0h11 M13 4v6 M8 14v6");
glyph!(PREV, "M14.5 6l-6 6 6 6");
glyph!(
    TODAY,
    "M4 5h16v15H4z M4 10h16 M8 3v4 M16 3v4 M10 13h4v4h-4z"
);
glyph!(NAVIGATOR, "M3 5h18v14H3z M9 5v14 M5 9h2 M5 12h2");
/// Calendar heading: quieter than the mail reader title so the grid leads.
const PERIOD_TITLE: TextStyle = TextStyle::new(21., 680.);
pub(super) const EVENT_TITLE: TextStyle = TextStyle::new(12.5, 620.).lh(16.);
pub(super) const EVENT_TIME: TextStyle = TextStyle::new(11.5, 500.).features("'tnum' 1");

pub(super) fn clock(e: &Appointment) -> String {
    match e.when {
        When::AllDay { .. } => L::AllDay.get().into(),
        When::Timed { start, end } => format!(
            "{}–{}",
            start.with_timezone(&Local).format("%H:%M"),
            end.with_timezone(&Local).format("%H:%M")
        ),
    }
}
pub(super) fn tint(source: Option<Uuid>, p: Palette) -> Color {
    source.map(account_tint).unwrap_or(p.accent)
}
/// The first visible tag colors an appointment; untagged ones use their calendar's color.
pub(super) fn event_color(s: &State, source: Option<Uuid>, e: &Appointment, p: Palette) -> Color {
    s.tags
        .book
        .on(&TagTarget::appointment(source, &e.id))
        .into_iter()
        .find(|t| !s.calendar.preferences.hidden_tags.contains(&t.id))
        .map_or_else(|| tint(source, p), |t| tag_color(t.color, p))
}
/// The soft surface behind an appointment.
pub(super) fn event_fill(color: Color, p: Palette) -> Color {
    p.bg.mix(color, if dark(p) { 0.15 } else { 0.11 })
}
pub(super) fn title_of(e: &Appointment) -> &str {
    if e.title.trim().is_empty() {
        L::NoSubject.get()
    } else {
        &e.title
    }
}
/// The spoken and tooltip description: title, time, place and tags.
pub(super) fn event_hint(s: &State, source: Option<Uuid>, e: &Appointment) -> String {
    let mut hint = format!("{} · {}", title_of(e), clock(e));
    if !e.location.is_empty() {
        hint = format!("{hint} · {}", e.location);
    }
    for tag in s.tags.book.on(&TagTarget::appointment(source, &e.id)) {
        hint = format!("{hint} · {}", tag.name);
    }
    hint
}
pub(super) fn event_key(source: Option<Uuid>, e: &Appointment, day: NaiveDate) -> String {
    format!("event-{}-{}-{day}", source.unwrap_or_default(), e.id)
}
fn open_event(source: Option<Uuid>, event: Appointment) -> impl Fn(&mut State) + 'static {
    move |s| {
        s.calendar.detail = Some((source, event.clone()));
        s.calendar.show_sidebar = false;
    }
}
/// An appointment in lists: a tinted block with a colored edge, its title and time.
pub(super) fn event_link(
    s: &State,
    p: Palette,
    source: Option<Uuid>,
    e: &Appointment,
    day: NaiveDate,
) -> El {
    let color = event_color(s, source, e, p);
    let mut when = clock(e);
    if !e.location.is_empty() {
        when = format!("{when} · {}", e.location);
    }
    press(
        row()
            .w_full()
            .radius(6.)
            .clip_rounded(6.)
            .fill(event_fill(color, p))
            .hover(p.bg.mix(color, 0.24))
            .child(el().w(3.).h_full().fill(color))
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .px(10.)
                    .py(7.)
                    .gap(2.)
                    .child(label(title_of(e), NAV_ON, tinted_ink(color, p)).wrap())
                    .child(label(when, EVENT_TIME, color.mix(p.ink, 0.25)).wrap()),
            ),
        event_key(source, e, day),
        &event_hint(s, source, e),
        open_event(source, e.clone()),
    )
}

fn header(s: &State, p: Palette, compact: bool, tight: bool, wide: bool) -> El {
    let c = &s.calendar;
    let mut modes = row()
        .key("calendar-modes")
        .role("radiogroup")
        .label(L::Calendar.get())
        .gap(1.)
        .padding(2.)
        .radius(8.)
        .fill(p.side)
        .focus_group();
    for (period, key, title) in [
        (Period::Day, "day", L::Day),
        (Period::Week, "week", L::Week),
        (Period::Month, "month", L::Month),
        (Period::Year, "year", L::Year),
    ] {
        let active = c.period == period;
        modes = modes.child(
            press(
                row()
                    .h(28.)
                    .px(if tight { 7. } else { 11. })
                    .center()
                    .radius(6.)
                    .fill(if active { p.card } else { Color::TRANSPARENT })
                    .border(1., if active { p.line } else { Color::TRANSPARENT })
                    .hover(if active { p.card } else { p.hover })
                    .child(label(
                        title.get(),
                        META,
                        if active { p.ink } else { p.muted },
                    )),
                format!("view-{key}"),
                title.get(),
                move |s| s.visit_calendar(s.calendar.date, period),
            )
            .role("radio")
            .checked(active),
        );
    }
    let title = if c.period == Period::Week
        && let Some(range) = c.range()
    {
        let start = range.start;
        let last = range.end.pred_opt().unwrap_or(start);
        format!(
            "{} – {}",
            start.format_localized(
                if start.month() == last.month() {
                    "%-d"
                } else {
                    "%-d %b"
                },
                calendar_locale()
            ),
            last.format_localized(
                if compact { "%-d %b" } else { "%-d %b %Y" },
                calendar_locale()
            )
        )
    } else {
        c.date
            .format_localized(
                match c.period {
                    Period::Year => "%Y",
                    Period::Day if tight => "%a, %-d %b",
                    Period::Day => "%A, %-d %B %Y",
                    _ => "%B %Y",
                },
                calendar_locale(),
            )
            .to_string()
    };
    let nav = row()
        .gap(1.)
        .center_y()
        .child(icon_button(p, "prev-month", L::Previous, &PREV, |s| {
            s.shift_calendar(false)
        }))
        .child(if tight {
            icon_button(p, "today", L::Today, &TODAY, |s| {
                s.visit_calendar(Local::now().date_naive(), s.calendar.period)
            })
        } else {
            button(p, "today", L::Today, false, |s| {
                s.visit_calendar(Local::now().date_naive(), s.calendar.period)
            })
        })
        .child(icon_button(p, "next-month", L::Next, &ARROW, |s| {
            s.shift_calendar(true)
        }));
    let actions = row()
        .gap(3.)
        .center_y()
        .child(icon_button(
            p,
            "calendar-options",
            L::CalendarPreferences,
            &OPTIONS,
            |s| {
                s.calendar.options = Some(s.calendar.preferences.clone());
                s.notice.clear();
            },
        ))
        .child(primary_icon_button(
            p,
            "new-event",
            L::NewEvent,
            &PLUS,
            |s| {
                s.calendar.editor = Some(EventForm::new(s.calendar.date));
                s.notice.clear();
            },
        ));
    let mut heading = row().center_y().gap(4.).min_w(0.);
    if !wide {
        heading = heading.child(
            icon_button(
                p,
                "show-calendar-sidebar",
                L::CalendarNavigator,
                &NAVIGATOR,
                |s| s.calendar.show_sidebar = true,
            )
            .expanded(false),
        );
    }
    heading = heading.child(
        label(&title, PERIOD_TITLE, p.ink)
            .key("calendar-title")
            .min_w(0.)
            .truncate()
            .help(title),
    );
    if compact {
        col()
            .w_full()
            .gap(8.)
            .child(heading.grow(1.).child(el().grow(1.)).child(nav))
            .child(
                row()
                    .center_y()
                    .gap(4.)
                    .child(modes)
                    .child(el().grow(1.))
                    .child(actions),
            )
    } else {
        row()
            .w_full()
            .h(HEADER_H - 8.)
            .center_y()
            .gap(10.)
            .child(heading.shrink())
            .child(nav)
            .child(el().grow(1.))
            .child(modes)
            .child(actions)
    }
}

pub fn view(s: &State, p: Palette, width: f32) -> El {
    let c = &s.calendar;
    // The context rail takes the window's right edge.
    let main = (width - 56.).max(0.);
    let wide = main >= 940.;
    let compact = main < 664.;
    let tight = main < 464.;
    let shell = row()
        .key("calendar-shell")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(p.bg);
    let panel = col()
        .key("calendar-view")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .padding(if compact { 10. } else { 20. })
        .pt(if compact { 10. } else { 8. })
        .gap(if compact { 10. } else { 6. })
        .fill(p.bg);
    if let Some(form) = &c.editor {
        let panel = panel.center().child(scroll(editor::view(s, p, form)));
        if let Some((field, picker)) = form.date_picker {
            return shell.child(panel.child(picker.view(
                c,
                p,
                field.label(),
                field.trigger(),
                move |s, action| {
                    let Some(f) = &mut s.calendar.editor else {
                        return;
                    };
                    match action {
                        super::picker::PickerAction::Pick(date) => f.pick_date(field, date),
                        super::picker::PickerAction::Page(month) => {
                            if let Some((_, picker)) = &mut f.date_picker {
                                picker.show_month(month);
                            }
                        }
                        super::picker::PickerAction::Dismiss => f.date_picker = None,
                    }
                },
            )));
        }
        return shell.child(panel);
    }
    if let Some((source, event)) = &c.detail {
        return shell.child(
            panel
                .center()
                .child(scroll(super::details::view(s, p, *source, event))),
        );
    }
    let mut shell = shell;
    if wide {
        shell = shell.child(sidebar::view(s, p, false));
    } else if c.show_sidebar {
        return shell.child(sidebar::view(s, p, true));
    }
    let content = main - if wide { sidebar::WIDTH } else { 0. } - if compact { 20. } else { 40. };
    let mut panel = panel.child(header(s, p, compact, tight, wide));
    if c.pending > 0 {
        panel = panel.child(label(L::Working.get(), META, p.muted));
    }
    if !c.warnings.is_empty() {
        panel = panel.child(label(c.warnings.join(" · "), META, p.muted).wrap());
    }
    if !s.notice.is_empty() && s.calendar.options.is_none() {
        panel = panel.child(notice(s, p));
    }
    panel = panel.child(match c.period {
        Period::Month => month(s, p, tight),
        Period::Year => year(s, p, content),
        Period::Week if content < 560. => agenda(s, p),
        _ => super::timeline::view(s, p, content),
    });
    let shell = shell.child(panel);
    if let Some(prefs) = &c.options {
        shell.child(super::options::view(s, p, prefs))
    } else {
        shell
    }
}

/// The day number, circled in the accent color for today.
pub(super) fn day_number(p: Palette, day: NaiveDate, ink: Color, size: f32) -> El {
    let today = day == Local::now().date_naive();
    let number = label(
        day.day().to_string(),
        TextStyle::new(12.5, if today { 700. } else { 550. }).features("'tnum' 1"),
        if today { p.on_accent } else { ink },
    );
    row()
        .min_w(if today { size } else { 0. })
        .h(size)
        .px(if today { 5. } else { 0. })
        .center()
        .radius(size / 2.)
        .fill(if today { p.accent } else { Color::TRANSPARENT })
        .child(number)
}

fn month(s: &State, p: Palette, compact: bool) -> El {
    let c = &s.calendar;
    let tags = &s.tags.book;
    let Some(range) = c.range() else { return col() };
    let mut grid = (if compact {
        col().min_h(300.).h(300.)
    } else {
        col().grow(1.).min_h(0.)
    })
    .gap(1.)
    .fill(p.rule)
    .clip_rounded(8.);
    let mut headers = row().gap(1.).fill(p.bg);
    for n in 0..7 {
        let d = range.start + Days::new(n);
        headers = headers.child(
            label(
                d.format_localized("%a", calendar_locale())
                    .to_string()
                    .to_uppercase(),
                CAPTION,
                p.faint,
            )
            .px(if compact { 4. } else { 9. })
            .py(6.)
            .w(0.)
            .grow(1.)
            .truncate(),
        );
    }
    grid = grid.child(headers);
    for w in 0..6 {
        let mut days = row().grow(1.).min_h(0.).gap(1.);
        for n in 0..7 {
            let d = range.start + Days::new(w * 7 + n);
            let outside = d.month() != c.date.month();
            let mut cell = col()
                .w(0.)
                .grow(1.)
                .h_full()
                .min_h(0.)
                .clip_rounded(0.)
                .padding(if compact { 3. } else { 5. })
                .gap(3.)
                .fill(if d == c.date {
                    p.bg.mix(p.selected, if dark(p) { 0.3 } else { 0.5 })
                } else if outside {
                    p.bg.mix(p.side, 0.5)
                } else {
                    p.bg
                })
                .hover(p.hover)
                .child(
                    day_number(p, d, if outside { p.faint } else { p.ink }, 22.)
                        .self_start()
                        .ml(2.),
                );
            let mut summary = d
                .format_localized("%A, %-d %B", calendar_locale())
                .to_string();
            let mut events = c.day_events(d, tags);
            if compact {
                let mut marks = row().gap(2.).px(3.);
                for (src, event) in events.by_ref().take(3) {
                    summary.push_str(" · ");
                    summary.push_str(&event.title);
                    marks = marks.child(dot(event_color(s, *src, event, p), 5.));
                }
                cell = cell.child(marks);
            } else {
                for (source, event) in events.by_ref().take(3) {
                    summary.push_str(" · ");
                    summary.push_str(&event.title);
                    let color = event_color(s, *source, event, p);
                    let time = match event.when {
                        When::Timed { start, .. } if event.when.days().0 == d => {
                            Some(start.with_timezone(&Local).format("%H:%M").to_string())
                        }
                        _ => None,
                    };
                    let all_day = time.is_none();
                    cell = cell.child(
                        row()
                            .w_full()
                            .h(20.)
                            .px(5.)
                            .gap(5.)
                            .center_y()
                            .radius(4.)
                            .fill(if all_day {
                                event_fill(color, p)
                            } else {
                                Color::TRANSPARENT
                            })
                            .child(el().size(3., 12.).radius(1.5).fill(color))
                            .children(time.map(|t| label(t, EVENT_TIME, p.muted)))
                            .child(
                                label(title_of(event), EVENT_TIME, tinted_ink(color, p))
                                    .min_w(0.)
                                    .shrink()
                                    .truncate(),
                            )
                            .help(event_hint(s, *source, event)),
                    );
                }
            }
            let rest = events.count();
            if rest > 0 {
                cell = cell
                    .child(label(format!("+{rest} {}", L::MoreEvents.get()), META, p.muted).px(5.));
            }
            days = days.child(
                press(cell, format!("day-{d}"), &summary, move |s| {
                    s.visit_calendar(d, if compact { Period::Month } else { Period::Day })
                })
                .help(summary),
            );
        }
        grid = grid.child(days);
    }
    if !compact {
        return grid;
    }
    let selected = c.date;
    let summary = selected
        .format_localized("%A, %-d %B", calendar_locale())
        .to_string();
    let mut agenda = col().gap(6.).child(
        row()
            .center_y()
            .gap(6.)
            .child(label(&summary, STRONG, p.ink).grow(1.).min_w(0.).wrap())
            .child(icon_button(
                p,
                "open-selected-day",
                L::Day,
                &ARROW,
                move |s| s.visit_calendar(selected, Period::Day),
            )),
    );
    let mut events = c.day_events(selected, tags).peekable();
    if events.peek().is_none() {
        agenda = agenda.child(label(L::NoEvents.get(), META, p.muted));
    }
    for (source, event) in events {
        agenda = agenda.child(event_link(s, p, *source, event, selected));
    }
    scroll(col().w_full().gap(12.).child(grid).child(agenda)).grow(1.)
}

/// A narrow week: each day with its appointments, separated by hairlines.
fn agenda(s: &State, p: Palette) -> El {
    let c = &s.calendar;
    let Some(range) = c.range() else { return col() };
    let mut days = col().w_full();
    let today = Local::now().date_naive();
    for n in 0..(range.end - range.start).num_days() {
        let d = range.start + Days::new(n as u64);
        if !c.show_day(d) {
            continue;
        }
        let title = d
            .format_localized("%A, %-d %B", calendar_locale())
            .to_string();
        let mut day = col()
            .w_full()
            .py(10.)
            .gap(6.)
            .border_sides([0., 0., 1., 0.], p.rule)
            .child(press(
                row()
                    .gap(8.)
                    .center_y()
                    .child(day_number(p, d, p.ink, 24.))
                    .child(label(
                        d.format_localized("%A", calendar_locale()).to_string(),
                        STRONG,
                        if d == today { p.accent } else { p.ink },
                    )),
                format!("day-{d}"),
                &title,
                move |s| s.visit_calendar(d, Period::Day),
            ));
        let mut events = c.day_events(d, &s.tags.book).peekable();
        if events.peek().is_none() {
            day = day.child(label(L::NoEvents.get(), META, p.faint).pl(32.));
        }
        for (src, event) in events {
            day = day.child(event_link(s, p, *src, event, d));
        }
        days = days.child(day);
    }
    scroll(days).grow(1.)
}

fn year(s: &State, p: Palette, width: f32) -> El {
    let c = &s.calendar;
    let Some(range) = c.range() else {
        return col();
    };
    let mut occupied = std::collections::BTreeSet::new();
    for (source, event) in &c.events {
        if !c.visible(&s.tags.book, *source, event) {
            continue;
        }
        let (start, end) = event.when.days();
        let mut day = start.max(range.start);
        let end = end.min(range.end);
        while day < end {
            occupied.insert(day);
            let Some(next) = day.succ_opt() else { break };
            day = next;
        }
    }
    let columns = if width < 520. {
        2
    } else if width < 860. {
        3
    } else {
        4
    };
    let mut grid = col().gap(10.);
    let mut line = row().gap(10.);
    let today = Local::now().date_naive();
    for m in 1..=12 {
        let Some(first) = NaiveDate::from_ymd_opt(c.date.year(), m, 1) else {
            continue;
        };
        let mut card = col()
            .w(0.)
            .grow(1.)
            .gap(2.)
            .padding(10.)
            .radius(8.)
            .border(1., p.rule)
            .fill(p.bg);
        let month = first.format_localized("%B", calendar_locale()).to_string();
        card = card.child(press(
            label(
                &month,
                STRONG,
                if first.month() == today.month() && first.year() == today.year() {
                    p.accent
                } else {
                    p.ink
                },
            )
            .pb(4.),
            format!("month-{m}"),
            &month,
            move |s| s.visit_calendar(first, Period::Month),
        ));
        let Some(start) = c.week_start(first) else {
            continue;
        };
        for week in 0..6 {
            let mut weekrow = row();
            for n in 0..7 {
                let d = start + Days::new(week * 7 + n);
                let has = occupied.contains(&d);
                let cell = row()
                    .w(0.)
                    .grow(1.)
                    .h(20.)
                    .center()
                    .radius(5.)
                    .fill(if d == today {
                        p.accent
                    } else if has {
                        p.selected
                    } else {
                        Color::TRANSPARENT
                    });
                weekrow = weekrow.child(if d.month() == m {
                    press(
                        cell.hover(p.hover).child(label(
                            d.day().to_string(),
                            FIGURE,
                            if d == today {
                                p.on_accent
                            } else if has {
                                p.accent
                            } else {
                                p.ink
                            },
                        )),
                        format!("year-day-{d}"),
                        &d.format_localized("%A, %-d %B %Y", calendar_locale())
                            .to_string(),
                        move |s| s.visit_calendar(d, Period::Day),
                    )
                } else {
                    cell
                });
            }
            card = card.child(weekrow);
        }
        line = line.child(card);
        if m % columns == 0 {
            grid = grid.child(line);
            line = row().gap(10.);
        }
    }
    scroll(grid).grow(1.)
}
