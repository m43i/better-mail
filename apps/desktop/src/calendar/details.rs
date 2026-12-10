use super::{
    actions,
    editor::{EventForm, frequency_label},
    views::clock,
};
use crate::{i18n::Label as L, state::State, ui::components::*};
use mail_core::{
    Uuid,
    calendar::{Appointment, When},
};
use mail_engine::LocalAppointment;
use rune::{El, col, el, row};

pub(super) fn view(s: &State, p: Palette, source: Option<Uuid>, event: &Appointment) -> El {
    let source_name = s
        .accounts
        .iter()
        .find(|a| Some(a.id) == source)
        .map_or(L::LocalCalendar.get(), |a| &a.email);
    let (first, end) = event.when.days();
    let last = end.pred_opt().unwrap_or(first);
    let day = |d: chrono::NaiveDate| {
        d.format_localized("%a, %-d %b %Y", crate::i18n::calendar_locale())
            .to_string()
    };
    let date = if first == last {
        day(first)
    } else {
        format!("{} – {}", day(first), day(last))
    };
    let mut card = col()
        .w_full()
        .max_w(448.)
        .padding(22.)
        .gap(12.)
        .radius(12.)
        .border(1., p.line)
        .fill(p.card)
        .child(
            row()
                .gap(7.)
                .center_y()
                .child(dot(super::views::event_color(s, source, event, p), 8.))
                .child(label(source_name, META, p.muted).min_w(0.).truncate()),
        )
        .child(label(&event.title, TITLE, p.ink).wrap())
        .child(label(format!("{date} · {}", clock(event)), BODY, p.ink).wrap());
    if !event.location.is_empty() {
        card = card.child(label(&event.location, BODY, p.muted).wrap());
    }
    let master = LocalAppointment::master_id(&event.id);
    let record = source
        .is_none()
        .then(|| s.calendar.local_records.get(master))
        .flatten();
    let series = record.and_then(|r| r.recurrence.as_ref());
    if let Some(rule) = series {
        let mut description = frequency_label(Some(rule.frequency)).get().to_owned();
        if let Some(last) = rule.until {
            description = format!("{description} {} {last}", L::CalendarUntil.get());
        }
        if matches!(event.when, When::Timed { .. }) {
            description = format!("{description} · {}", rule.timezone);
        }
        card = card.child(label(description, META, p.muted).wrap());
    }
    if let Some(record) = record
        && !record.notes.trim().is_empty()
    {
        card = card.child(el().w_full().h(1.).fill(p.line)).child(
            label(&record.notes, BODY, p.ink)
                .wrap_anywhere()
                .selectable(true),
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
    } else {
        let mut buttons = row()
            .gap(6.)
            .center_y()
            .child(icon_button(p, "back-calendar", L::Back, &CLOSE, |s| {
                s.calendar.detail = None;
                s.calendar.delete_prompt = None;
                s.notice.clear();
            }))
            .child(el().grow(1.));
        if s.can_edit_calendar(source) {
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
            buttons = buttons.child(if series.is_some() {
                button(p, "edit-event", L::EditSeries, false, edit)
            } else {
                icon_button(p, "edit-event", L::Edit, &PEN, edit)
            });
            let id = event.id.clone();
            buttons = buttons.child(icon_button(
                p,
                "delete-event",
                if series.is_some() {
                    L::DeleteSeries
                } else {
                    L::Delete
                },
                &TRASH,
                move |s| s.calendar.delete_prompt = Some((source, id.clone())),
            ));
        }
        card = card.child(buttons);
    }
    card.child(actions::reconnect(s, p, source))
        .child(notice(s, p))
}
