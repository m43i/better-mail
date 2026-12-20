use super::*;
use crate::{
    i18n::calendar_locale,
    ui::{
        components::*,
        select::{Choice, Select},
        tags::tag_color,
    },
};
use mail_engine::universal::Query;
use rune::{Color, El, Icon, TextStyle, col, el, icon, row};
use std::cmp::Reverse;

glyph!(FLAG, "M5 21V4c6-4 9 4 15 0v10c-6 4-9-4-15 0");
glyph!(CHECK, "M5 12l4 4 10-10");
glyph!(DONE, "M21 12a9 9 0 1 1-5-8 M8 11l4 4 9-10");
glyph!(SORT, "M4 6h16M4 12h11M4 18h6");
glyph!(
    LOOP,
    "M4 10v-1a3 3 0 0 1 3-3h12l-3-3 M20 14v1a3 3 0 0 1-3 3H5l3 3 M16 9l3-3 M8 15l-3 3"
);

fn hue(filter: Filter, book: &ReminderBook, p: Palette) -> Color {
    tag_color(
        match filter {
            Filter::Today => TagColor::Blue,
            Filter::Flagged => TagColor::Orange,
            Filter::Scheduled => TagColor::Red,
            Filter::Completed => TagColor::Green,
            Filter::List(id) => book.list(id).map_or(TagColor::Blue, |l| l.color),
            Filter::All => return p.accent,
        },
        p,
    )
}

fn sidebar(s: &State, p: Palette, compact: bool) -> El {
    let r = &s.reminders;
    let today = Local::now().date_naive();
    let nav = |filter: Filter, key: String, glyph: &'static Icon, tile: bool| {
        let active = filter == r.filter;
        let name = filter.name(&r.book);
        let count = r
            .book
            .items
            .iter()
            .filter(|item| filter.accepts(item, today))
            .count();
        let color = hue(filter, &r.book, p);
        let symbol = row()
            .size(24., 24.)
            .radius(12.)
            .center()
            .fill(color)
            .child(icon(glyph, 15.).color(Color::WHITE));
        let content = if tile {
            col()
                .w(0.)
                .grow(1.)
                .padding(10.)
                .gap(6.)
                .radius(10.)
                .fill(if active { p.selected } else { p.card })
                .border(1., if active { p.accent } else { p.rule })
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .child(symbol)
                        .child(el().grow(1.))
                        .child(label(count.to_string(), TextStyle::new(21., 660.), p.ink)),
                )
                .child(label(name, NAV_ON, p.ink).truncate())
        } else {
            row()
                .w_full()
                .h(38.)
                .center_y()
                .gap(9.)
                .px(8.)
                .radius(8.)
                .fill(if active {
                    p.selected
                } else {
                    Color::TRANSPARENT
                })
                .child(symbol)
                .child(label(name, NAV, p.ink).min_w(0.).grow(1.).truncate())
                .child(label(count.to_string(), NAV, p.muted))
        };
        press(
            content.hover(if active { p.selected } else { p.hover }),
            key,
            name,
            move |s| s.reminders.choose(filter),
        )
        .checked(active)
    };
    let mut list = col()
        .w_full()
        .gap(8.)
        .child(
            row()
                .gap(7.)
                .center_y()
                .child(
                    label(L::Reminders.get(), HEADING, p.ink)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .children(compact.then(|| {
                    icon_button(p, "close-lists", L::Back, &CLOSE, |s| {
                        s.reminders.show_lists = false
                    })
                })),
        )
        .child(
            row()
                .w_full()
                .gap(8.)
                .child(nav(
                    Filter::Today,
                    "reminders-today".into(),
                    &CALENDAR,
                    true,
                ))
                .child(nav(
                    Filter::Scheduled,
                    "reminders-scheduled".into(),
                    &CLOCK,
                    true,
                )),
        )
        .child(
            row()
                .w_full()
                .gap(8.)
                .child(nav(Filter::All, "reminders-all".into(), &INBOX, true))
                .child(nav(
                    Filter::Flagged,
                    "reminders-flagged".into(),
                    &FLAG,
                    true,
                )),
        )
        .child(nav(
            Filter::Completed,
            "reminders-completed".into(),
            &DONE,
            false,
        ))
        .child(
            row()
                .pt(12.)
                .pl(8.)
                .center_y()
                .child(label(L::MyLists.get(), CAPTION, p.muted).grow(1.))
                .child(icon_button(p, "new-list", L::NewList, &PLUS, |s| {
                    s.reminders.list_editor(None)
                })),
        );
    let mut lists = col().w_full().gap(2.).child(nav(
        Filter::List(None),
        "reminders-default".into(),
        &REMINDERS,
        false,
    ));
    for l in &r.book.lists {
        lists = lists.child(nav(
            Filter::List(Some(l.id)),
            format!("list-{}", l.id),
            &REMINDERS,
            false,
        ));
    }
    list = list.child(lists);
    let aside = col()
        .key("reminder-lists")
        .h_full()
        .fill(p.side)
        .padding(14.)
        .border_sides([0., 1., 0., 0.], p.rule)
        .child(scroll(list));
    if compact {
        aside.grow(1.)
    } else {
        aside.w(264.)
    }
}

fn circle(
    key: String,
    name: &str,
    color: Color,
    done: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row().size(26., 26.).center().child(
            row()
                .size(19., 19.)
                .radius(10.)
                .center()
                .border(1.7, color)
                .fill(if done { color } else { Color::TRANSPARENT })
                .hover(color.alpha(0.25))
                .children(done.then(|| icon(&CHECK, 14.).color(Color::WHITE))),
        ),
        key,
        name,
        action,
    )
    .role("checkbox")
    .checked(done)
}

fn date_label(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        L::Today.get().into()
    } else if Some(day) == today.succ_opt() {
        L::Tomorrow.get().into()
    } else {
        day.format_localized("%a, %-d %b %Y", calendar_locale())
            .to_string()
    }
}

fn item(s: &State, p: Palette, r: &Reminder, agenda: bool, grouped: bool) -> El {
    let id = r.id;
    let done = r.completed.is_some();
    let tint = hue(Filter::List(r.list), &s.reminders.book, p);
    let mut meta = row().gap(6.).center_y().flex_wrap();
    let today = Local::now().date_naive();
    if !agenda && !matches!(s.reminders.filter, Filter::List(_)) {
        meta = meta.child(dot(tint, 7.)).child(
            label(s.reminders.list_name(r), META, p.muted)
                .min_w(0.)
                .truncate(),
        );
    }
    let mut due = String::new();
    if let Some(date) = r.date
        && (!agenda || grouped)
        && (!grouped || date < today)
    {
        due = date_label(date, today);
    }
    if let Some(time) = r.time {
        due = format!("{due} {}", time.format("%H:%M")).trim().to_owned();
    }
    if !due.is_empty() {
        let late = !done
            && r.date.is_some_and(|d| {
                d < today || d == today && r.time.is_some_and(|t| t < Local::now().time())
            });
        meta = meta.child(label(
            due,
            META,
            if late {
                tag_color(TagColor::Red, p)
            } else {
                p.muted
            },
        ));
    }
    if let Some(f) = r.repeat {
        meta = meta.child(icon(&LOOP, 14.).color(p.muted)).child(label(
            crate::calendar::frequency_label(Some(f)).get(),
            META,
            p.muted,
        ));
    }
    let mut lines = col().min_w(0.).grow(1.).gap(4.).child(
        row()
            .center_y()
            .gap(6.)
            .children((r.priority > 0).then(|| label("!".repeat(r.priority.into()), NAV_ON, tint)))
            .child(
                label(
                    &r.title,
                    if agenda { NAV_ON } else { BODY },
                    if done { p.muted } else { p.ink },
                )
                .min_w(0.)
                .shrink()
                .wrap_anywhere(),
            ),
    );
    if !agenda && !r.notes.is_empty() {
        lines = lines.child(label(&r.notes, NAV, p.muted).wrap_anywhere().max_lines(2));
    }
    lines = lines.child(meta);
    let mut block = col()
        .w_full()
        .gap(3.)
        .py(if agenda { 5. } else { 11. })
        .border_sides([0., 0., 1., 0.], p.rule)
        .child(
            row()
                .w_full()
                .gap(7.)
                .child(circle(
                    format!("complete-{id}"),
                    &r.title,
                    tint,
                    done,
                    move |s| s.change_reminder(Edit::Toggle(id), false),
                ))
                .child(press(
                    lines.py(3.).hover(p.hover).radius(5.),
                    format!("reminder-{id}"),
                    &r.title,
                    move |s| {
                        // The day overview edits in place, over the Mail page.
                        if s.screen == Screen::Mail {
                            s.open_reminder_editor(id);
                        } else {
                            s.edit_reminder(id);
                        }
                    },
                ))
                .children(r.message.as_deref().cloned().map(|link| {
                    icon_button(
                        p,
                        &format!("reminder-mail-{id}"),
                        L::OpenLinkedMail,
                        &MAIL,
                        move |s| s.open_reminder_mail(link.clone()),
                    )
                }))
                .child(
                    press(
                        row()
                            .size(28., 28.)
                            .center()
                            .radius(6.)
                            .hover(p.hover)
                            .child(icon(&FLAG, 17.).color(if r.flagged {
                                tag_color(TagColor::Orange, p)
                            } else {
                                p.faint
                            })),
                        format!("flag-{id}"),
                        L::Flagged.get(),
                        move |s| s.change_reminder(Edit::Flag(id), false),
                    )
                    .checked(r.flagged)
                    .help(L::Flagged.get()),
                ),
        );
    if !agenda {
        for t in &r.subtasks {
            let sub = t.id;
            block = block.child(
                row()
                    .pl(32.)
                    .gap(6.)
                    .center_y()
                    .child(circle(
                        format!("subtask-{id}-{sub}"),
                        &t.title,
                        tint,
                        t.done,
                        move |s| s.change_reminder(Edit::Check(id, sub), false),
                    ))
                    .child(
                        label(&t.title, NAV, if t.done { p.faint } else { p.ink })
                            .min_w(0.)
                            .shrink()
                            .wrap_anywhere(),
                    ),
            );
        }
    }
    block.key(format!("reminder-row-{id}"))
}

pub(crate) fn agenda_item(s: &State, p: Palette, r: &Reminder) -> El {
    item(s, p, r, true, false)
}
pub(crate) fn agenda(s: &State, p: Palette, day: NaiveDate) -> El {
    let mut items: Vec<_> = s
        .reminders
        .book
        .items
        .iter()
        .filter(|r| r.completed.is_none() && r.date == Some(day))
        .collect();
    items.sort_by_key(|r| r.time);
    let mut body = col()
        .w_full()
        .border_sides([1., 0., 0., 0.], p.rule)
        .pt(6.)
        .child(
            row()
                .center_y()
                .child(press(
                    label(L::Reminders.get(), CAPTION, p.muted).grow(1.),
                    "agenda-reminders",
                    L::Reminders.get(),
                    State::visit_reminders,
                ))
                .child(icon_button(
                    p,
                    "agenda-add-reminder",
                    L::NewReminder,
                    &PLUS,
                    State::new_reminder,
                )),
        );
    for r in items {
        body = body.child(agenda_item(s, p, r));
    }
    body
}

/// What is due today or overdue, for the day overview, with a way to add one.
pub(crate) fn overview(s: &State, p: Palette) -> El {
    let today = Local::now().date_naive();
    let mut items: Vec<_> = s
        .reminders
        .book
        .items
        .iter()
        .filter(|r| Filter::Today.accepts(r, today))
        .collect();
    items.sort_by_key(|r| (r.date, r.time.is_none(), r.time));
    let mut body = col().key("overview-reminders").w_full().child(
        row()
            .w_full()
            .pl(8.)
            .pt(6.)
            .center_y()
            .child(
                label(L::Reminders.get(), CAPTION, p.muted)
                    .role("heading")
                    .grow(1.),
            )
            .child(icon_button(
                p,
                "overview-add-reminder",
                L::NewReminder,
                &PLUS,
                State::new_reminder,
            )),
    );
    for r in items {
        body = body.child(item(s, p, r, true, true));
    }
    body
}

pub(crate) fn view(s: &State, p: Palette, width: f32) -> El {
    let r = &s.reminders;
    let compact = width < 750.;
    let mut shell = row()
        .key("reminders-view")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(p.bg);
    if !compact || r.show_lists {
        shell = shell.child(sidebar(s, p.sidebar(), compact));
        if compact {
            return shell;
        }
    }
    let today = Local::now().date_naive();
    let query = Query::new(&r.query.text);
    let mut items: Vec<_> = r
        .book
        .items
        .iter()
        .filter(|item| {
            r.filter.accepts(item, today)
                && (r.query.text.is_empty() || query.rank(&r.search_text(item)).is_some())
        })
        .collect();
    let completed = r.filter == Filter::Completed;
    let grouped = !completed && r.sort == Sort::Date;
    if completed {
        items.sort_by_key(|i| Reverse(i.completed));
    } else {
        match r.sort {
            Sort::Date => {
                items.sort_by_key(|r| (r.date.is_none(), r.date, r.time, Reverse(r.priority)))
            }
            Sort::Priority => items.sort_by_key(|r| Reverse(r.priority)),
            Sort::Title => items.sort_by_cached_key(|r| r.title.to_lowercase()),
        }
    }
    let tint = hue(r.filter, &r.book, p);
    let mut heading = row()
        .w_full()
        .center_y()
        .gap(8.)
        .children(compact.then(|| {
            icon_button(p, "show-lists", L::MyLists, &REMINDERS, |s| {
                s.reminders.show_lists = true
            })
        }))
        .child(
            label(
                r.filter.name(&r.book),
                if compact { HEADING } else { TITLE },
                tint,
            )
            .min_w(0.)
            .shrink()
            .truncate(),
        )
        .child(label(items.len().to_string(), HEADING, p.muted));
    if let Filter::List(Some(id)) = r.filter {
        heading = heading.child(icon_button(p, "edit-list", L::EditList, &PEN, move |s| {
            s.reminders.list_editor(Some(id))
        }));
    }
    heading = heading.child(el().grow(1.));
    if !completed {
        heading = heading
            .child(
                Select::new("reminder-sort", L::ReminderSort.get())
                    .choices(
                        [
                            (Sort::Date, "date", L::DueDate),
                            (Sort::Priority, "priority", L::Priority),
                            (Sort::Title, "title", L::EventTitle),
                        ]
                        .map(|(sort, key, name)| {
                            Choice::new(
                                format!("sort-{key}"),
                                name.get(),
                                r.sort == sort,
                                move |s| s.reminders.sort = sort,
                            )
                        }),
                    )
                    .trigger(
                        row()
                            .size(32., 32.)
                            .center()
                            .radius(7.)
                            .hover(p.hover)
                            .child(icon(&SORT, 18.).color(p.muted)),
                    )
                    .view(s, p),
            )
            .child(primary_icon_button(
                p,
                "new-reminder",
                L::NewReminder,
                &PLUS,
                State::new_reminder,
            ));
    }
    let mut body = col()
        .grow(1.)
        .min_w(0.)
        .h_full()
        .px(if compact { 14. } else { 30. })
        .py(16.)
        .gap(12.)
        .child(heading);
    if !completed {
        body = body.child(
            row()
                .w_full()
                .gap(8.)
                .center_y()
                .child(
                    form_input(&r.quick, p, "quick-reminder", L::QuickReminder.get())
                        .w(0.)
                        .grow(1.)
                        .disabled(s.busy.is_some())
                        .on_edit(|s: &mut State| &mut s.reminders.quick)
                        .on_submit(|s: &mut State, _| s.quick_add()),
                )
                .children(
                    (!r.quick.text.trim().is_empty())
                        .then(|| icon_button(p, "quick-save", L::Save, &CHECK, State::quick_add)),
                ),
        );
    }
    let mut list = col().w_full();
    if items.is_empty() {
        list = list.child(
            col()
                .w_full()
                .pt(76.)
                .gap(10.)
                .center()
                .child(icon(&DONE, 36.).color(p.faint))
                .child(label(L::EmptyReminders.get(), HEADING, p.muted)),
        );
    }
    let mut previous = None;
    for r in items {
        let date = r.date.map(|d| d.max(today.pred_opt().unwrap_or(today)));
        if grouped && previous != Some(date) {
            previous = Some(date);
            let late = date.is_some_and(|d| d < today);
            let title = if late {
                L::Overdue.get().into()
            } else {
                date.map_or_else(|| L::NoDate.get().to_owned(), |d| date_label(d, today))
            };
            list = list.child(
                label(
                    title,
                    NAV_ON,
                    if late {
                        tag_color(TagColor::Red, p)
                    } else {
                        p.muted
                    },
                )
                .pt(14.)
                .pb(4.),
            );
        }
        list = list.child(item(s, p, r, false, grouped));
    }
    shell.child(
        body.child(scroll(list).key("reminder-items").grow(1.))
            .child(notice(s, p)),
    )
}

/// Due items have their own lane, so they never reserve time on the appointment grid.
pub(crate) fn lane(
    s: &State,
    p: Palette,
    days: &[NaiveDate],
    gutter: f32,
    width: f32,
) -> Option<El> {
    let mut due = std::collections::BTreeMap::new();
    for r in &s.reminders.book.items {
        if let Some(date) = r.date
            && r.completed.is_none()
            && days.contains(&date)
        {
            due.entry(date).or_insert_with(Vec::new).push(r);
        }
    }
    if due.is_empty() {
        return None;
    }
    let mut lane = row().w_full().child(
        row().w(gutter).pt(6.).justify_end().pr(10.).child(
            icon(&REMINDERS, 16.)
                .color(p.muted)
                .help(L::Reminders.get()),
        ),
    );
    for d in days {
        let mut day = col().w(width).px(3.).py(2.);
        if let Some(items) = due.get_mut(d) {
            items.sort_by_key(|r| r.time);
            for r in items {
                let id = r.id;
                let title = r.time.map_or_else(
                    || r.title.clone(),
                    |t| format!("{} · {}", t.format("%H:%M"), r.title),
                );
                day = day.child(
                    row()
                        .w_full()
                        .center_y()
                        .child(circle(
                            format!("complete-{id}"),
                            &r.title,
                            hue(Filter::List(r.list), &s.reminders.book, p),
                            false,
                            move |s| s.change_reminder(Edit::Toggle(id), false),
                        ))
                        .child(
                            press(
                                label(&title, META, p.ink)
                                    .min_w(0.)
                                    .grow(1.)
                                    .truncate()
                                    .py(5.)
                                    .hover(p.hover),
                                format!("reminder-{id}"),
                                &title,
                                move |s| s.edit_reminder(id),
                            )
                            .help(title),
                        ),
                );
            }
        }
        lane = lane.child(day);
    }
    Some(
        scroll(lane)
            .key("timeline-reminders")
            .max_h(82.)
            .border_sides([0., 0., 1., 0.], p.rule),
    )
}
