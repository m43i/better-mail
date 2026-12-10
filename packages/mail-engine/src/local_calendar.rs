//! Local series have a single editable master. Visible instances have distinct identifiers.
use crate::Engine;
use chrono::{Datelike, Days, Duration, NaiveDate, TimeZone};
pub use chrono_tz::Tz as CalendarZone;
use mail_core::{
    MailError, Result, Uuid,
    calendar::{Appointment, DateRange, When},
    service,
};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Frequency {
    Daily,
    Weekly,
    Monthly,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Recurrence {
    pub frequency: Frequency,
    /// Last possible occurrence start, inclusive in the series' time zone.
    pub until: Option<NaiveDate>,
    pub timezone: CalendarZone,
}

pub fn system_calendar_zone() -> Option<CalendarZone> {
    std::env::var("TZ")
        .ok()
        .and_then(|v| v.trim_start_matches(':').parse().ok())
        .or_else(|| iana_time_zone::get_timezone().ok()?.parse().ok())
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LocalAppointment {
    // Older versions stored the Appointment alone.
    #[serde(flatten)]
    pub event: Appointment,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recurrence: Option<Recurrence>,
}

impl From<Appointment> for LocalAppointment {
    fn from(event: Appointment) -> Self {
        Self {
            event,
            notes: String::new(),
            recurrence: None,
        }
    }
}

#[derive(Default)]
pub struct LocalAgenda {
    pub events: Vec<Appointment>,
    pub records: HashMap<String, LocalAppointment>,
}

impl LocalAppointment {
    /// Converts the ID of either a local master or a projected instance to its master ID.
    pub fn master_id(id: &str) -> &str {
        id.split_once('/').map_or(id, |(series, _)| series)
    }

    fn first_day(&self, rule: &Recurrence) -> NaiveDate {
        match self.event.when {
            When::AllDay { start, .. } => start,
            When::Timed { start, .. } => start.with_timezone(&rule.timezone).date_naive(),
        }
    }

    fn occurrences(&self, range: DateRange, out: &mut Vec<Appointment>) {
        if range.start >= range.end {
            return;
        }
        let Some(rule) = &self.recurrence else {
            if range.contains(&self.event) {
                out.push(self.event.clone());
            }
            return;
        };
        let first = self.first_day(rule);
        let duration = match self.event.when {
            When::AllDay { start, end } => end - start,
            When::Timed { start, end } => end - start,
        };
        // Include starts preceding the visible range that overlap it. Two extra dates
        // cover the difference between the series and display time zones.
        let overlap = Days::new(duration.num_days().max(0) as u64 + 2);
        let mut day = range
            .start
            .checked_sub_days(overlap)
            .unwrap_or(NaiveDate::MIN)
            .max(first);
        let end = range
            .end
            .checked_add_days(Days::new(2))
            .unwrap_or(NaiveDate::MAX);
        while day < end && rule.until.is_none_or(|last| day <= last) {
            let occurs = match rule.frequency {
                Frequency::Daily => true,
                Frequency::Weekly => day.weekday() == first.weekday(),
                // A series on the 31st skips months without that day.
                Frequency::Monthly => day.day() == first.day(),
            };
            if occurs && let Some(when) = self.when_on(rule, day, first, duration) {
                let mut occurrence = self.event.clone();
                occurrence.id = format!("{}/{}", self.event.id, day);
                occurrence.when = when;
                if range.contains(&occurrence) {
                    out.push(occurrence);
                }
            }
            let Some(next) = day.succ_opt() else { break };
            day = next;
        }
    }

    fn when_on(
        &self,
        rule: &Recurrence,
        day: NaiveDate,
        first: NaiveDate,
        duration: Duration,
    ) -> Option<When> {
        if day == first {
            return Some(self.event.when.clone());
        }
        match self.event.when {
            When::AllDay { .. } => Some(When::AllDay {
                start: day,
                end: day.checked_add_signed(duration)?,
            }),
            When::Timed { start, .. } => {
                let wall_time = start.with_timezone(&rule.timezone).time();
                // A missing spring-forward start is skipped; a repeated fall-back start
                // uses its first instant. Every occurrence keeps the master's elapsed length.
                let start = rule
                    .timezone
                    .from_local_datetime(&day.and_time(wall_time))
                    .earliest()?
                    .to_utc();
                Some(When::Timed {
                    start,
                    end: start.checked_add_signed(duration)?,
                })
            }
        }
    }
}

impl Engine {
    pub fn local_agenda(&self, range: DateRange) -> Result<LocalAgenda> {
        let mut stmt = self
            .db
            .prepare("SELECT data FROM appointments ORDER BY id")
            .map_err(service("Calendar"))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, Vec<u8>>(0))
            .map_err(service("Calendar"))?;
        let mut result = LocalAgenda::default();
        for row in rows {
            let record: LocalAppointment =
                serde_json::from_slice(&row.map_err(service("Calendar"))?)
                    .map_err(service("Calendar event"))?;
            let before = result.events.len();
            record.occurrences(range, &mut result.events);
            if result.events.len() != before {
                result.records.insert(record.event.id.clone(), record);
            }
        }
        Ok(result)
    }

    pub fn local_appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
        Ok(self.local_agenda(range)?.events)
    }

    pub fn save_local_appointment(&self, record: &LocalAppointment) -> Result<()> {
        store(&self.db, record)
    }
    pub fn save_appointment(&self, event: &Appointment) -> Result<()> {
        // Preserve notes and recurrence for clients that only edit the base fields.
        let tx = rusqlite::Transaction::new_unchecked(
            &self.db,
            rusqlite::TransactionBehavior::Immediate,
        )
        .map_err(service("Save appointment"))?;
        let previous = tx
            .query_row(
                "SELECT data FROM appointments WHERE id=?",
                [&event.id],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()
            .map_err(service("Calendar"))?;
        let mut record = match previous {
            Some(data) => serde_json::from_slice(&data).map_err(service("Calendar event"))?,
            None => LocalAppointment::from(event.clone()),
        };
        record.event = event.clone();
        store(&tx, &record)?;
        tx.commit().map_err(service("Save appointment"))
    }

    /// Delete one editable master, including all of its projected occurrences.
    pub fn remove_appointment(&self, id: &str) -> Result<()> {
        if Uuid::parse_str(id).is_err() {
            return Err(MailError::Invalid(
                "Select the original appointment to delete its series.".into(),
            ));
        }
        self.db
            .execute("DELETE FROM appointments WHERE id=?", [id])
            .map_err(service("Remove appointment"))?;
        crate::tags::forget_appointment(&self.db, None, id)
    }
}

fn store(db: &rusqlite::Connection, record: &LocalAppointment) -> Result<()> {
    let event = &record.event;
    if event.title.trim().is_empty() || !event.when.valid() || Uuid::parse_str(&event.id).is_err() {
        return Err(MailError::Invalid(
            "Enter a title and a valid time range for the original appointment.".into(),
        ));
    }
    if let Some(rule) = &record.recurrence
        && rule.until.is_some_and(|last| last < record.first_day(rule))
    {
        return Err(MailError::Invalid(
            "The repeat end date must be on or after the first appointment.".into(),
        ));
    }
    db.execute("INSERT INTO appointments(id,data) VALUES(?,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data",
            params![event.id, serde_json::to_vec(record).map_err(service("Calendar event"))?]).map_err(service("Save appointment"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
