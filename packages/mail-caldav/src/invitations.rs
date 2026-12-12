use super::*;
use mail_core::invitations::{
    Invitation, InvitationSource, Rsvp, event_time, participant_email, pending_attendee,
};

// Identify an occurrence independently of its position in the calendar object.
fn resource_key(url: &Url, event: &icalendar::Event) -> Result<String> {
    serde_json::to_string(&(
        url.as_str(),
        event.get_uid().ok_or_else(invalid)?,
        event.property_value("RECURRENCE-ID"),
    ))
    .map_err(service("Calendar invitation"))
}

impl InvitationSource for CalDav {
    fn invitations(&self, account_email: &str) -> Result<Vec<Invitation>> {
        let query = r#"<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:prop-filter name="ATTENDEE"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#;
        let mut pending = Vec::new();
        for url in self.collections()? {
            let (base, xml) = self.request(b"REPORT", &url, "1", query)?;
            let doc = Document::parse(&xml).map_err(service("CalDAV invitations"))?;
            for item in doc
                .descendants()
                .filter(|n| n.has_tag_name((DAV, "response")))
            {
                let Some(data) = item
                    .descendants()
                    .find(|n| n.has_tag_name((CAL, "calendar-data")))
                    .and_then(|n| n.text())
                else {
                    continue;
                };
                let resource = destination(&base, child_href(item).ok_or_else(invalid)?)?;
                let revision = item
                    .descendants()
                    .find(|n| n.has_tag_name((DAV, "getetag")))
                    .and_then(|n| n.text())
                    .unwrap_or_default();
                let calendar = data
                    .parse::<Calendar>()
                    .map_err(service("Calendar invitation"))?;
                for component in calendar.components {
                    let CalendarComponent::Event(e) = component else {
                        continue;
                    };
                    if e.property_value("STATUS") == Some("CANCELLED")
                        || !pending_attendee(&e, account_email)
                    {
                        continue;
                    }
                    let Some(when) = event_time(&e)? else {
                        continue;
                    };
                    let Some(organizer) =
                        e.properties().get("ORGANIZER").and_then(participant_email)
                    else {
                        continue;
                    };
                    pending.push(Invitation {
                        event: Appointment {
                            calendar_id: None,
                            id: resource_key(&resource, &e)?,
                            title: e.get_summary().unwrap_or_default().into(),
                            location: e.get_location().unwrap_or_default().into(),
                            scheduling: mail_core::calendar::Scheduling::from_ical(&e),
                            meeting: mail_core::calendar::ical_meeting_link(&e),
                            when,
                        },
                        organizer,
                        attendee: account_email.into(),
                        revision: revision.into(),
                    });
                }
            }
        }
        Ok(pending)
    }
    fn respond(&self, invite: &Invitation, response: Rsvp) -> Result<()> {
        let (href, uid, occurrence): (String, String, Option<String>) =
            serde_json::from_str(&invite.event.id).map_err(service("Calendar invitation"))?;
        let url = destination(
            &Url::parse(self.service.url()).map_err(service("CalDAV URL"))?,
            &href,
        )?;
        let current = self.read_resource(url)?.ok_or(MailError::StaleMailbox)?;
        if !invite.revision.is_empty() && invite.revision != current.etag {
            return Err(MailError::StaleMailbox);
        }
        let edited = reply_object(
            &current.body,
            &uid,
            occurrence.as_deref(),
            &invite.attendee,
            response,
        )?;
        if self.send_calendar(
            Method::PUT,
            &current.url,
            ("If-Match", &current.etag),
            Some(edited),
        )? == reqwest::StatusCode::PRECONDITION_FAILED
        {
            return Err(MailError::StaleMailbox);
        }
        Ok(())
    }
}

fn reply_object(
    input: &str,
    uid: &str,
    occurrence: Option<&str>,
    attendee: &str,
    response: Rsvp,
) -> Result<String> {
    let mut event_start = None;
    let mut guest: Option<(std::ops::Range<usize>, String)> = None;
    let mut depth = 0usize;
    let mut offset = 0;
    let mut lines = input.split_inclusive('\n').peekable();
    while let Some(first) = lines.next() {
        let start = offset;
        offset += first.len();
        while lines.peek().is_some_and(|s| s.starts_with([' ', '\t'])) {
            if let Some(next) = lines.next() {
                offset += next.len();
            }
        }
        let raw = &input[start..offset];
        let line = icalendar::parser::unfold(raw.trim_end_matches(['\r', '\n']));
        if line.eq_ignore_ascii_case("BEGIN:VEVENT") {
            event_start = Some(start);
            guest = None;
            depth = 0;
        } else if let Some(begin) = event_start {
            if line.eq_ignore_ascii_case("END:VEVENT") && depth == 0 {
                let wrapper = format!(
                    "BEGIN:VCALENDAR\r\n{}\r\nEND:VCALENDAR",
                    input[begin..offset].trim_end()
                );
                let cal = wrapper
                    .parse::<Calendar>()
                    .map_err(service("Calendar invitation"))?;
                if let Some(CalendarComponent::Event(e)) = cal.components.first()
                    && e.get_uid() == Some(uid)
                    && e.property_value("RECURRENCE-ID") == occurrence
                    && e.property_value("STATUS") != Some("CANCELLED")
                    && pending_attendee(e, attendee)
                    && let Some((range, replacement)) = guest.take()
                {
                    let mut result = input.to_owned();
                    result.replace_range(range, &replacement);
                    return Ok(result);
                }
                event_start = None;
            } else if line.starts_with("BEGIN:") {
                depth += 1;
            } else if line.starts_with("END:") {
                depth = depth.saturating_sub(1);
            } else if depth == 0
                && line
                    .get(..8)
                    .is_some_and(|key| key.eq_ignore_ascii_case("ATTENDEE"))
            {
                let prop =
                    icalendar::parser::Property::try_from(line.as_str()).map_err(|_| invalid())?;
                if prop.name.as_ref().eq_ignore_ascii_case("ATTENDEE")
                    && participant_email(&prop.into())
                        .is_some_and(|a| a.eq_ignore_ascii_case(attendee))
                {
                    guest = Some((start..offset, guest_response(&line, response)?));
                }
            }
        }
    }
    Err(MailError::StaleMailbox)
}

// Keep quoted parameters and the URI exactly as supplied by the organizer.
fn guest_response(line: &str, response: Rsvp) -> Result<String> {
    let mut quoted = false;
    let mut start = 0;
    let mut out = String::new();
    for (pos, c) in line.char_indices() {
        if c == '"' {
            quoted = !quoted;
        }
        if quoted || !matches!(c, ';' | ':') {
            continue;
        }
        let field = &line[start..pos];
        let key = field
            .trim_start_matches(';')
            .split('=')
            .next()
            .unwrap_or_default();
        if !key.eq_ignore_ascii_case("RSVP") && !key.eq_ignore_ascii_case("PARTSTAT") {
            out.push_str(field);
        }
        if c == ':' {
            out.push_str(";PARTSTAT=");
            out.push_str(response.partstat());
            out.push_str(&line[pos..]);
            let mut folded = String::new();
            let mut width = 0;
            for c in out.chars() {
                if width + c.len_utf8() > 75 {
                    folded.push_str("\r\n ");
                    width = 1;
                }
                folded.push(c);
                width += c.len_utf8();
            }
            folded.push_str("\r\n");
            return Ok(folded);
        }
        start = pos;
    }
    Err(invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_participation_preserves_other_attendees_occurrences_and_alarms() {
        let input = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:demo\r\nDTSTART:20261211T090000Z\r\nATTENDEE;CN=Mine;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:me@example.org\r\nATTENDEE;CN=Guest;PARTSTAT=ACCEPTED:mailto:guest@example.org\r\nDESCRIPTION:Keep\\, everything\\nincluding this\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:demo\r\nRECURRENCE-ID:20261218T090000Z\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:me@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let updated = reply_object(input, "demo", None, "me@example.org", Rsvp::Decline).unwrap();
        assert_eq!(
            updated,
            input.replace(";PARTSTAT=NEEDS-ACTION;RSVP=TRUE:", ";PARTSTAT=DECLINED:")
        );
    }
}
