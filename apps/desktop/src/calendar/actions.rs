use super::{
    EventForm,
    views::{collection_color, collection_name},
};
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

/// A place a new appointment can be saved: this device, or a calendar of a writable account.
/// Accounts read their calendars from the agenda; one whose list or creation rights aren't
/// known yet, such as a Google account without calendar-list access, offers its default
/// calendar.
struct Destination<'a> {
    source: Option<Uuid>,
    calendar: Option<String>,
    name: &'a str,
    color: rune::Color,
    key: String,
}

fn destinations(s: &State, p: Palette) -> Vec<(Option<&mail_core::Account>, Vec<Destination<'_>>)> {
    let device = Destination {
        source: None,
        calendar: None,
        name: L::LocalCalendar.get(),
        color: p.accent,
        key: "local".into(),
    };
    let mut groups = vec![(None, vec![device])];
    for account in s.accounts.iter().filter(|a| writable_calendar(&a.provider)) {
        let id = account.id;
        // Calendars saved before providers reported creation rights count as unknown.
        let options = match s.calendar.collections.get(&id) {
            Some(calendars) if calendars.iter().any(|c| c.creatable.is_some()) => calendars
                .iter()
                .filter(|c| c.accepts_new())
                .map(|c| Destination {
                    source: Some(id),
                    calendar: Some(c.id.clone()),
                    name: collection_name(c),
                    color: collection_color(id, c),
                    key: format!("{id}-{}", c.id),
                })
                .collect(),
            _ => vec![Destination {
                source: Some(id),
                calendar: None,
                name: L::DefaultCalendar.get(),
                color: account_tint(id),
                key: id.to_string(),
            }],
        };
        if !options.is_empty() {
            groups.push((Some(account), options));
        }
    }
    groups
}

/// The appointment's calendar: a select for a new appointment, its name for an edit.
pub(super) fn destination(s: &State, p: Palette, form: &EventForm) -> El {
    let chosen = chosen_calendar(s, form);
    let account_name = s
        .accounts
        .iter()
        .find(|a| Some(a.id) == form.source)
        .map_or(L::LocalCalendar.get(), |a| &a.email);
    let name = match (&s.calendar.detail, chosen) {
        (Some((source, event)), _) => super::views::calendar_name(s, *source, event),
        (None, Some((_, calendar))) => collection_name(calendar),
        (None, None) => account_name,
    };
    let mut selector = col().w_full().gap(4.);
    if s.calendar.detail.is_some() || !s.accounts.iter().any(|a| writable_calendar(&a.provider)) {
        selector = selector.child(label(name, META, p.muted));
    } else {
        let open = s.calendar.choosing_destination.as_deref() == Some(&form.id);
        let id = form.id.clone();
        let swatch = match chosen {
            Some((account, calendar)) => dot(collection_color(account, calendar), 8.),
            None => icon(&CALENDAR, 15.).color(p.muted),
        };
        selector = selector.child(
            press(
                row()
                    .w_full()
                    .h(32.)
                    .center_y()
                    .gap(8.)
                    .px(8.)
                    .radius(6.)
                    .border(1., p.line)
                    .hover(p.hover)
                    .child(swatch)
                    .child(label(name, META, p.ink).grow(1.).min_w(0.).truncate())
                    .child(icon(&DOWN, 12.).color(p.muted)),
                "event-destination",
                &format!("{}: {name}", L::Calendar.get()),
                move |s| s.calendar.choosing_destination = (!open).then(|| id.clone()),
            )
            .role("combobox")
            // A select opens on Return and the arrows rather than saving the form.
            .press_on_return()
            .on_key(
                move |s: &mut State, event: &rune::KeyEvent, _: &mut rune::Tx| {
                    let arrow = matches!(event.key, rune::Key::Down | rune::Key::Up);
                    if arrow && let Some(form) = &s.calendar.editor {
                        s.calendar.choosing_destination = Some(form.id.clone());
                    }
                    arrow
                },
            )
            .expanded(open)
            .help(L::Calendar.get()),
        );
    }
    if form.source.is_some() && form.source == s.calendar.reconnect_calendar {
        selector = selector.child(reconnect(s, p, form.source));
    }
    selector
}

fn chosen_calendar<'a>(
    s: &'a State,
    form: &EventForm,
) -> Option<(Uuid, &'a mail_core::calendar::CalendarCollection)> {
    let account = form.source?;
    let id = form.calendar.as_deref()?;
    s.calendar
        .collections
        .get(&account)?
        .iter()
        .find(|c| c.id == id)
        .map(|c| (account, c))
}

/// The open calendar select's options, anchored below it over the form so nothing moves.
pub(crate) fn destination_overlay(s: &State, p: Palette, root: El) -> El {
    let Some(form) = s
        .calendar
        .editor
        .as_ref()
        .filter(|f| s.calendar.choosing_destination.as_deref() == Some(&f.id))
    else {
        return root;
    };
    let mut rows = col().w_full().gap(2.);
    for (account, options) in destinations(s, p) {
        if let Some(account) = account {
            rows = rows.child(
                label(&account.email, CAPTION, p.faint)
                    .truncate()
                    .px(10.)
                    .pt(8.)
                    .pb(2.),
            );
        }
        for Destination {
            source,
            calendar,
            name,
            color,
            key,
        } in options
        {
            let selected = form.source == source && form.calendar == calendar;
            rows = rows.child(
                press(
                    row()
                        .w_full()
                        .h(30.)
                        .center_y()
                        .px(10.)
                        .gap(8.)
                        .radius(5.)
                        .fill(if selected {
                            p.selected
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .focus_highlight(p.hover)
                        .hover(p.hover)
                        .child(dot(color, 7.))
                        .child(label(name, META, p.ink).grow(1.).min_w(0.).truncate()),
                    format!("calendar-destination-{key}"),
                    name,
                    move |s| {
                        if let Some(form) = &mut s.calendar.editor {
                            form.source = source;
                            form.calendar = calendar.clone();
                        }
                        s.calendar.choosing_destination = None;
                        s.notice.clear();
                    },
                )
                .role("option")
                .focus_selected(selected),
            );
        }
    }
    root.child(
        col()
            .key("calendar-destination-list")
            .role("listbox")
            .label(L::Calendar.get())
            .focus_group()
            .items_stretch()
            .w(300.)
            .min_h(0.)
            .radius(8.)
            .border(1., p.line)
            .fill(p.card)
            .shadow(4., 15., rune::Color::BLACK.alpha(0.25))
            .padding(4.)
            .hit()
            .child(scroll(rows).max_h(320.).shrink().min_h(0.))
            .modal(true, |s: &mut State| s.calendar.choosing_destination = None)
            .focus_return("event-destination")
            .anchored_fit(
                "event-destination",
                rune::Side::Bottom,
                rune::Align::Start,
                4.,
            ),
    )
}
