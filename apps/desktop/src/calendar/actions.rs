use super::EventForm;
use crate::{i18n::Label as L, state::State, ui::components::*};
use mail_core::{MailError, Result, Uuid, calendar::Appointment};
use mail_engine::{Engine, Snapshot, writable_calendar};
use rune::{El, col, el, icon, row};

impl State {
    pub fn can_edit_appointment(&self, source: Option<Uuid>, event: &Appointment) -> bool {
        (event.calendar_id.is_none()
            || self
                .calendar
                .collection(source, event)
                .is_some_and(|calendar| calendar.writable))
            && source.is_none_or(|id| {
                self.accounts
                    .iter()
                    .any(|a| a.id == id && writable_calendar(&a.provider))
            })
    }
    pub fn save_cloud_event(&mut self, account: Uuid, event: Appointment) {
        let original = match &self.calendar.detail {
            Some((Some(owner), original)) if *owner == account && original.id == event.id => {
                Some(original.clone())
            }
            None => None,
            Some(_) => {
                self.notice = L::BadEvent.get().into();
                return;
            }
        };
        self.write_calendar(
            account,
            move |engine| match original {
                Some(original) => engine.update_cloud_appointment(account, &original, &event),
                None => {
                    let request = Uuid::parse_str(&event.id)
                        .map_err(|_| MailError::Invalid("Invalid appointment draft.".into()))?;
                    engine.create_cloud_appointment(account, request, &event)
                }
            },
            move |s, event| {
                s.calendar
                    .events
                    .retain(|(source, e)| *source != Some(account) || e.id != event.id);
                s.calendar.events.push((Some(account), event.clone()));
                s.calendar.detail = Some((Some(account), event));
                s.calendar.editor = None;
            },
        );
    }
    pub fn delete_cloud_event(&mut self, account: Uuid, id: String) {
        let target = id.clone();
        self.write_calendar(
            account,
            move |engine| engine.delete_cloud_appointment(account, &target),
            move |s, ()| {
                s.calendar
                    .events
                    .retain(|(source, e)| *source != Some(account) || e.id != id);
                s.calendar.detail = None;
            },
        );
    }

    fn write_calendar<T: Send + 'static>(
        &mut self,
        account: Uuid,
        write: impl FnOnce(&mut Engine) -> Result<Snapshot<T>> + Send + 'static,
        apply: impl FnOnce(&mut State, T) + Send + 'static,
    ) {
        self.run(
            L::Working,
            move |engine| Ok(write(engine)),
            move |s, result| match result {
                Ok(snapshot) => {
                    apply(s, snapshot.value);
                    s.calendar.reconnect_calendar = None;
                    s.notice = snapshot.warning.unwrap_or_default();
                    s.mirror_calendar_edit();
                    s.reload_calendar();
                }
                Err(err) => {
                    if matches!(err, MailError::CalendarConsent(_)) {
                        s.calendar.reconnect_calendar = Some(account);
                    }
                    s.notice = err.to_string();
                }
            },
        );
    }
}

pub(super) fn reconnect(s: &State, p: Palette, source: Option<Uuid>) -> El {
    let Some(account) = source.filter(|id| s.calendar.reconnect_calendar == Some(*id)) else {
        return el();
    };
    button(p, "calendar-reconnect", L::Reconnect, false, move |s| {
        s.run(
            L::Browser,
            move |e| e.reconnect(account),
            |s, ()| {
                s.calendar.reconnect_calendar = None;
                s.reload_calendar();
            },
        );
    })
}

pub(super) fn destination(s: &State, p: Palette, form: &EventForm) -> El {
    let account_name = s
        .accounts
        .iter()
        .find(|a| Some(a.id) == form.source)
        .map_or(L::LocalCalendar.get(), |a| &a.email);
    let name = s
        .calendar
        .detail
        .as_ref()
        .map_or(account_name, |(source, event)| {
            super::views::calendar_name(s, *source, event)
        });
    let mut selector = col().w_full().gap(4.);
    if s.calendar.detail.is_some() || !s.accounts.iter().any(|a| writable_calendar(&a.provider)) {
        selector = selector.child(label(name, META, p.muted));
    } else {
        let open = s.calendar.choosing_destination.as_deref() == Some(&form.id);
        let id = form.id.clone();
        selector = selector.child(
            press(
                row()
                    .w_full()
                    .h(32.)
                    .center_y()
                    .gap(8.)
                    .px(8.)
                    .radius(6.)
                    .hover(p.hover)
                    .child(icon(&CALENDAR, 15.).color(p.muted))
                    .child(label(name, META, p.ink).grow(1.).min_w(0.).truncate())
                    .child(icon(&DOWN, 12.).color(p.muted)),
                "event-destination",
                L::Calendar.get(),
                move |s| s.calendar.choosing_destination = (!open).then(|| id.clone()),
            )
            .expanded(open)
            .help(L::Calendar.get()),
        );
        if open {
            let options = std::iter::once((None, L::LocalCalendar.get())).chain(
                s.accounts
                    .iter()
                    .filter(|a| writable_calendar(&a.provider))
                    .map(|a| (Some(a.id), a.email.as_str())),
            );
            let mut rows = col()
                .gap(2.)
                .focus_group()
                .role("listbox")
                .label(L::Calendar.get());
            for (source, name) in options {
                let key = source.map_or_else(|| "local".into(), |id| id.to_string());
                let selected = form.source == source;
                rows = rows.child(
                    press(
                        row()
                            .w_full()
                            .h(30.)
                            .center_y()
                            .px(10.)
                            .gap(6.)
                            .radius(4.)
                            .fill(if selected {
                                p.selected
                            } else {
                                rune::Color::TRANSPARENT
                            })
                            .hover(p.hover)
                            .child(dot(source.map(account_tint).unwrap_or(p.accent), 6.))
                            .child(label(name, META, p.ink).grow(1.).min_w(0.).truncate()),
                        format!("calendar-destination-{key}"),
                        name,
                        move |s| {
                            if let Some(form) = &mut s.calendar.editor {
                                form.source = source;
                            }
                            s.calendar.choosing_destination = None;
                            s.notice.clear();
                        },
                    )
                    .role("option")
                    .focus_selected(selected),
                );
            }
            selector = selector.child(scroll(rows).max_h(125.));
        }
    }
    if form.source.is_some() && form.source == s.calendar.reconnect_calendar {
        selector = selector.child(reconnect(s, p, form.source));
    }
    selector
}
