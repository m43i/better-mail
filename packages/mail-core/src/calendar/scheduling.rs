//! Guest replies and personal alerts travel with the appointment in saved agendas.
use crate::{
    MailError, Result,
    invitations::{Rsvp, participant_email},
};
use icalendar::Component;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scheduling {
    pub organizer: Option<String>,
    pub guests: Vec<Guest>,
    /// Explicit alert in minutes before the start. None leaves provider defaults alone on create.
    pub alert: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guest {
    pub email: String,
    pub name: String,
    pub reply: Option<Rsvp>,
}

impl Guest {
    pub fn new(email: String, name: String, response: &str) -> Self {
        let reply = match response.to_ascii_lowercase().as_str() {
            "accepted" => Some(Rsvp::Accept),
            "tentative" | "tentativelyaccepted" => Some(Rsvp::Tentative),
            "declined" => Some(Rsvp::Decline),
            _ => None,
        };
        Self { email, name, reply }
    }
}

impl Scheduling {
    pub fn is_empty(&self) -> bool {
        self.organizer.is_none() && self.guests.is_empty() && self.alert.is_none()
    }

    pub fn invite(&mut self, addresses: &str, organizer: &str) -> Result<()> {
        let mut seen = BTreeSet::new();
        let mut guests = Vec::new();
        for address in addresses
            .split([',', ';', '\n'])
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let email = address
                .parse::<lettre::Address>()
                .map_err(crate::service("Guest email"))?
                .to_string();
            if email.eq_ignore_ascii_case(organizer) {
                return Err(MailError::Invalid(
                    "The organizer cannot be a guest.".into(),
                ));
            }
            if seen.insert(email.to_lowercase()) {
                guests.push(Guest::new(email, String::new(), ""));
            }
        }
        if guests.is_empty() {
            return Err(MailError::Invalid(
                "Enter at least one guest address.".into(),
            ));
        }
        self.organizer = Some(organizer.into());
        self.guests = guests;
        Ok(())
    }

    pub fn same_guests(&self, other: &Self) -> bool {
        let addresses = |s: &Self| {
            s.guests
                .iter()
                .map(|g| g.email.to_lowercase())
                .collect::<BTreeSet<_>>()
        };
        addresses(self) == addresses(other)
    }

    pub fn from_ical(event: &icalendar::Event) -> Self {
        let organizer = event
            .properties()
            .get("ORGANIZER")
            .and_then(participant_email);
        let guests = event
            .multi_properties()
            .get("ATTENDEE")
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let email = participant_email(p)?;
                if organizer
                    .as_ref()
                    .is_some_and(|host| host.eq_ignore_ascii_case(&email))
                {
                    return None;
                }
                let param = |name| p.params().get(name).map(|p| p.value()).unwrap_or_default();
                Some(Guest::new(
                    email,
                    param("CN").trim_matches('"').into(),
                    param("PARTSTAT"),
                ))
            })
            .collect();
        let alert = event.components().iter().find_map(|component| {
            if component.component_kind() != "VALARM"
                || component.property_value("ACTION") != Some("DISPLAY")
            {
                return None;
            }
            let trigger = component.properties().get("TRIGGER")?;
            if trigger
                .params()
                .get("RELATED")
                .is_some_and(|p| p.value() != "START")
                || trigger
                    .params()
                    .get("VALUE")
                    .is_some_and(|p| p.value() != "DURATION")
            {
                return None;
            }
            // icalendar parses durations through std::time::Duration, which is unsigned.
            let raw = trigger.value();
            let magnitude =
                icalendar::Property::new("TRIGGER", raw.strip_prefix('-').unwrap_or(raw));
            match icalendar::Trigger::try_from(&magnitude).ok()? {
                icalendar::Trigger::Duration(duration, _)
                    if (raw.starts_with('-') || duration.is_zero())
                        && duration.num_seconds() % 60 == 0 =>
                {
                    u32::try_from(duration.num_minutes()).ok()
                }
                _ => None,
            }
        });
        Self {
            organizer,
            guests,
            alert,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guests_should_be_unique_and_exclude_the_organizer() {
        let mut s = Scheduling::default();
        s.invite(
            "mia@example.org; Mia@example.org, tom@example.org",
            "host@example.org",
        )
        .unwrap();
        assert_eq!(s.guests.len(), 2);
        assert!(s.invite("HOST@example.org", "host@example.org").is_err());
        assert!(s.invite("bad", "host@example.org").is_err());
    }
}
