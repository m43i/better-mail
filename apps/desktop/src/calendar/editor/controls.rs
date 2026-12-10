use super::{DateField, EventForm, Frequency, L, LocalAppointment, frequency_label};
use crate::{state::State, ui::components::*};
use rune::{Color, El, col, el, row};

fn save(s: &mut State) {
    let Some(f) = &s.calendar.editor else { return };
    let Some(event) = f.appointment() else {
        s.notice = L::BadEvent.get().into();
        return;
    };
    if let Some(account) = f.source {
        s.save_cloud_event(account, event);
        return;
    }
    let record = match f.local_record(event) {
        Ok(record) => record,
        Err(label) => {
            s.notice = label.get().into();
            return;
        }
    };
    s.run(
        L::Working,
        move |e| e.save_local_appointment(&record),
        |s, ()| {
            s.calendar.editor = None;
            s.calendar.detail = None;
            s.mirror_calendar_edit();
            s.reload_calendar();
        },
    );
}

pub(crate) fn view(s: &State, p: Palette, f: &EventForm) -> El {
    macro_rules! field {
        ($key:literal,$hint:expr,$name:ident) => {
            form_input(&f.$name, p, $key, $hint)
                .disabled(s.busy.is_some())
                .on_edit(|s: &mut State| {
                    let d = s.calendar.date;
                    &mut s
                        .calendar
                        .editor
                        .get_or_insert_with(|| EventForm::new(d))
                        .$name
                })
        };
    }
    let date_control = |field: DateField, input: El| {
        row()
            .w_full()
            .gap(2.)
            .center_y()
            .child(input.label(field.label().get()).w(0.).grow(1.).min_w(0.))
            .child(icon_button(
                p,
                field.trigger(),
                field.label(),
                &CALENDAR,
                move |s| {
                    let fallback = s.calendar.date;
                    if let Some(f) = &mut s.calendar.editor {
                        f.open_date_picker(field, fallback);
                    }
                },
            ))
    };
    let mut start = row().gap(10.).child(
        form_row(
            p,
            L::StartDate.get(),
            date_control(
                DateField::Start,
                field!("event-start-date", "YYYY-MM-DD", start_date),
            ),
        )
        .w(0.)
        .grow(1.),
    );
    let mut end = row().gap(10.).child(
        form_row(
            p,
            L::EndDate.get(),
            date_control(
                DateField::End,
                field!("event-end-date", "YYYY-MM-DD", end_date),
            ),
        )
        .w(0.)
        .grow(1.),
    );
    if !f.all_day {
        start = start.child(
            form_row(
                p,
                L::StartTime.get(),
                field!("event-start-time", "HH:MM", start_time),
            )
            .w(78.),
        );
        end = end.child(
            form_row(
                p,
                L::EndTime.get(),
                field!("event-end-time", "HH:MM", end_time),
            )
            .w(78.),
        );
    }
    let mut card = col().w_full().gap(10.);
    if s.calendar.detail.as_ref().is_some_and(|(source, e)| {
        source.is_none()
            && s.calendar
                .local_records
                .get(LocalAppointment::master_id(&e.id))
                .is_some_and(|r| r.recurrence.is_some())
    }) {
        card = card.child(label(L::EditSeries.get(), STRONG, p.ink));
    }
    card = card
        .child(crate::calendar::actions::destination(s, p, f))
        .child(form_row(
            p,
            L::EventTitle.get(),
            if f.is_new() {
                field!("event-title", "", title).autofocus()
            } else {
                field!("event-title", "", title)
            },
        ))
        .child(form_row(
            p,
            L::Location.get(),
            field!("event-location", "", location),
        ))
        .child(
            press(
                row()
                    .w_full()
                    .min_h(36.)
                    .gap(12.)
                    .center_y()
                    .child(label(L::AllDay.get(), BODY, p.ink).grow(1.).min_w(0.))
                    .child(switch_track(p, f.all_day)),
                "event-all-day",
                L::AllDay.get(),
                |s| {
                    if let Some(f) = &mut s.calendar.editor {
                        f.all_day = !f.all_day;
                    }
                },
            )
            .role("switch")
            .checked(f.all_day),
        )
        .child(start)
        .child(end);
    if f.source.is_none() {
        let mut segmented = row()
            .w_full()
            .flex_wrap()
            .padding(3.)
            .gap(2.)
            .radius(7.)
            .fill(p.side);
        for (freq, key) in [
            (None, "once"),
            (Some(Frequency::Daily), "daily"),
            (Some(Frequency::Weekly), "weekly"),
            (Some(Frequency::Monthly), "monthly"),
        ] {
            let name = frequency_label(freq);
            segmented = segmented.child(
                press(
                    row()
                        .w(0.)
                        .grow(1.)
                        .min_w(84.)
                        .min_h(28.)
                        .px(6.)
                        .center()
                        .radius(5.)
                        .fill(if freq == f.frequency {
                            p.selected
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover(p.hover)
                        .child(label(name.get(), META, p.ink).truncate()),
                    format!("repeat-{key}"),
                    name.get(),
                    move |s| {
                        if let Some(f) = &mut s.calendar.editor {
                            f.frequency = freq;
                        }
                    },
                )
                .role("radio")
                .checked(freq == f.frequency),
            );
        }
        card = card.child(form_row(p, L::Repeat.get(), segmented.role("radiogroup")));
        if f.frequency.is_some() {
            card = card.child(form_row(
                p,
                L::RepeatUntil.get(),
                date_control(
                    DateField::Until,
                    field!("repeat-until", "YYYY-MM-DD", until),
                ),
            ));
            if !f.all_day
                && let Some(z) = f.timezone
            {
                card = card.child(label(
                    format!("{} · {}", L::SeriesZone.get(), z),
                    META,
                    p.muted,
                ));
            }
        }
        let notes = rune::text_input(&f.notes, BODY)
            .key("event-notes")
            .min_h(48.)
            .max_h(96.)
            .w_full()
            .px(12.)
            .py(8.)
            .radius(7.)
            .fill(p.bg)
            .border(1., p.line)
            .color(p.ink)
            .caret(p.ink, p.selected)
            .focus_ring(2., 1., p.accent)
            .disabled(s.busy.is_some())
            .on_edit(|s: &mut State| {
                let d = s.calendar.date;
                &mut s
                    .calendar
                    .editor
                    .get_or_insert_with(|| EventForm::new(d))
                    .notes
            });
        card = card.child(form_row(p, L::EventNotes.get(), notes));
    }
    let heading = if f.is_new() {
        L::NewEvent
    } else {
        L::EditEvent
    };
    let mut footer = col().w_full().gap(10.);
    if !s.notice.is_empty() || s.busy.is_some() {
        footer = footer.child(notice(s, p));
    }
    footer = footer.child(
        row()
            .gap(8.)
            .child(el().grow(1.))
            .child(button(p, "cancel-event", L::Cancel, false, cancel))
            .child(button(p, "save-event", L::Save, true, save).default_button()),
    );
    col()
        .key("event-dialog")
        .role("dialog")
        .label(heading.get())
        .w_full()
        .max_w(480.)
        .min_h(0.)
        .shrink()
        .radius(14.)
        .border(1., p.line)
        .fill(p.card)
        .shadow(10., 32., Color::BLACK.alpha(0.28))
        .hit()
        .modal(false, cancel)
        .focus_return("calendar-view")
        .on_key(
            |s: &mut State, event: &rune::KeyEvent, _tx: &mut rune::Tx| {
                if event.key == rune::Key::Enter && (event.mods.cmd || event.mods.ctrl) {
                    save(s);
                    return true;
                }
                false
            },
        )
        .child(
            row()
                .w_full()
                .px(20.)
                .pt(16.)
                .pb(6.)
                .gap(8.)
                .center_y()
                .child(
                    label(heading.get(), HEADING, p.ink)
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(icon_button(
                    p,
                    "close-event-dialog",
                    L::Cancel,
                    &CLOSE,
                    cancel,
                )),
        )
        .child(scroll(card.px(20.).py(6.)).key("event-dialog-body"))
        .child(footer.px(20.).pt(6.).pb(16.))
}

/// Closes the form; an edit returns to the appointment's details.
fn cancel(s: &mut State) {
    s.calendar.editor = None;
    s.calendar.choosing_destination = None;
    s.notice.clear();
}
