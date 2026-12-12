use super::*;
use crate::{
    calendar::{frequency_label, picker::PickerAction},
    ui::{
        components::*,
        select::{Choice, LightDismiss, Select, backdrop},
        tags::{color_name, tag_color},
    },
};
use mail_engine::Frequency;
use rune::{Color, El, col, el, row};

fn close(s: &mut State) {
    s.reminders.editor = None;
    s.open_select = None;
    s.notice.clear();
}

fn save(s: &mut State) {
    let Some(f) = &s.reminders.editor else { return };
    match f.edit() {
        Ok(edit) => s.change_reminder(edit, false),
        Err(label) => s.notice = label.get().into(),
    }
}

fn form(s: &mut State) -> &mut Editor {
    s.reminders
        .editor
        .get_or_insert_with(|| Editor::new(Subject::Item(Reminder::default()), String::new()))
}

fn fields(s: &State, p: Palette, f: &Editor) -> El {
    let title = if matches!(f.subject, Subject::List(_)) {
        L::ContactName
    } else {
        L::EventTitle
    };
    let mut body = col().w_full().gap(10.).child(form_row(
        p,
        title.get(),
        form_input(&f.title, p, "reminder-title", title.get())
            .autofocus()
            .on_edit(|s: &mut State| &mut form(s).title),
    ));
    let item = match &f.subject {
        Subject::List(list) => {
            let mut colors = row().w_full().gap(7.).flex_wrap();
            for color in TagColor::ALL {
                let active = list.color == color;
                let name = color_name(color).get();
                colors = colors.child(
                    press(
                        row()
                            .size(32., 32.)
                            .center()
                            .radius(16.)
                            .border(2., if active { p.ink } else { Color::TRANSPARENT })
                            .child(dot(tag_color(color, p), 22.)),
                        format!("list-color-{}", color.key()),
                        name,
                        move |s| {
                            if let Subject::List(l) = &mut form(s).subject {
                                l.color = color;
                            }
                        },
                    )
                    .help(name)
                    .checked(active),
                );
            }
            return body.child(form_row(p, L::TagColor.get(), colors));
        }
        Subject::Item(item) => item,
    };
    let list = std::iter::once(None)
        .chain(s.reminders.book.lists.iter().map(Some))
        .map(|l| {
            let id = l.map(|l| l.id);
            Choice::new(
                format!("reminder-list-{}", id.unwrap_or_default()),
                l.map_or(L::Reminders.get(), |l| l.name.as_str()),
                item.list == id,
                move |s| {
                    if let Subject::Item(r) = &mut form(s).subject {
                        r.list = id;
                    }
                },
            )
            .swatch(tag_color(l.map_or(TagColor::Blue, |l| l.color), p))
        });
    let select = |key: &str, name: L, choices: Vec<Choice>| {
        form_row(
            p,
            name.get(),
            Select::new(key, name.get())
                .choices(choices)
                .view(s, p)
                .border(1., p.line)
                .radius(7.),
        )
    };
    body = body.child(select("reminder-list", L::ReminderList, list.collect()));
    let date = row()
        .w_full()
        .center_y()
        .gap(3.)
        .child(
            form_input(&f.date, p, "reminder-date", "YYYY-MM-DD")
                .w(0.)
                .grow(1.)
                .label(L::DueDate.get())
                .on_edit(|s: &mut State| &mut form(s).date),
        )
        .child(icon_button(p, "pick-due", L::DueDate, &CALENDAR, |s| {
            let f = form(s);
            f.picker = Some(DatePicker::new(
                f.date.text.trim().parse().ok(),
                Local::now().date_naive(),
                None,
                None,
            ));
        }));
    body = body.child(
        row()
            .gap(8.)
            .child(form_row(p, L::DueDate.get(), date).w(0.).grow(1.))
            .child(
                form_row(
                    p,
                    L::DueTime.get(),
                    form_input(&f.time, p, "reminder-time", "HH:MM")
                        .label(L::DueTime.get())
                        .on_edit(|s: &mut State| &mut form(s).time),
                )
                .w(88.),
            ),
    );
    let mut dates = row().gap(6.).flex_wrap();
    let today = Local::now().date_naive();
    for (key, name, day) in [
        ("today", L::Today, Some(today)),
        ("tomorrow", L::Tomorrow, today.succ_opt()),
        ("none", L::NoDate, None),
    ] {
        dates = dates.child(press(
            label(name.get(), META, p.accent)
                .px(7.)
                .py(5.)
                .radius(6.)
                .hover(p.hover),
            format!("due-{key}"),
            name.get(),
            move |s| {
                let f = form(s);
                f.date = TextEdit::new(day.map(|d| d.to_string()).unwrap_or_default());
                if day.is_none() {
                    f.time = Default::default();
                    if let Subject::Item(r) = &mut f.subject {
                        r.repeat = None;
                    }
                }
            },
        ));
    }
    body = body.child(dates);
    let repeat = [
        ("none", None),
        ("daily", Some(Frequency::Daily)),
        ("weekly", Some(Frequency::Weekly)),
        ("monthly", Some(Frequency::Monthly)),
    ]
    .into_iter()
    .map(|(key, freq)| {
        Choice::new(
            format!("reminder-repeat-{key}"),
            frequency_label(freq).get(),
            item.repeat == freq,
            move |s| {
                if let Subject::Item(r) = &mut form(s).subject {
                    r.repeat = freq;
                }
            },
        )
    });
    let priority = [
        L::NoPriority,
        L::PriorityLow,
        L::PriorityMedium,
        L::PriorityHigh,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, name)| {
        Choice::new(
            format!("priority-{i}"),
            name.get(),
            usize::from(item.priority) == i,
            move |s| {
                if let Subject::Item(r) = &mut form(s).subject {
                    r.priority = i as u8;
                }
            },
        )
    });
    let multiline = |edit: &TextEdit, key: &str, name: L| {
        rune::text_input(edit, BODY)
            .key(key)
            .label(name.get())
            .placeholder(name.get(), p.muted)
            .min_h(54.)
            .max_h(112.)
            .w_full()
            .px(10.)
            .py(7.)
            .radius(7.)
            .fill(p.bg)
            .border(1., p.line)
            .color(p.ink)
            .caret(p.ink, p.selected)
            .focus_ring(2., 1., p.accent)
    };
    body.child(
        row()
            .w_full()
            .gap(8.)
            .child(
                select("reminder-repeat", L::Repeat, repeat.collect())
                    .w(0.)
                    .grow(1.),
            )
            .child(
                select("reminder-priority", L::Priority, priority.collect())
                    .w(0.)
                    .grow(1.),
            ),
    )
    .child(
        press(
            row()
                .w_full()
                .h(32.)
                .center_y()
                .child(label(L::Flagged.get(), NAV, p.ink).grow(1.))
                .child(switch_track(p, item.flagged)),
            "reminder-flag",
            L::Flagged.get(),
            |s| {
                if let Subject::Item(r) = &mut form(s).subject {
                    r.flagged = !r.flagged;
                }
            },
        )
        .role("switch")
        .checked(item.flagged),
    )
    .child(form_row(
        p,
        L::EventNotes.get(),
        multiline(&f.notes, "reminder-notes", L::EventNotes)
            .on_edit(|s: &mut State| &mut form(s).notes),
    ))
    .child(form_row(
        p,
        L::Subtasks.get(),
        multiline(&f.subtasks, "reminder-subtasks", L::SubtaskHint)
            .on_edit(|s: &mut State| &mut form(s).subtasks),
    ))
    .child(label(L::ReminderAlertHint.get(), META, p.muted).wrap())
}

pub(crate) fn overlay(s: &State, p: Palette, root: El) -> El {
    let Some(f) = &s.reminders.editor else {
        return root;
    };
    let (id, existing, new, edit, remove) = match &f.subject {
        Subject::List(l) => (
            l.id,
            s.reminders.book.list(Some(l.id)).is_some(),
            L::NewList,
            L::EditList,
            L::RemoveList,
        ),
        Subject::Item(r) => (
            r.id,
            s.reminders.book.items.iter().any(|i| i.id == r.id),
            L::NewReminder,
            L::EditReminder,
            L::RemoveReminder,
        ),
    };
    let heading = if existing { edit } else { new };
    let mut card = col()
        .key("reminder-editor")
        .role("dialog")
        .label(heading.get())
        .w_full()
        .max_w(458.)
        .min_h(0.)
        .shrink()
        .gap(12.)
        .padding(18.)
        .radius(14.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(10., 32., Color::BLACK.alpha(0.25))
        .light_dismiss(close)
        .modal_scope("window")
        .focus_return(&f.trigger)
        .child(label(heading.get(), HEADING, p.ink));
    if f.confirm {
        let list = matches!(f.subject, Subject::List(_));
        card = card.child(label(remove.get(), BODY, p.ink).wrap()).child(
            row()
                .gap(8.)
                .child(el().grow(1.))
                .child(button(p, "keep-reminder", L::Cancel, false, |s| {
                    form(s).confirm = false
                }))
                .child(button(p, "confirm-removal", L::Delete, true, move |s| {
                    s.change_reminder(
                        if list {
                            Edit::RemoveList(id)
                        } else {
                            Edit::Delete(id)
                        },
                        false,
                    )
                })),
        );
    } else {
        card = card
            .child(scroll(fields(s, p, f)).key("reminder-fields"))
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .children(existing.then(|| {
                        icon_button(p, "remove-reminder", L::Delete, &TRASH, |s| {
                            form(s).confirm = true
                        })
                    }))
                    .child(el().grow(1.))
                    .child(button(p, "cancel-reminder", L::Cancel, false, close))
                    .child(button(p, "save-reminder", L::Save, true, save).default_button()),
            );
    }
    let mut root = root.child(backdrop(0.24).padding(12.).child(card.child(notice(s, p))));
    if let Some(picker) = &f.picker {
        root = root.child(
            picker.view(&s.calendar, p, L::DueDate, "pick-due", |s, action| {
                let f = form(s);
                match action {
                    PickerAction::Pick(d) => {
                        f.date = TextEdit::new(d.to_string());
                        f.picker = None;
                    }
                    PickerAction::Page(d) => {
                        if let Some(p) = &mut f.picker {
                            p.show_month(d);
                        }
                    }
                    PickerAction::Dismiss => f.picker = None,
                }
            }),
        );
    }
    root
}
