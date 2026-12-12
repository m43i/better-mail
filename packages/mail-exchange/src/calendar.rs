use super::Exchange;
use mail_core::{Result, calendar::*, service};
use reqwest::Method;
use serde::Deserialize;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    id: String,
    subject: Option<String>,
    location: Option<Location>,
    start: Moment,
    end: Moment,
    original_start_time_zone: Option<String>,
    is_all_day: bool,
    is_cancelled: bool,
    online_meeting: Option<OnlineMeeting>,
    body: Option<Body>,
    organizer: Option<Participant>,
    #[serde(default)]
    attendees: Vec<Participant>,
    is_reminder_on: Option<bool>,
    reminder_minutes_before_start: Option<u32>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Participant {
    email_address: Option<Mailbox>,
    status: Option<Response>,
}
#[derive(Deserialize)]
struct Mailbox {
    address: Option<String>,
    name: Option<String>,
}
#[derive(Deserialize)]
struct Response {
    response: Option<String>,
}
#[derive(Deserialize)]
struct Body {
    content: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OnlineMeeting {
    join_url: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    display_name: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Moment {
    date_time: String,
}
impl Event {
    fn appointment(self) -> Result<Appointment> {
        let mut when = When::from_provider(&self.start.date_time, &self.end.date_time, false)?;
        if self.is_all_day
            && let When::Timed { start, end } = when
        {
            let zone = self
                .original_start_time_zone
                .as_deref()
                .and_then(provider_timezone)
                .unwrap_or(chrono_tz::UTC);
            when = When::AllDay {
                start: start.with_timezone(&zone).date_naive(),
                end: end.with_timezone(&zone).date_naive(),
            };
        }
        Ok(Appointment {
            calendar_id: None,
            id: self.id,
            title: self.subject.unwrap_or_default(),
            location: self
                .location
                .and_then(|l| l.display_name)
                .unwrap_or_default(),
            scheduling: Scheduling {
                organizer: self.organizer.and_then(|p| p.email_address?.address),
                guests: self
                    .attendees
                    .into_iter()
                    .filter_map(|p| {
                        let address = p.email_address?;
                        Some(Guest::new(
                            address.address?,
                            address.name.unwrap_or_default(),
                            p.status
                                .and_then(|s| s.response)
                                .as_deref()
                                .unwrap_or_default(),
                        ))
                    })
                    .collect(),
                alert: self
                    .reminder_minutes_before_start
                    .filter(|_| self.is_reminder_on == Some(true)),
            },
            meeting: self.online_meeting.and_then(|m| m.join_url).or_else(|| {
                let notes = self.body.and_then(|b| b.content).unwrap_or_default();
                find_meeting_link(&notes).map(|l| l.url)
            }),
            when,
        })
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphCalendar {
    id: String,
    name: String,
    hex_color: Option<String>,
    can_edit: Option<bool>,
    /// Only the calendar's owner can share it, so this tells an own calendar from a delegated one.
    can_share: Option<bool>,
    color: Option<String>,
}

impl GraphCalendar {
    fn collection(self) -> CalendarCollection {
        let color = self
            .hex_color
            .filter(|hex| !hex.trim().is_empty())
            .or_else(|| {
                let hex = match self.color.as_deref()? {
                    "lightBlue" => "#3b82c4",
                    "lightGreen" => "#4e9a43",
                    "lightOrange" => "#cd792f",
                    "lightGray" => "#747d8e",
                    "lightYellow" => "#b49228",
                    "lightTeal" => "#259590",
                    "lightPink" => "#ca638d",
                    "lightBrown" => "#a77754",
                    "lightRed" => "#c85555",
                    "maxColor" | "auto" => return None,
                    _ => return None,
                };
                Some(hex.into())
            });
        CalendarCollection {
            id: self.id,
            name: self.name,
            color,
            writable: self.can_edit.unwrap_or(false),
            // A delegated calendar takes new appointments only with Calendars.ReadWrite.Shared,
            // which Better Mail doesn't ask for.
            creatable: Some(self.can_edit.unwrap_or(false) && self.can_share.unwrap_or(false)),
        }
    }
}

impl Exchange {
    fn calendar_events(&self, id: Option<&str>, range: DateRange) -> Result<Vec<Appointment>> {
        let (start, end) = range.bounds()?;
        let req = match id {
            Some(id) => self
                .0
                .request(Method::GET, &["calendars", id, "calendarView"])?,
            None => self.0.request(Method::GET, &["calendarView"])?,
        };
        let req = req.query(&[
            ("startDateTime", start.as_str()),
            ("endDateTime", end.as_str()),
            ("$top", "1000"),
            (
                "$select",
                "id,subject,location,start,end,originalStartTimeZone,isAllDay,isCancelled,onlineMeeting,body,attendees,organizer,isReminderOn,reminderMinutesBeforeStart",
            ),
        ]);
        // A text body, so a meeting link in the notes reads as written, not HTML-escaped.
        let prefer = "outlook.timezone=\"UTC\", outlook.body-content-type=\"text\"";
        self.collection::<Event>(req, "Exchange calendar", Some(prefer))?
            .into_iter()
            .filter(|e| !e.is_cancelled)
            .map(Event::appointment)
            .collect()
    }
}

impl CalendarSource for Exchange {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
        self.calendar_events(None, range)
    }

    fn agenda(&self, range: DateRange) -> Result<CalendarAgenda> {
        let req = self
            .0
            .request(Method::GET, &["calendars"])?
            .query(&[("$select", "id,name,hexColor,color,canEdit,canShare")]);
        let calendars = self.collection::<GraphCalendar>(req, "Exchange calendars", None)?;
        let mut agenda = CalendarAgenda::default();
        for calendar in calendars {
            let events = self.calendar_events(Some(&calendar.id), range);
            agenda.add_collection(calendar.collection(), events);
        }
        Ok(agenda)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_http::Api;
    #[test]
    fn an_online_meeting_should_become_the_appointments_meeting_link() {
        let json = r#"{"id":"1","subject":"Sync","start":{"dateTime":"2026-12-11T10:00:00"},"end":{"dateTime":"2026-12-11T11:00:00"},"isAllDay":false,"isCancelled":false,"onlineMeeting":{"joinUrl":"https://teams.microsoft.com/l/meetup-join/abc"}}"#;
        let event: Event = serde_json::from_str(json).unwrap();
        assert_eq!(
            event.appointment().unwrap().meeting.as_deref(),
            Some("https://teams.microsoft.com/l/meetup-join/abc")
        );
        let json = r#"{"id":"2","start":{"dateTime":"2026-12-11T10:00:00"},"end":{"dateTime":"2026-12-11T11:00:00"},"isAllDay":false,"isCancelled":false,"body":{"contentType":"text","content":"Join Zoom https://us02web.zoom.us/j/7 today"}}"#;
        let event: Event = serde_json::from_str(json).unwrap();
        assert_eq!(
            event.appointment().unwrap().meeting.as_deref(),
            Some("https://us02web.zoom.us/j/7")
        );
    }
    #[test]
    fn one_failed_calendar_should_keep_the_successful_calendar_and_its_permissions() {
        let mut server = mockito::Server::new();
        let _calendars = server.mock("GET", "/me/calendars").match_query(mockito::Matcher::Any)
            .with_body(r#"{"value":[{"id":"work","name":"Work","canEdit":true,"canShare":true},{"id":"shared","name":"Shared","canEdit":false}]}"#).create();
        let _work = server.mock("GET", "/me/calendars/work/calendarView").match_query(mockito::Matcher::Any)
            .with_body(r#"{"value":[{"id":"review","subject":"Review","isAllDay":false,"isCancelled":false,"start":{"dateTime":"2026-04-01T10:00:00Z"},"end":{"dateTime":"2026-04-01T11:00:00Z"}}]}"#).create();
        let _shared = server
            .mock("GET", "/me/calendars/shared/calendarView")
            .match_query(mockito::Matcher::Any)
            .with_status(403)
            .create();
        let source = Exchange(Api::new(&format!("{}/me/", server.url()), "test".into()).unwrap());
        let agenda = source
            .agenda(DateRange {
                start: "2026-04-01".parse().unwrap(),
                end: "2026-04-02".parse().unwrap(),
            })
            .unwrap();
        assert_eq!(agenda.events.len(), 1);
        assert_eq!(agenda.events[0].calendar_id.as_deref(), Some("work"));
        assert_eq!(agenda.unavailable[0].0, "shared");
        assert!(agenda.collections[0].writable);
        assert!(!agenda.collections[1].writable);
    }

    #[test]
    fn only_own_editable_calendars_should_accept_new_appointments() {
        let accepts = |json: &str| {
            serde_json::from_str::<GraphCalendar>(json)
                .unwrap()
                .collection()
                .accepts_new()
        };
        assert!(accepts(
            r#"{"id":"own","name":"Own","canEdit":true,"canShare":true}"#
        ));
        assert!(!accepts(
            r#"{"id":"delegated","name":"Boss","canEdit":true,"canShare":false}"#
        ));
        assert!(!accepts(
            r#"{"id":"shared","name":"Team","canEdit":false,"canShare":false}"#
        ));
    }

    #[test]
    fn calendar_view_keeps_all_day_dates_in_the_organizers_timezone() {
        let mut server = mockito::Server::new();
        let request = server.mock("GET", "/me/calendarView")
            .match_query(mockito::Matcher::Any)
            .match_header(
                "Prefer",
                "outlook.timezone=\"UTC\", outlook.body-content-type=\"text\"",
            )
            .with_body(r#"{"value":[{"id":"a","subject":"Holiday","isAllDay":true,"isCancelled":false,"originalStartTimeZone":"Tokyo Standard Time","start":{"dateTime":"2026-03-31T15:00:00.0000000"},"end":{"dateTime":"2026-04-01T15:00:00.0000000"}}]}"#)
            .create();
        let source = Exchange(Api::new(&format!("{}/me/", server.url()), "test".into()).unwrap());
        let range = DateRange {
            start: "2026-04-01".parse().unwrap(),
            end: "2026-04-02".parse().unwrap(),
        };
        let items = source.appointments(range).unwrap();
        assert_eq!(
            items[0].when,
            When::AllDay {
                start: range.start,
                end: range.end
            }
        );
        request.assert();
    }
}

mod write;

mod invitations;
