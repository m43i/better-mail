use crate::i18n::Label as L;
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use mail_core::{
    Uuid,
    calendar::{Appointment, When},
};
use mail_engine::{CalendarZone, Frequency, LocalAppointment, Recurrence, system_calendar_zone};
use rune::TextEdit;

#[derive(Clone, Copy)]
pub(super) enum DateField {
    Start,
    End,
    Until,
}

impl DateField {
    pub(super) fn label(self) -> L {
        match self {
            Self::Start => L::StartDate,
            Self::End => L::EndDate,
            Self::Until => L::RepeatUntil,
        }
    }
    pub(super) fn trigger(self) -> &'static str {
        match self {
            Self::Start => "choose-start-date",
            Self::End => "choose-end-date",
            Self::Until => "choose-repeat-until",
        }
    }
}
pub struct EventForm {
    pub(super) date_picker: Option<(DateField, super::picker::DatePicker)>,
    pub id: String,
    pub source: Option<Uuid>,
    /// The calendar collection of `source` the appointment is saved in; none means the
    /// account's default calendar, or this device when `source` is none.
    pub calendar: Option<String>,
    pub title: TextEdit,
    pub location: TextEdit,
    pub notes: TextEdit,
    pub guests: TextEdit,
    scheduling: mail_core::calendar::Scheduling,
    pub start_date: TextEdit,
    pub end_date: TextEdit,
    pub start_time: TextEdit,
    pub end_time: TextEdit,
    pub all_day: bool,
    frequency: Option<Frequency>,
    until: TextEdit,
    timezone: Option<CalendarZone>,
    original: Option<When>,
    /// The provider's conference link, kept through an edit the form doesn't show it in.
    meeting: Option<String>,
}
impl EventForm {
    pub fn new(day: NaiveDate) -> Self {
        Self {
            date_picker: None,
            id: Uuid::new_v4().to_string(),
            source: None,
            calendar: None,
            title: TextEdit::default(),
            location: TextEdit::default(),
            notes: TextEdit::default(),
            guests: Default::default(),
            scheduling: Default::default(),
            start_date: TextEdit::new(day.to_string()),
            end_date: TextEdit::new(day.to_string()),
            start_time: TextEdit::new("09:00"),
            end_time: TextEdit::new("10:00"),
            all_day: false,
            frequency: None,
            until: Default::default(),
            timezone: system_calendar_zone(),
            original: None,
            meeting: None,
        }
    }

    pub(super) fn open_date_picker(&mut self, field: DateField, fallback: NaiveDate) {
        let start = self.start_date.text.trim().parse::<NaiveDate>().ok();
        let (typed, min) = match field {
            DateField::Start => (&self.start_date, None),
            DateField::End => (&self.end_date, start),
            DateField::Until => (&self.until, start),
        };
        let picker = super::picker::DatePicker::new(
            typed.text.trim().parse().ok(),
            min.unwrap_or(fallback),
            min,
            None,
        );
        self.date_picker = Some((field, picker));
    }

    pub(super) fn pick_date(&mut self, field: DateField, date: NaiveDate) {
        match field {
            DateField::Start => {
                let start = self.start_date.text.trim().parse::<NaiveDate>().ok();
                let end = self.end_date.text.trim().parse::<NaiveDate>().ok();
                if let Some(end) = end
                    && end < date
                {
                    let span = start.map_or(0, |s| (end - s).num_days().max(0)) as u64;
                    self.end_date = TextEdit::new(
                        date.checked_add_days(chrono::Days::new(span))
                            .unwrap_or(date)
                            .to_string(),
                    );
                }
                self.start_date = TextEdit::new(date.to_string());
            }
            DateField::End => self.end_date = TextEdit::new(date.to_string()),
            DateField::Until => self.until = TextEdit::new(date.to_string()),
        }
        self.date_picker = None;
    }

    pub fn edit(e: &Appointment) -> Self {
        Self::from_event(e, None)
    }
    pub fn edit_local(record: &LocalAppointment) -> Self {
        let mut f = Self::from_event(&record.event, record.recurrence.as_ref());
        f.notes = TextEdit::new(&record.notes);
        f
    }
    fn from_event(e: &Appointment, recurrence: Option<&Recurrence>) -> Self {
        let (first, end) = e.when.days();
        let mut f = Self::new(first);
        f.id = e.id.clone();
        f.calendar = e.calendar_id.clone();
        f.title = TextEdit::new(&e.title);
        f.location = TextEdit::new(&e.location);
        f.original = Some(e.when.clone());
        f.meeting = e.meeting.clone();
        f.scheduling = e.scheduling.clone();
        if let Some(rule) = recurrence {
            f.timezone = Some(rule.timezone);
            f.frequency = Some(rule.frequency);
            f.until = TextEdit::new(rule.until.map(|d| d.to_string()).unwrap_or_default());
        }
        match e.when {
            When::AllDay { .. } => {
                f.all_day = true;
                f.end_date = TextEdit::new(end.pred_opt().unwrap_or(first).to_string());
            }
            When::Timed { start, end } => {
                let wall = |t: DateTime<Utc>| {
                    f.timezone.map_or_else(
                        || t.with_timezone(&Local).naive_local(),
                        |z| t.with_timezone(&z).naive_local(),
                    )
                };
                for (utc, date, time) in [
                    (start, &mut f.start_date, &mut f.start_time),
                    (end, &mut f.end_date, &mut f.end_time),
                ] {
                    let dt = wall(utc);
                    *date = TextEdit::new(dt.date().to_string());
                    *time = TextEdit::new(dt.format("%H:%M").to_string());
                }
            }
        }
        f
    }

    fn instant(
        &self,
        date: NaiveDate,
        text: &str,
        previous: Option<DateTime<Utc>>,
    ) -> Option<DateTime<Utc>> {
        let dt: NaiveDateTime =
            date.and_time(NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()?);
        if let Some(old) = previous {
            let wall = self.timezone.map_or_else(
                || old.with_timezone(&Local).naive_local(),
                |zone| old.with_timezone(&zone).naive_local(),
            );
            // Editing a title keeps precision and the original offset of a repeated local time.
            if wall.date() == date && wall.format("%H:%M").to_string() == text.trim() {
                return Some(old);
            }
        }
        if let Some(zone) = self.timezone {
            zone.from_local_datetime(&dt).earliest().map(|t| t.to_utc())
        } else {
            Local
                .from_local_datetime(&dt)
                .earliest()
                .map(|t| t.to_utc())
        }
    }
    /// Whether the form writes a new appointment rather than editing one.
    pub fn is_new(&self) -> bool {
        self.original.is_none()
    }
    /// The time the form describes, before a title is required.
    pub(super) fn preview(&self) -> Option<When> {
        let a: NaiveDate = self.start_date.text.trim().parse().ok()?;
        let b: NaiveDate = self.end_date.text.trim().parse().ok()?;
        let when = if self.all_day {
            When::AllDay {
                start: a,
                end: b.succ_opt()?,
            }
        } else {
            let (start, end) = match self.original {
                Some(When::Timed { start, end }) => (Some(start), Some(end)),
                _ => (None, None),
            };
            When::Timed {
                start: self.instant(a, &self.start_time.text, start)?,
                end: self.instant(b, &self.end_time.text, end)?,
            }
        };
        when.valid().then_some(when)
    }
    fn appointment(&self) -> Option<Appointment> {
        let when = self.preview()?;
        (!self.title.text.trim().is_empty()).then(|| Appointment {
            calendar_id: self.calendar.clone(),
            id: self.id.clone(),
            title: self.title.text.trim().into(),
            location: self.location.text.trim().into(),
            meeting: self.meeting.clone(),
            scheduling: self.scheduling.clone(),
            when,
        })
    }
    fn local_record(&self, event: Appointment) -> Result<LocalAppointment, L> {
        let recurrence = if let Some(frequency) = self.frequency {
            let until = match self.until.text.trim() {
                "" => None,
                value => Some(
                    value
                        .parse::<NaiveDate>()
                        .map_err(|_| L::InvalidRepeatEnd)?,
                ),
            };
            let first = self
                .start_date
                .text
                .trim()
                .parse::<NaiveDate>()
                .map_err(|_| L::BadEvent)?;
            if until.is_some_and(|last| last < first) {
                return Err(L::InvalidRepeatEnd);
            }
            Some(Recurrence {
                frequency,
                until,
                timezone: if self.all_day {
                    self.timezone.unwrap_or(CalendarZone::UTC)
                } else {
                    self.timezone.ok_or(L::MissingSeriesZone)?
                },
            })
        } else {
            None
        };
        Ok(LocalAppointment {
            event,
            notes: self.notes.text.clone(),
            recurrence,
        })
    }
}

/// The date and time fields for a wall-clock moment.
pub(super) fn wall_text(wall: NaiveDateTime) -> (TextEdit, TextEdit) {
    (
        TextEdit::new(wall.date().to_string()),
        TextEdit::new(wall.format("%H:%M").to_string()),
    )
}

pub(crate) fn frequency_label(frequency: Option<Frequency>) -> L {
    match frequency {
        None => L::Once,
        Some(Frequency::Daily) => L::Daily,
        Some(Frequency::Weekly) => L::Weekly,
        Some(Frequency::Monthly) => L::Monthly,
    }
}

mod controls;
pub(super) use controls::view;
#[cfg(test)]
mod tests;

pub(super) fn alert_label(minutes: u32) -> String {
    if minutes == 0 {
        L::AtStart.get().into()
    } else {
        L::AlertBefore
            .get()
            .replace("{time}", &super::agenda::duration(minutes))
    }
}

impl EventForm {
    fn conflict<'a>(&self, s: &'a crate::state::State) -> Option<&'a Appointment> {
        let When::Timed { start, end } = self.preview()? else {
            return None;
        };
        // Today's appointments count too while they load apart from the period in view.
        let mut shown = s.calendar.events.iter().chain(&s.calendar.today);
        shown.find_map(|(source, e)| {
            let When::Timed { start: a, end: b } = e.when else {
                return None;
            };
            let own = *source == self.source
                && (self.id == e.id
                    || source.is_none() && LocalAppointment::master_id(&e.id) == self.id);
            (!own
                && a < end
                && b > start
                && super::visible_in(&s.calendar.preferences, &s.tags.book, *source, e))
            .then_some(e)
        })
    }
}
