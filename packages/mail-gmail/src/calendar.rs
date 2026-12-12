use mail_core::{Result, calendar::*, service};
use mail_http::{Api, execute};
use reqwest::Method;
use serde::Deserialize;

pub struct GoogleCalendar(Api, bool);
impl GoogleCalendar {
    pub fn new(token: String) -> Result<Self> {
        Ok(Self(
            Api::new("https://www.googleapis.com/calendar/v3/", token)?,
            false,
        ))
    }

    pub fn with_calendar_list(mut self, enabled: bool) -> Self {
        self.1 = enabled;
        self
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Events {
    #[serde(default)]
    items: Vec<Event>,
    next_page_token: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    id: String,
    summary: Option<String>,
    location: Option<String>,
    status: Option<String>,
    start: Option<Moment>,
    end: Option<Moment>,
    hangout_link: Option<String>,
    conference_data: Option<Conference>,
    description: Option<String>,
    organizer: Option<Person>,
    #[serde(default)]
    attendees: Vec<Person>,
    reminders: Option<Reminders>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    email: Option<String>,
    display_name: Option<String>,
    response_status: Option<String>,
    organizer: Option<bool>,
}
#[derive(Deserialize)]
struct Reminders {
    #[serde(default)]
    overrides: Vec<Alert>,
}
#[derive(Deserialize)]
struct Alert {
    method: String,
    minutes: u32,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Conference {
    #[serde(default)]
    entry_points: Vec<EntryPoint>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EntryPoint {
    entry_point_type: Option<String>,
    uri: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Moment {
    date: Option<String>,
    date_time: Option<String>,
}
impl Event {
    fn appointment(self) -> Result<Option<Appointment>> {
        if self.status.as_deref() == Some("cancelled") {
            return Ok(None);
        }
        let (Some(a), Some(b)) = (self.start, self.end) else {
            return Ok(None);
        };
        let all_day = a.date.is_some();
        let (Some(start), Some(end)) = (a.date.or(a.date_time), b.date.or(b.date_time)) else {
            return Ok(None);
        };
        // The video entry point is the conference, whichever service added it.
        let video = self.conference_data.and_then(|c| {
            c.entry_points
                .into_iter()
                .find(|e| e.entry_point_type.as_deref() == Some("video"))
                .and_then(|e| e.uri)
        });
        Ok(Some(Appointment {
            calendar_id: None,
            id: self.id,
            title: self.summary.unwrap_or_default(),
            location: self.location.unwrap_or_default(),
            scheduling: Scheduling {
                organizer: self.organizer.and_then(|p| p.email),
                guests: self
                    .attendees
                    .into_iter()
                    .filter(|p| p.organizer != Some(true))
                    .filter_map(|p| {
                        Some(Guest::new(
                            p.email?,
                            p.display_name.unwrap_or_default(),
                            p.response_status.as_deref().unwrap_or_default(),
                        ))
                    })
                    .collect(),
                alert: self.reminders.and_then(|r| {
                    r.overrides
                        .into_iter()
                        .find(|a| a.method == "popup")
                        .map(|a| a.minutes)
                }),
            },
            meeting: video.or(self.hangout_link).or_else(|| {
                // Descriptions are HTML: an anchor's encoded `&` is a plain `&` in the link.
                let mut notes = self.description.unwrap_or_default();
                for entity in ["&amp;", "&#38;", "&#x26;", "&#X26;"] {
                    notes = notes.replace(entity, "&");
                }
                find_meeting_link(&notes).map(|l| l.url)
            }),
            when: When::from_provider(&start, &end, all_day)?,
        }))
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CalendarList {
    #[serde(default)]
    items: Vec<ListedCalendar>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedCalendar {
    id: String,
    summary: Option<String>,
    summary_override: Option<String>,
    background_color: Option<String>,
    primary: Option<bool>,
    access_role: Option<String>,
}

impl GoogleCalendar {
    fn listed_calendars(&self) -> Result<Vec<ListedCalendar>> {
        let mut token = None;
        let mut calendars = Vec::new();
        loop {
            let mut req = self
                .0
                .request(Method::GET, &["users", "me", "calendarList"])?
                .query(&[("minAccessRole", "reader"), ("maxResults", "250")]);
            if let Some(t) = token {
                req = req.query(&[("pageToken", t)]);
            }
            let page: CalendarList = execute(req)?.json().map_err(service("Google calendars"))?;
            calendars.extend(page.items);
            token = page.next_page_token;
            if token.is_none() {
                return Ok(calendars);
            }
        }
    }

    fn calendar_events(&self, id: &str, range: DateRange) -> Result<Vec<Appointment>> {
        let (from, to) = range.bounds()?;
        let mut token = None;
        let mut result = Vec::new();
        loop {
            let mut req = self
                .0
                .request(Method::GET, &["calendars", id, "events"])?
                .query(&[
                    ("timeMin", &*from),
                    ("timeMax", &*to),
                    ("singleEvents", "true"),
                    ("orderBy", "startTime"),
                    ("maxResults", "2500"),
                ]);
            if let Some(t) = token {
                req = req.query(&[("pageToken", t)]);
            }
            let events: Events = execute(req)?.json().map_err(service("Google Calendar"))?;
            for event in events.items {
                if let Some(appointment) = event.appointment()? {
                    result.push(appointment);
                }
            }
            token = events.next_page_token;
            if token.is_none() {
                break;
            }
        }
        Ok(result)
    }
}

impl CalendarSource for GoogleCalendar {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
        self.calendar_events("primary", range)
    }

    fn agenda(&self, range: DateRange) -> Result<CalendarAgenda> {
        if !self.1 {
            return Ok(CalendarAgenda {
                events: self.appointments(range)?,
                ..Default::default()
            });
        }
        let mut agenda = CalendarAgenda::default();
        for calendar in self.listed_calendars()? {
            let events = self.calendar_events(&calendar.id, range).map(|mut events| {
                if calendar.primary != Some(true) {
                    for event in &mut events {
                        // Only the primary collection used to be visible. Keep its saved tags.
                        event.id = format!("{}|{}", event.id, calendar.id);
                    }
                }
                events
            });
            let writable = matches!(
                calendar.access_role.as_deref(),
                Some("owner" | "writer" | "writerWithoutPrivateAccess")
            );
            agenda.add_collection(
                CalendarCollection {
                    id: calendar.id,
                    name: calendar
                        .summary_override
                        .or(calendar.summary)
                        .unwrap_or_default(),
                    color: calendar.background_color,
                    writable,
                    creatable: Some(writable),
                },
                events,
            );
        }
        Ok(agenda)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mockito::Matcher;
    #[test]
    fn a_conference_should_become_the_appointments_meeting_link() {
        let event = |extra: &str| {
            let json = format!(
                r#"{{"id":"1","start":{{"date":"2026-12-11"}},"end":{{"date":"2026-12-12"}}{extra}}}"#
            );
            serde_json::from_str::<Event>(&json)
                .unwrap()
                .appointment()
                .unwrap()
                .unwrap()
                .meeting
        };
        assert_eq!(
            event(r#","hangoutLink":"https://meet.google.com/abc-defg-hij""#).as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(
            event(
                r#","conferenceData":{"entryPoints":[{"entryPointType":"phone","uri":"tel:+1"},{"entryPointType":"video","uri":"https://us02web.zoom.us/j/42"}]}"#
            )
            .as_deref(),
            Some("https://us02web.zoom.us/j/42")
        );
        assert_eq!(
            event(r#","description":"Agenda<br>Join: https://us02web.zoom.us/j/7""#).as_deref(),
            Some("https://us02web.zoom.us/j/7")
        );
        assert_eq!(
            event(
                r#","description":"<a href=\"https://example.zoom.us/j/42?from=calendar&amp;pwd=abc\">Join</a>""#
            )
            .as_deref(),
            Some("https://example.zoom.us/j/42?from=calendar&pwd=abc")
        );
        assert_eq!(
            event(
                r#","description":"<a href=\"https://example.zoom.us/j/42?from=calendar&#38;pwd=abc\">Join</a>""#
            )
            .as_deref(),
            Some("https://example.zoom.us/j/42?from=calendar&pwd=abc")
        );
        assert_eq!(event(""), None);
    }
    #[test]
    fn synced_calendars_should_keep_empty_collections_and_scope_duplicate_event_ids() {
        let mut server = mockito::Server::new();
        let _calendars = server.mock("GET", "/users/me/calendarList").match_query(Matcher::Any)
            .with_body(r##"{"items":[{"id":"personal","summary":"Personal","primary":true,"backgroundColor":"#97cf88"},{"id":"work","summary":"Work","summaryOverride":"Studio"},{"id":"empty","summary":"Travel"}]}"##).create();
        let appointment = r#"{"items":[{"id":"item","summary":"Review","start":{"date":"2026-04-01"},"end":{"date":"2026-04-02"}}]}"#;
        for path in ["/calendars/personal/events", "/calendars/work/events"] {
            server
                .mock("GET", path)
                .match_query(Matcher::Any)
                .with_body(appointment)
                .create();
        }
        let _empty = server
            .mock("GET", "/calendars/empty/events")
            .match_query(Matcher::Any)
            .with_body("{}")
            .create();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), true);
        let agenda = source
            .agenda(DateRange {
                start: "2026-04-01".parse().unwrap(),
                end: "2026-04-02".parse().unwrap(),
            })
            .unwrap();
        assert_eq!(agenda.collections.len(), 3);
        assert_eq!(agenda.collections[1].name, "Studio");
        assert_eq!(agenda.events.len(), 2);
        assert_eq!(agenda.events[0].id, "item");
        assert_eq!(agenda.events[1].id, "item|work");
        assert_eq!(agenda.events[1].calendar_id.as_deref(), Some("work"));
        let delete = server
            .mock("DELETE", "/calendars/work/events/item")
            .match_query(Matcher::UrlEncoded("sendUpdates".into(), "all".into()))
            .with_status(204)
            .create();
        source.delete(&agenda.events[1].id).unwrap();
        delete.assert();
    }

    #[test]
    fn calendar_reads_expanded_instances_across_pages_and_skips_cancellations() {
        let mut server = mockito::Server::new();
        let events = "/calendars/primary/events";
        let page1 = server
            .mock("GET", events)
            .match_query(Matcher::Regex(
                "^timeMin=.*singleEvents=true.*maxResults=2500$".into(),
            ))
            .with_body(r#"{"items":[{"id":"cancel","status":"cancelled"}],"nextPageToken":"two"}"#)
            .create();
        let page2 = server.mock("GET", events)
            .match_query(Matcher::UrlEncoded("pageToken".into(), "two".into()))
            .with_body(r#"{"items":[{"id":"meeting","summary":"Site visit","start":{"dateTime":"2026-04-01T09:00:00+02:00"},"end":{"dateTime":"2026-04-01T10:00:00+02:00"}}]}"#)
            .create();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), false);
        let items = source
            .appointments(DateRange {
                start: "2026-04-01".parse().unwrap(),
                end: "2026-04-02".parse().unwrap(),
            })
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].when,
            When::from_provider("2026-04-01T07:00:00Z", "2026-04-01T08:00:00Z", false).unwrap()
        );
        page1.assert();
        page2.assert();
    }
}

mod invitations;
mod write;
