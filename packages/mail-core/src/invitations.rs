//! Calendar scheduling inbox entries belong to the receiving account. Provider identifiers and
//! revisions travel back to the same calendar connection when the user responds.
use crate::{Result, calendar::Appointment};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Invitation {
    pub event: Appointment,
    pub organizer: String,
    pub attendee: String,
    pub revision: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rsvp {
    Accept,
    Tentative,
    Decline,
}

impl Rsvp {
    pub fn partstat(self) -> &'static str {
        match self {
            Self::Accept => "ACCEPTED",
            Self::Tentative => "TENTATIVE",
            Self::Decline => "DECLINED",
        }
    }
}

pub trait InvitationSource {
    fn invitations(&self, account_email: &str) -> Result<Vec<Invitation>>;
    fn respond(&self, invitation: &Invitation, response: Rsvp) -> Result<()>;
}

use crate::{
    MailError,
    calendar::{When, provider_timezone},
    service,
};
use chrono::{DateTime, Local, TimeZone, Utc};
use icalendar::{CalendarDateTime, Component, DatePerhapsTime};
fn duration(e: &icalendar::Event) -> Result<Option<chrono::Duration>> {
    e.property_value("DURATION")
        .map(|v| {
            let span = v
                .parse::<iso8601::Duration>()
                .map_err(service("Appointment duration"))?;
            chrono::Duration::from_std(span.into()).map_err(service("Appointment duration"))
        })
        .transpose()
}
fn utc(value: CalendarDateTime) -> Result<DateTime<Utc>> {
    match value {
        CalendarDateTime::Utc(instant) => Some(instant),
        CalendarDateTime::Floating(time) => Local
            .from_local_datetime(&time)
            .earliest()
            .map(|t| t.to_utc()),
        CalendarDateTime::WithTimezone { date_time, tzid } => provider_timezone(&tzid)
            .and_then(|zone| zone.from_local_datetime(&date_time).earliest())
            .map(|t| t.to_utc()),
    }
    .ok_or_else(|| MailError::Invalid("Could not resolve an appointment’s time zone.".into()))
}

pub fn event_time(e: &icalendar::Event) -> Result<Option<When>> {
    let Some(start) = e.get_start() else {
        return Ok(None);
    };
    let when = match (start, e.get_end()) {
        (DatePerhapsTime::Date(start), end) => When::AllDay {
            start,
            end: match end {
                Some(DatePerhapsTime::Date(v)) => v,
                _ => start
                    .checked_add_signed(duration(e)?.unwrap_or(chrono::Duration::days(1)))
                    .ok_or_else(|| MailError::Invalid("Invalid invitation dates.".into()))?,
            },
        },
        (DatePerhapsTime::DateTime(start), end) => {
            let start = utc(start)?;
            let end = match end {
                Some(DatePerhapsTime::DateTime(v)) => utc(v)?,
                _ => start
                    .checked_add_signed(duration(e)?.unwrap_or(chrono::Duration::seconds(1)))
                    .ok_or_else(|| MailError::Invalid("Invalid invitation dates.".into()))?,
            };
            When::Timed { start, end }
        }
    };

    Ok(Some(when))
}

pub fn mail_address(uri: &str) -> Option<String> {
    let (scheme, address) = uri.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("mailto") {
        return None;
    }
    Some(address.parse::<lettre::Address>().ok()?.to_string())
}

/// A scheduling address may be an opaque calendar principal carrying an EMAIL parameter.
pub fn participant_email(property: &icalendar::Property) -> Option<String> {
    mail_address(property.value()).or_else(|| {
        property
            .params()
            .get("EMAIL")?
            .value()
            .parse::<lettre::Address>()
            .ok()
            .map(|a| a.to_string())
    })
}

pub fn pending_attendee(event: &icalendar::Event, own: &str) -> bool {
    event
        .multi_properties()
        .get("ATTENDEE")
        .into_iter()
        .flatten()
        .any(|p| {
            participant_email(p).is_some_and(|address| address.eq_ignore_ascii_case(own))
                && p.params()
                    .get("PARTSTAT")
                    .is_none_or(|status| status.value().eq_ignore_ascii_case("NEEDS-ACTION"))
        })
}
mod mail;
pub use mail::MeetingRequest;
