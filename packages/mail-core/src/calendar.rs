//! An appointment interval has an exclusive end. All-day dates stay independent of the desktop timezone.
use crate::{MailError, Result};
use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};

/// Calendar invitations may use either IANA identifiers or Windows time-zone names.
pub fn provider_timezone(id: &str) -> Option<chrono_tz::Tz> {
    id.parse().ok().or_else(|| {
        id.parse::<windows_timezones::WindowsTimezone>()
            .ok()?
            .tzdb_id()
            .parse()
            .ok()
    })
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum When {
    Timed {
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    },
    AllDay {
        start: NaiveDate,
        end: NaiveDate,
    },
}
impl When {
    pub fn days(&self) -> (NaiveDate, NaiveDate) {
        match self {
            Self::AllDay { start, end } => (*start, *end),
            Self::Timed { start, end } => {
                let first = start.with_timezone(&Local).date_naive();
                let last = (*end - chrono::Duration::nanoseconds(1))
                    .with_timezone(&Local)
                    .date_naive()
                    .max(first);
                (first, last.succ_opt().unwrap_or(last))
            }
        }
    }
    pub fn valid(&self) -> bool {
        match self {
            Self::Timed { start, end } => end > start,
            Self::AllDay { start, end } => end > start,
        }
    }
    pub fn from_provider(start: &str, end: &str, all_day: bool) -> Result<Self> {
        let error = || MailError::Invalid("Invalid calendar event time.".into());
        let span = if all_day {
            let date = |s: &str| s.get(..10).and_then(|v| v.parse().ok()).ok_or_else(error);
            Self::AllDay {
                start: date(start)?,
                end: date(end)?,
            }
        } else {
            let time = |s: &str| {
                DateTime::parse_from_rfc3339(s)
                    .map(|d| d.with_timezone(&Utc))
                    .or_else(|_| {
                        chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
                            .map(|d| d.and_utc())
                    })
                    .map_err(|_| error())
            };
            Self::Timed {
                start: time(start)?,
                end: time(end)?,
            }
        };
        if span.valid() { Ok(span) } else { Err(error()) }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Appointment {
    /// The provider's calendar collection ID, scoped to the account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calendar_id: Option<String>,
    pub id: String,
    pub title: String,
    pub location: String,
    /// The provider's conference link, when it keeps one apart from the location.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<String>,
    #[serde(default, skip_serializing_if = "Scheduling::is_empty")]
    pub scheduling: Scheduling,
    pub when: When,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DateRange {
    pub start: NaiveDate,
    pub end: NaiveDate,
}
impl DateRange {
    pub fn contains(&self, event: &Appointment) -> bool {
        let (start, end) = event.when.days();
        start < self.end && end > self.start
    }
    pub fn bounds(self) -> Result<(String, String)> {
        Ok((
            local_day_start(self.start)?.to_rfc3339(),
            local_day_start(self.end)?.to_rfc3339(),
        ))
    }
}

/// First representable hour of a civil day in the system timezone, also used by received-date filters.
pub fn local_day_start(day: NaiveDate) -> Result<DateTime<Utc>> {
    (0..24)
        .find_map(|h| {
            Local
                .from_local_datetime(&day.and_hms_opt(h, 0, 0)?)
                .earliest()
        })
        .map(|t| t.to_utc())
        .ok_or_else(|| MailError::Invalid("Unsupported calendar date.".into()))
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalendarCollection {
    pub id: String,
    pub name: String,
    /// Provider-supplied RGB or RGBA hex color.
    pub color: Option<String>,
    #[serde(default)]
    pub writable: bool,
    /// Whether new appointments can be added, which providers grant apart from editing
    /// (CalDAV's `bind`, an own Outlook calendar). `None` when the provider's answer or the saved
    /// collection doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creatable: Option<bool>,
}
impl CalendarCollection {
    pub fn accepts_new(&self) -> bool {
        self.creatable == Some(true)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredAgenda")]
pub struct CalendarAgenda {
    pub events: Vec<Appointment>,
    pub collections: Vec<CalendarCollection>,
    /// Failed collection reads belong to this request and are never cached.
    #[serde(skip)]
    pub unavailable: Vec<(String, String)>,
}

impl CalendarAgenda {
    pub fn add_collection(
        &mut self,
        collection: CalendarCollection,
        events: Result<Vec<Appointment>>,
    ) {
        match events {
            Ok(events) => self.events.extend(events.into_iter().map(|mut event| {
                event.calendar_id = Some(collection.id.clone());
                event
            })),
            Err(error) => self
                .unavailable
                .push((collection.id.clone(), error.to_string())),
        }
        self.collections.push(collection);
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredAgenda {
    Current {
        events: Vec<Appointment>,
        collections: Vec<CalendarCollection>,
    },
    Legacy(Vec<Appointment>),
}
impl From<StoredAgenda> for CalendarAgenda {
    fn from(value: StoredAgenda) -> Self {
        match value {
            StoredAgenda::Current {
                events,
                collections,
            } => Self {
                events,
                collections,
                unavailable: vec![],
            },
            StoredAgenda::Legacy(events) => Self {
                events,
                ..Default::default()
            },
        }
    }
}

pub trait CalendarSource {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>>;

    fn agenda(&self, range: DateRange) -> Result<CalendarAgenda> {
        Ok(CalendarAgenda {
            events: self.appointments(range)?,
            ..Default::default()
        })
    }
}

/// Reuse the create request ID on a retry.
pub trait CalendarWriter {
    /// Creates the appointment in the collection its `calendar_id` names, one of the
    /// account's agenda collections, or in the default calendar when it names none.
    fn create(&self, request: crate::Uuid, event: &Appointment) -> Result<String>;
    /// The collection when the server includes it in a newly created appointment's identity.
    fn created_collection(&self, _id: &str) -> Option<String> {
        None
    }
    fn update(&self, original: &Appointment, edited: &Appointment) -> Result<()>;
    fn delete(&self, id: &str) -> Result<()>;
}

mod scheduling;
pub use scheduling::{Guest, Scheduling};
mod meeting;
mod subscription;
pub use meeting::{MeetingLink, MeetingService, find_meeting_link, ical_meeting_link, web_links};
pub use subscription::{CalendarEventsBySource, subscription_calendar};
