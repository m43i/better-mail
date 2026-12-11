use super::{
    EventForm,
    views::{collection_color, collection_name},
};
use crate::{
    i18n::Label as L,
    state::State,
    ui::{
        components::*,
        select::{Choice, Select},
    },
};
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
        let swatch = match chosen {
            Some((account, calendar)) => dot(collection_color(account, calendar), 8.),
            None => icon(&CALENDAR, 15.).color(p.muted),
        };
        let trigger = row()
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
            .child(icon(&DOWN, 12.).color(p.muted));
        let mut choices = vec![];
        for (account, options) in destinations(s, p) {
            for Destination {
                source,
                calendar,
                name,
                color,
                key,
            } in options
            {
                let selected = form.source == source && form.calendar == calendar;
                let choice = Choice::new(
                    format!("calendar-destination-{key}"),
                    name,
                    selected,
                    move |s| {
                        if let Some(form) = &mut s.calendar.editor {
                            form.source = source;
                            form.calendar = calendar.clone();
                        }
                        s.notice.clear();
                    },
                )
                .swatch(color);
                choices.push(match account {
                    Some(account) => choice.under(&account.email),
                    None => choice,
                });
            }
        }
        selector = selector.child(
            Select::new("event-destination", L::Calendar.get())
                .trigger(trigger)
                .choices(choices)
                .view(s, p),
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
