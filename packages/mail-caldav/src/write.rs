//! Conditional edits of individual calendar objects. Keep all properties outside the changed
//! fields intact, including timezone definitions, alarms, attendees and provider extensions.
use super::resource::Resource;
use super::*;
use icalendar::Event;
use mail_core::{Uuid, invitations::participant_email};
use reqwest::StatusCode;

pub(super) const INITIAL_START: &str = "X-BETTER-MAIL-INITIAL-START";

impl CalDav {
    fn default_calendar(&self) -> Result<Url> {
        let principal = self.principal()?;
        if let Ok(inbox) = self.href(
            &principal,
            (CAL, "schedule-inbox-URL"),
            "<c:schedule-inbox-URL/>",
        ) && let Ok(default) = self.href(
            &inbox,
            (CAL, "schedule-default-calendar-URL"),
            "<c:schedule-default-calendar-URL/>",
        ) {
            return Ok(default);
        }
        self.calendar_collections(&principal, true)?
            .into_iter()
            .next()
            .ok_or_else(|| {
                MailError::Invalid("This account has no writable default calendar.".into())
            })
    }
    fn writable_resource(&self, id: &str) -> Result<Resource> {
        let (collection, uid, _) = identity(id)?;
        let folder = self
            .collections()?
            .into_iter()
            .find(|u| u.path() == collection)
            .ok_or(MailError::StaleMailbox)?;
        let mut candidate = folder.clone();
        candidate
            .path_segments_mut()
            .map_err(|_| invalid())?
            .pop_if_empty()
            .push(&format!("{uid}.ics"));
        if let Some(resource) = self.read_resource(candidate)?
            && self.check_resource(&resource, uid)?
        {
            return Ok(resource);
        }
        // Resource names are opaque. Read just UIDs to resolve calendar servers that use
        // different file names, including entries moved across calendar ranges.
        let query = r#"<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-data><c:comp name="VCALENDAR"><c:comp name="VEVENT"><c:prop name="UID"/></c:comp></c:comp></c:calendar-data></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"/></c:comp-filter></c:filter></c:calendar-query>"#;
        let (base, xml) = self.request(b"REPORT", &folder, "1", query)?;
        let doc = Document::parse(&xml).map_err(service("Calendar edit"))?;
        for entry in doc
            .descendants()
            .filter(|n| n.has_tag_name((DAV, "response")))
        {
            let text = |tag| {
                entry
                    .descendants()
                    .find(|n| n.has_tag_name(tag))
                    .and_then(|n| n.text())
            };
            let Some(body) = text((CAL, "calendar-data")) else {
                continue;
            };
            let cal = body.parse::<Calendar>().map_err(service("Calendar edit"))?;
            if !cal
                .components
                .iter()
                .any(|c| matches!(c,CalendarComponent::Event(e) if e.get_uid()==Some(uid)))
            {
                continue;
            }
            let url = destination(&base, child_href(entry).ok_or_else(invalid)?)?;
            let resource = self.read_resource(url)?.ok_or(MailError::StaleMailbox)?;
            if self.check_resource(&resource, uid)? {
                return Ok(resource);
            }
        }
        Err(MailError::StaleMailbox)
    }
    fn check_resource(&self, resource: &Resource, uid: &str) -> Result<bool> {
        let cal = resource
            .body
            .parse::<Calendar>()
            .map_err(service("Calendar edit"))?;
        let mut events = cal.components.iter().filter_map(|c| match c {
            CalendarComponent::Event(e) => Some(e),
            _ => None,
        });
        let Some(event) = events.next().filter(|e| e.get_uid() == Some(uid)) else {
            return Ok(false);
        };
        if events.next().is_some()
            || ["RRULE", "EXRULE", "RECURRENCE-ID", "RDATE", "EXDATE"]
                .iter()
                .any(|key| {
                    event.properties().contains_key(*key)
                        || event.multi_properties().contains_key(*key)
                })
        {
            return Err(series());
        }
        if let Some(org) = event.properties().get("ORGANIZER")
            && !participant_email(org).is_some_and(|a| a.eq_ignore_ascii_case(&self.user))
        {
            return Err(MailError::Invalid(
                "Only the organizer can change this meeting.".into(),
            ));
        }
        Ok(true)
    }
}

/// The collection an agenda names by its path, which may have lost its trailing slash.
fn collection_named(collections: Vec<Url>, id: &str) -> Result<Url> {
    collections
        .into_iter()
        .find(|u| u.path().trim_end_matches('/') == id)
        .ok_or(MailError::StaleMailbox)
}
fn series() -> MailError {
    MailError::Invalid("Edit this recurring series in its calendar service.".into())
}
fn identity(id: &str) -> Result<(&str, &str, &str)> {
    let (path, rest) = id.split_once('|').ok_or(MailError::StaleMailbox)?;
    let (uid, start) = rest.rsplit_once('|').ok_or(MailError::StaleMailbox)?;
    if uid.is_empty() || start.is_empty() || start.chars().any(char::is_control) {
        return Err(MailError::StaleMailbox);
    }
    Ok((path, uid, start))
}
fn event_fields(uid: &str, event: &Appointment) -> Event {
    let mut e = Event::new();
    e.uid(uid)
        .summary(&event.title)
        .location(&event.location)
        .timestamp(Utc::now());
    match event.when {
        When::Timed { start, end } => {
            e.starts(start).ends(end);
        }
        When::AllDay { start, end } => {
            e.starts(start).ends(end);
        }
    };
    e
}
fn new_event(uid: &str, event: &Appointment) -> Result<Event> {
    let mut e = event_fields(uid, event);
    if !event.scheduling.guests.is_empty() {
        let organizer = event.scheduling.organizer.as_deref().ok_or_else(invalid)?;
        e.add_property("ORGANIZER", format!("mailto:{organizer}"));
        for guest in &event.scheduling.guests {
            let mut attendee =
                icalendar::Property::new("ATTENDEE", format!("mailto:{}", guest.email));
            attendee
                .add_parameter("RSVP", "TRUE")
                .add_parameter("PARTSTAT", "NEEDS-ACTION");
            e.append_multi_property(attendee);
        }
    }
    if let Some(minutes) = event.scheduling.alert {
        e.alarm(icalendar::Alarm::display(
            &event.title,
            -chrono::Duration::minutes(minutes.into()),
        ));
    }
    Ok(e)
}
impl CalendarWriter for CalDav {
    fn create(&self, request: Uuid, event: &Appointment) -> Result<String> {
        let folder = match event.calendar_id.as_deref() {
            Some(id) => collection_named(self.collections()?, id)?,
            None => self.default_calendar()?,
        };
        let mut url = folder.clone();
        url.path_segments_mut()
            .map_err(|_| invalid())?
            .pop_if_empty()
            .push(&format!("{request}.ics"));
        let uid = request.to_string();
        let e = new_event(&uid, event)?;
        let id = format!(
            "{}|{}|{}",
            folder.path(),
            uid,
            e.property_value("DTSTART").ok_or_else(invalid)?
        );
        let text = Calendar::from(e).to_string();
        let status = self.send_calendar(Method::PUT, &url, ("If-None-Match", "*"), Some(text))?;
        if status == StatusCode::PRECONDITION_FAILED {
            let resource = self.writable_resource(&id)?;
            let previous = decode(&resource.body, folder.path())?
                .into_iter()
                .next()
                .ok_or(MailError::StaleMailbox)?;
            if resource.url != url
                || previous.title != event.title
                || previous.when != event.when
                || previous.location != event.location
                || !previous.scheduling.same_guests(&event.scheduling)
            {
                return Err(MailError::StaleMailbox);
            }
        }
        Ok(id)
    }
    fn created_collection(&self, id: &str) -> Option<String> {
        let (collection, ..) = identity(id).ok()?;
        Some(collection.trim_end_matches('/').to_owned())
    }
    fn update(&self, original: &Appointment, edited: &Appointment) -> Result<()> {
        let resource = self.writable_resource(&original.id)?;
        let text = patch(&resource.body, original, edited)?;
        if self.send_calendar(
            Method::PUT,
            &resource.url,
            ("If-Match", &resource.etag),
            Some(text),
        )? == StatusCode::PRECONDITION_FAILED
        {
            return Err(MailError::StaleMailbox);
        }
        Ok(())
    }
    fn delete(&self, id: &str) -> Result<()> {
        let resource = self.writable_resource(id)?;
        if self.send_calendar(
            Method::DELETE,
            &resource.url,
            ("If-Match", &resource.etag),
            None,
        )? == StatusCode::PRECONDITION_FAILED
        {
            return Err(MailError::StaleMailbox);
        }
        Ok(())
    }
}

fn patch(body: &str, original: &Appointment, edited: &Appointment) -> Result<String> {
    let (path, uid, start) = identity(&original.id)?;
    let current = decode(body, path)?
        .into_iter()
        .next()
        .ok_or(MailError::StaleMailbox)?;
    if current.title != original.title
        || current.when != original.when
        || current.location != original.location
    {
        return Err(MailError::StaleMailbox);
    }
    let mut fields = event_fields(uid, edited);
    fields.add_property(INITIAL_START, start);
    let parsed = body.parse::<Calendar>().map_err(service("Calendar edit"))?;
    if let Some(CalendarComponent::Event(e)) = parsed
        .components
        .iter()
        .find(|c| matches!(c, CalendarComponent::Event(_)))
    {
        fields.sequence(e.get_sequence().unwrap_or(0).saturating_add(1));
    }
    let mut keys = vec!["SEQUENCE", "DTSTAMP"];
    if original.title != edited.title {
        keys.push("SUMMARY");
    }
    if original.location != edited.location {
        keys.push("LOCATION");
    }
    if original.when != edited.when {
        keys.extend(["DTSTART", "DTEND", "DURATION", INITIAL_START]);
    }
    let mut output = String::new();
    let mut lines = body.split_inclusive('\n').peekable();
    let mut event = false;
    let mut nested = 0usize;
    while let Some(first) = lines.next() {
        let line = first.trim_end_matches(['\r', '\n']);
        if line.eq_ignore_ascii_case("END:VEVENT") && event && nested == 0 {
            for key in &keys {
                if let Some(p) = fields.properties().get(*key) {
                    let line: String = p.clone().try_into().map_err(service("Calendar edit"))?;
                    output.push_str(&line);
                }
            }
            event = false;
        }
        let name = line.split([';', ':']).next().unwrap_or_default();
        let skip = event && nested == 0 && keys.iter().any(|k| name.eq_ignore_ascii_case(k));
        if !skip {
            output.push_str(first);
        }
        while lines.peek().is_some_and(|s| s.starts_with([' ', '\t'])) {
            if let Some(s) = lines.next()
                && !skip
            {
                output.push_str(s);
            }
        }
        if event && line.starts_with("BEGIN:") {
            nested += 1;
        }
        if event && line.starts_with("END:") {
            nested = nested.saturating_sub(1);
        }
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            event = true;
        }
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caldav_meeting_should_request_responses_and_round_trip_its_alarm() {
        let mut event = Appointment {
            id: "abc".into(),
            calendar_id: None,
            title: "Dinner".into(),
            location: String::new(),
            meeting: None,
            scheduling: Default::default(),
            when: When::from_provider("2026-04-04", "2026-04-05", true).unwrap(),
        };
        event
            .scheduling
            .invite("a@example.org,b@example.org", "host@example.org")
            .unwrap();
        event.scheduling.alert = Some(15);
        let ics = Calendar::from(new_event("abc", &event).unwrap()).to_string();
        assert!(ics.contains("RSVP=TRUE"));
        let saved = decode(&ics, "/home/").unwrap();
        assert!(saved[0].scheduling.same_guests(&event.scheduling));
        assert_eq!(saved[0].scheduling.alert, Some(15));
        let answered = decode(&ics.replace("NEEDS-ACTION", "DECLINED"), "/home/").unwrap();
        assert_eq!(
            answered[0].scheduling.guests[0].reply,
            Some(mail_core::invitations::Rsvp::Decline)
        );
    }
    #[test]
    fn calendar_writes_check_the_entity_version_and_keep_a_concurrent_server_edit() {
        let mut server = mockito::Server::new();
        let create = server
            .mock("PUT", "/account/event.ics")
            .match_header("if-none-match", "*")
            .match_body("calendar")
            .with_status(201)
            .create();
        let update = server
            .mock("PUT", "/account/event.ics")
            .match_header("if-match", "old")
            .match_body("edited")
            .with_status(412)
            .create();
        let delete = server
            .mock("DELETE", "/account/event.ics")
            .match_header("if-match", "latest")
            .with_status(204)
            .create();
        let api = CalDav {
            service: Service::ICloud,
            client: Client::new(),
            user: "reader@example.org".into(),
            password: "fixture".into(),
        };
        let url = Url::parse(&format!("{}/account/event.ics", server.url())).unwrap();
        assert_eq!(
            api.send_calendar(
                Method::PUT,
                &url,
                ("If-None-Match", "*"),
                Some("calendar".into())
            )
            .unwrap(),
            StatusCode::CREATED
        );
        assert_eq!(
            api.send_calendar(
                Method::PUT,
                &url,
                ("If-Match", "old"),
                Some("edited".into())
            )
            .unwrap(),
            StatusCode::PRECONDITION_FAILED
        );
        assert_eq!(
            api.send_calendar(Method::DELETE, &url, ("If-Match", "latest"), None)
                .unwrap(),
            StatusCode::NO_CONTENT
        );
        create.assert();
        update.assert();
        delete.assert();
    }
    #[test]
    fn a_new_appointment_should_go_to_the_collection_the_agenda_named() {
        let collections = [
            "https://dav.example/1/calendars/home/",
            "https://dav.example/1/calendars/family/",
        ]
        .map(|u| Url::parse(u).unwrap())
        .to_vec();
        assert_eq!(
            collection_named(collections.clone(), "/1/calendars/family")
                .unwrap()
                .as_str(),
            "https://dav.example/1/calendars/family/"
        );
        assert!(matches!(
            collection_named(collections, "/1/calendars/gone"),
            Err(MailError::StaleMailbox)
        ));
    }
    #[test]
    fn moving_a_personal_appointment_preserves_its_alarm_notes_and_existing_tag_id() {
        let raw = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:stable\r\nDTSTART:20261210T100000Z\r\nDURATION:PT1H\r\nSUMMARY:Original\r\nDESCRIPTION:A\\, B\\nC\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Original\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let initial = decode(raw, "/personal/").unwrap().remove(0);
        let moved = Appointment {
            title: "Moved, yes".into(),
            when: When::from_provider("2026-12-11", "2026-12-12", true).unwrap(),
            ..initial.clone()
        };
        let edited = patch(raw, &initial, &moved).unwrap();
        assert_eq!(decode(&edited, "/personal/").unwrap(), vec![moved]);
        assert!(edited.contains("DESCRIPTION:A\\, B\\nC\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:Original\r\nTRIGGER:-PT15M\r\nEND:VALARM"));
        assert!(!edited.contains("DURATION:"));
    }
    #[test]
    fn a_stale_drag_cannot_overwrite_an_edit_made_by_a_different_device() {
        let raw = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:studio\r\nDTSTART:20261210T100000Z\r\nDTEND:20261210T110000Z\r\nSUMMARY:Design\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let original = decode(raw, "/primary/").unwrap().remove(0);
        let moved = Appointment {
            location: "Studio".into(),
            ..original.clone()
        };
        assert!(matches!(
            patch(
                &raw.replace("SUMMARY:Design", "SUMMARY:Review"),
                &original,
                &moved
            ),
            Err(MailError::StaleMailbox)
        ));
    }
}
