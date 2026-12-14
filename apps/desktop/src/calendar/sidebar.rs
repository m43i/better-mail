//! The date navigator with calendar and tag visibility. Every change here stays on this device.
use super::{
    Period,
    views::{
        clock, collection_color, collection_name, event_hint, event_key, is_past, tint, title_of,
    },
};
use crate::{
    i18n::{Label as L, calendar_locale},
    state::State,
    ui::{
        components::*,
        tags::{tag_color, tinted_ink},
    },
};
use chrono::{Datelike, Days, Local, Months, NaiveDate};
use mail_core::Uuid;
use rune::{Color, El, TextStyle, col, el, icon, row};

pub(super) const WIDTH: f32 = 252.;
glyph!(PREV, "M14.5 6l-6 6 6 6");
glyph!(TICK, "M5 12l4 4L19 7");
glyph!(MORE, "M5.5 12h.01 M12 12h.01 M18.5 12h.01");
const DAY: TextStyle = TextStyle::new(12.5, 500.).features("'tnum' 1");
const DAY_ON: TextStyle = TextStyle::new(12.5, 650.).features("'tnum' 1");
const YEAR: TextStyle = TextStyle::new(15., 450.);

/// The month the navigator shows.
pub(super) fn month(s: &State) -> NaiveDate {
    let c = &s.calendar;
    c.navigator.or_else(|| c.date.with_day(1)).unwrap_or(c.date)
}

fn navigator(s: &State, p: Palette) -> El {
    let c = &s.calendar;
    let shown = month(s);
    let today = Local::now().date_naive();
    let mut grid = col()
        .key("calendar-navigator")
        .role("grid")
        .label(L::CalendarNavigator.get())
        .w_full()
        .px(10.)
        .gap(2.)
        .focus_group();
    let Some(start) = c.week_start(shown) else {
        return grid;
    };
    let mut initials = row().w_full().a11y_hidden();
    for n in 0..7 {
        let day = start + Days::new(n);
        let name = day
            .format_localized("%a", calendar_locale())
            .to_string()
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default();
        initials = initials.child(
            row()
                .w(0.)
                .grow(1.)
                .h(26.)
                .center()
                .child(label(name, CAPTION, p.faint)),
        );
    }
    grid = grid.child(initials);
    let period = if c.period == Period::Year {
        Period::Day
    } else {
        c.period
    };
    // The week in view reads as a soft band, as long as the grid shows a day or a week.
    let band = matches!(c.period, Period::Day | Period::Week)
        .then(|| c.week_start(c.date))
        .flatten();
    for week in 0..6 {
        let first = start + Days::new(week * 7);
        let banded = band == Some(first);
        let mut line = row().w_full().role("row").radius(9.).fill(if banded {
            p.hover
        } else {
            Color::TRANSPARENT
        });
        if banded {
            line = line.key("navigator-week");
        }
        for n in 0..7 {
            let d = first + Days::new(n);
            let selected = d == c.date;
            let current = d.month() == shown.month();
            let ink = if d == today {
                tinted_ink(p.accent, p)
            } else if selected || current {
                p.ink
            } else {
                p.faint
            };
            let cell = row()
                .w(0.)
                .grow(1.)
                .h(32.)
                .center()
                .radius(8.)
                .fill(if selected { p.card } else { Color::TRANSPARENT })
                .border(1., if selected { p.line } else { Color::TRANSPARENT })
                .hover(if selected { p.card } else { p.hover })
                .child(label(
                    d.day().to_string(),
                    if selected || d == today { DAY_ON } else { DAY },
                    ink,
                ));
            let name = d
                .format_localized("%A, %-d %B %Y", calendar_locale())
                .to_string();
            line = line.child(
                press(cell, format!("navigator-day-{d}"), &name, move |s| {
                    s.visit_calendar(d, period);
                    s.calendar.show_sidebar = false;
                })
                .role("gridcell")
                .focus_selected(selected),
            );
        }
        grid = grid.child(line);
    }
    grid
}

/// Today's appointments in time order, each with its time; the ones already over are struck
/// through.
fn today_list(s: &State, p: Palette) -> El {
    let c = &s.calendar;
    let today = Local::now().date_naive();
    let mut list = col().key("calendar-today-list").w_full().px(10.).gap(2.);
    let mut events: Vec<_> = c.day_events(today, &s.tags.book).collect();
    if events.is_empty() {
        return list.child(label(L::NoEvents.get(), NAV, p.faint).px(10.).py(4.));
    }
    // All-day appointments lead, then the rest by their start.
    events.sort_by_key(|(_, e)| match e.when {
        mail_core::calendar::When::AllDay { .. } => None,
        mail_core::calendar::When::Timed { start, .. } => Some(start),
    });
    for (source, event) in events {
        let past = is_past(event);
        let title = title_of(event);
        let mut name = label(title, NAV_ON, if past { p.muted } else { p.ink })
            .min_w(0.)
            .truncate();
        if past {
            name = name.strike(0, title.len(), None);
        }
        let open = event.clone();
        let source = *source;
        list = list.child(press(
            col()
                .w_full()
                .px(10.)
                .py(6.)
                .gap(2.)
                .radius(8.)
                .hover(p.hover)
                .child(name)
                .child(label(clock(event), FIGURE, p.muted).truncate()),
            format!("sidebar-today-{}", event_key(source, event, today)),
            &event_hint(s, source, event),
            move |s: &mut State| {
                s.calendar.detail = Some((source, open.clone()));
                s.calendar.show_sidebar = false;
            },
        ));
    }
    list
}

fn caption(p: Palette, name: L, trailing: Option<El>) -> El {
    row()
        .w_full()
        .h(30.)
        .mt(12.)
        .pl(20.)
        .pr(10.)
        .center_y()
        .child(label(name.get(), CAPTION, p.faint).grow(1.))
        .children(trailing)
}

/// A check box in the item's color followed by its name. Hidden items read struck through.
fn visibility(p: Palette, name: &str, color: Color, visible: bool) -> El {
    let check = row()
        .size(15., 15.)
        .center()
        .radius(4.)
        .fill(if visible { color } else { Color::TRANSPARENT })
        .border(1.5, if visible { color } else { p.line });
    let check = if visible {
        check.child(icon(&TICK, 11.).color(Color::WHITE))
    } else {
        check
    };
    let text = label(name, NAV, if visible { p.ink } else { p.muted })
        .grow(1.)
        .min_w(0.)
        .truncate();
    let text = if visible {
        text
    } else {
        text.strike(0, name.len(), None)
    };
    row()
        .w_full()
        .h(30.)
        .px(10.)
        .gap(10.)
        .center_y()
        .radius(7.)
        .hover(p.hover)
        .child(check)
        .child(text)
        .help(name)
}

pub(super) fn view(s: &State, p: Palette, compact: bool) -> El {
    let p = p.sidebar();
    let c = &s.calendar;
    let shown = month(s);
    let title = shown
        .format_localized("%B %Y", calendar_locale())
        .to_string();
    let mut header = row()
        .h(HEADER_H)
        .pl(20.)
        .pr(12.)
        .gap(6.)
        .center_y()
        .child(
            row()
                .key("navigator-title")
                .label(&title)
                .grow(1.)
                .min_w(0.)
                .gap(5.)
                .child(
                    label(
                        shown.format_localized("%B", calendar_locale()).to_string(),
                        STRONG,
                        p.ink,
                    )
                    .min_w(0.)
                    .shrink()
                    .truncate(),
                )
                .child(label(shown.format("%Y").to_string(), YEAR, p.muted)),
        )
        .child(outlined_glyph_button(
            p,
            "navigator-prev",
            L::PreviousMonth,
            &PREV,
            28.,
            move |s| {
                s.calendar.navigator = shown.checked_sub_months(Months::new(1));
            },
        ))
        .child(outlined_glyph_button(
            p,
            "navigator-next",
            L::NextMonth,
            &ARROW,
            28.,
            move |s| {
                s.calendar.navigator = shown.checked_add_months(Months::new(1));
            },
        ));
    if compact {
        header = header.child(glyph_button(
            p,
            "hide-calendar-sidebar",
            L::Back,
            &CLOSE,
            28.,
            |s| s.calendar.show_sidebar = false,
        ));
    }
    let mut body = col().w_full().pb(16.).child(navigator(s, p));
    body = body
        .child(el().h(1.).mx(20.).mt(10.).fill(p.rule))
        .child(caption(p, L::TodaysAppointments, None))
        .child(today_list(s, p));
    body = body.child(caption(p, L::Calendars, None));
    let sources = std::iter::once((None, L::LocalCalendar.get()))
        .chain(s.accounts.iter().map(|a| (Some(a.id), a.email.as_str())));
    let mut calendars = col().w_full().px(10.).gap(1.);
    for (source, name) in sources {
        let visible = !c.preferences.hidden_sources.contains(&source);
        calendars = calendars.child(
            press(
                visibility(p, name, tint(source, p), visible),
                format!("sidebar-calendar-{}", source.unwrap_or(Uuid::nil())),
                name,
                move |s| {
                    s.change_calendar_preferences(|prefs| {
                        if !prefs.hidden_sources.remove(&source) {
                            prefs.hidden_sources.insert(source);
                        }
                    })
                },
            )
            .role("checkbox")
            .checked(visible),
        );
        if let Some(account) = source
            && let Some(collections) = c.collections.get(&account)
        {
            for calendar in collections {
                let id = calendar.id.clone();
                let name = collection_name(calendar);
                let checked = visible && c.preferences.collection_visible(account, Some(&id));
                calendars = calendars.child(
                    press(
                        visibility(p, name, collection_color(account, calendar), checked).ml(16.),
                        format!("sidebar-collection-{account}-{id}"),
                        name,
                        move |s| {
                            s.change_calendar_preferences(|prefs| {
                                prefs.toggle_collection(account, &id)
                            })
                        },
                    )
                    .role("checkbox")
                    .checked(checked)
                    .disabled(!visible),
                );
            }
        }
    }
    body = body.child(calendars);
    body = body.child(caption(
        p,
        L::Tags,
        Some(glyph_button(
            p,
            "calendar-new-tag",
            L::NewTag,
            &PLUS,
            26.,
            |s| s.new_tag(None, "calendar-new-tag"),
        )),
    ));
    let mut tags = col().w_full().px(10.).gap(1.);
    if s.tags.book.tags().is_empty() {
        tags = tags.child(
            col()
                .px(10.)
                .py(4.)
                .gap(4.)
                .child(label(L::NoTags.get(), NAV, p.muted))
                .child(label(L::TagsDevice.get(), META, p.faint).wrap()),
        );
    }
    for tag in s.tags.book.tags() {
        let id = tag.id;
        let visible = !c.preferences.hidden_tags.contains(&id);
        let edit_key = format!("edit-tag-{id}");
        let return_to = edit_key.clone();
        tags = tags.child(
            row()
                .w_full()
                .center_y()
                .child(
                    press(
                        visibility(p, &tag.name, tag_color(tag.color, p), visible),
                        format!("sidebar-tag-{id}"),
                        &format!("{} · {}", L::ShowTagged.get(), tag.name),
                        move |s| {
                            s.change_calendar_preferences(|prefs| {
                                if !prefs.hidden_tags.remove(&id) {
                                    prefs.hidden_tags.insert(id);
                                }
                            })
                        },
                    )
                    .role("checkbox")
                    .checked(visible)
                    .grow(1.)
                    .min_w(0.),
                )
                .child(glyph_button(
                    p,
                    &edit_key,
                    L::EditTag,
                    &MORE,
                    26.,
                    move |s| s.edit_tag(id, &return_to),
                )),
        );
    }
    body = body.child(tags);
    let sidebar = col()
        .key("calendar-sidebar")
        .h_full()
        .fill(p.side)
        .border_sides([0., 1., 0., 0.], p.rule)
        .child(header)
        .child(scroll(body).key("calendar-sidebar-scroll").grow(1.))
        .child(
            row()
                .w_full()
                .px(10.)
                .py(10.)
                .border_sides([1., 0., 0., 0.], p.rule)
                .child(press(
                    row()
                        .w_full()
                        .h(32.)
                        .px(10.)
                        .gap(10.)
                        .center_y()
                        .radius(7.)
                        .hover(p.hover)
                        .child(icon(&PLUS, 15.).color(p.muted))
                        .child(label(L::NewEvent.get(), NAV, p.ink).truncate()),
                    "sidebar-new-event",
                    L::NewEvent.get(),
                    |s| {
                        s.calendar.editor = Some(super::EventForm::new(s.calendar.date));
                        s.calendar.show_sidebar = false;
                        s.notice.clear();
                    },
                )),
        );
    if compact {
        sidebar.grow(1.).min_w(0.)
    } else {
        sidebar.w(WIDTH)
    }
}
