use super::*;
use icalendar::{Calendar, CalendarComponent, Event, EventLike, Property};
use lettre::{
    Message,
    message::{MultiPart, SinglePart, header::ContentType},
};

/// An iMIP invitation, including the identity of a particular instance of a repeating meeting.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MeetingRequest {
    pub uid: String,
    pub occurrence: Option<String>,
    recurrence_tz: Option<String>,
    recurrence_type: Option<String>,
    pub organizer: String,
    pub attendee: String,
    pub sequence: u32,
    pub stamp: String,
    pub cancelled: bool,
    pub appointment: Option<Appointment>,
}
impl MeetingRequest {
    pub fn parse(source: &str, account: &str) -> Vec<Self> {
        if source.len() > 2 * 1024 * 1024 {
            return vec![];
        }
        let Ok(cal) = source.parse::<Calendar>() else {
            return vec![];
        };
        let cancel = match cal
            .property_value("METHOD")
            .map(str::to_ascii_uppercase)
            .as_deref()
        {
            Some("CANCEL") => true,
            Some("REQUEST") => false,
            _ => return vec![],
        };
        cal.components
            .into_iter()
            .filter_map(|component| {
                let CalendarComponent::Event(e) = component else {
                    return None;
                };
                let uid = e.get_uid()?.to_string();
                let organizer = participant_email(e.properties().get("ORGANIZER")?)?;
                let cancelled = cancel || e.property_value("STATUS") == Some("CANCELLED");
                if organizer.eq_ignore_ascii_case(account)
                    || uid.is_empty()
                    || uid.chars().any(char::is_control)
                {
                    return None;
                }
                // Cancellations may omit attendees. They only affect matching meeting identities.
                let applies = if cancelled {
                    e.multi_properties().get("ATTENDEE").is_none_or(|guests| {
                        guests.iter().any(|p| {
                            participant_email(p)
                                .is_some_and(|email| email.eq_ignore_ascii_case(account))
                        })
                    })
                } else {
                    pending_attendee(&e, account)
                };
                if !applies {
                    return None;
                }
                let rid = e.properties().get("RECURRENCE-ID");
                let occurrence = rid.map(|p| p.value().to_owned());
                let appointment = if cancelled {
                    None
                } else {
                    Some(Appointment {
                        calendar_id: None,
                        id: uid.clone(),
                        title: e.get_summary().unwrap_or_default().into(),
                        location: e.get_location().unwrap_or_default().into(),
                        scheduling: crate::calendar::Scheduling::from_ical(&e),
                        meeting: crate::calendar::ical_meeting_link(&e),
                        when: event_time(&e).ok()??,
                    })
                };
                Some(Self {
                    uid,
                    occurrence,
                    recurrence_tz: rid
                        .and_then(|p| p.params().get("TZID"))
                        .map(|p| p.value().into()),
                    recurrence_type: rid
                        .and_then(|p| p.params().get("VALUE"))
                        .map(|p| p.value().into()),
                    organizer: organizer.to_ascii_lowercase(),
                    attendee: account.to_owned(),
                    sequence: e.property_value("SEQUENCE").unwrap_or("0").parse().ok()?,
                    stamp: e.property_value("DTSTAMP").unwrap_or("").into(),
                    cancelled,
                    appointment,
                })
            })
            .collect()
    }
    pub fn reply(&self, response: Rsvp) -> Result<Message> {
        let mut event = Event::new();
        event
            .uid(&self.uid)
            .timestamp(Utc::now())
            .sequence(self.sequence)
            .add_property("ORGANIZER", format!("mailto:{}", self.organizer));
        let mut attendee = Property::new("ATTENDEE", format!("mailto:{}", self.attendee));
        attendee.add_parameter("PARTSTAT", response.partstat());
        event.append_multi_property(attendee);
        if let Some(value) = &self.occurrence {
            let mut rid = Property::new("RECURRENCE-ID", value);
            if let Some(tz) = &self.recurrence_tz {
                rid.add_parameter("TZID", tz);
            }
            if let Some(ty) = &self.recurrence_type {
                rid.add_parameter("VALUE", ty);
            }
            event.append_property(rid);
        }
        let mut cal = Calendar::new();
        cal.append_property(Property::new("METHOD", "REPLY"))
            .push(event);
        let title = self.appointment.as_ref().map_or("", |a| &a.title);
        Message::builder()
            .from(self.attendee.parse().map_err(service("Meeting attendee"))?)
            .to(self
                .organizer
                .parse()
                .map_err(service("Meeting organizer"))?)
            .subject(format!("{}: {title}", response.partstat()))
            .multipart(
                MultiPart::alternative()
                    .singlepart(SinglePart::plain(format!(
                        "{}: {title}",
                        response.partstat()
                    )))
                    .singlepart(
                        SinglePart::builder()
                            .header(
                                ContentType::parse("text/calendar; charset=utf-8; method=REPLY")
                                    .map_err(service("Calendar reply"))?,
                            )
                            .body(cal.to_string()),
                    ),
            )
            .map_err(service("Calendar reply"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_standalone_calendar_mime_part_is_indexable_without_a_filename() {
        let raw=b"From: a@example.org\r\nTo: me@example.org\r\nContent-Type: text/calendar; method=REQUEST\r\n\r\nBEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:demo\r\nDTSTART:20261211T090000Z\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.org\r\nORGANIZER:mailto:a@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let letter = crate::Letter::parse(raw).unwrap();
        assert_eq!(letter.attachments.len(), 1);
        let content = std::str::from_utf8(&letter.attachments[0].bytes).unwrap();
        assert_eq!(MeetingRequest::parse(content, "me@example.org").len(), 1);
        assert!(MeetingRequest::parse(content, "other@example.org").is_empty());
        let cancel = content
            .replace("METHOD:REQUEST", "METHOD:CANCEL")
            .replace("NEEDS-ACTION", "ACCEPTED");
        assert!(MeetingRequest::parse(&cancel, "me@example.org")[0].cancelled);
    }
}
