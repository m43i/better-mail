use mail_core::{Result, calendar::*, service};
use mail_http::{Api, execute};
use reqwest::Method;
use serde::Deserialize;

pub struct GoogleCalendar(Api);
impl GoogleCalendar {
    pub fn new(token: String) -> Result<Self> {
        Ok(Self(Api::new(
            "https://www.googleapis.com/calendar/v3/",
            token,
        )?))
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Events {
    items: Vec<Event>,
    next_page_token: Option<String>,
}
#[derive(Deserialize)]
struct Event {
    id: String,
    summary: Option<String>,
    location: Option<String>,
    status: Option<String>,
    start: Option<Moment>,
    end: Option<Moment>,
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
        Ok(Some(Appointment {
            id: self.id,
            title: self.summary.unwrap_or_default(),
            location: self.location.unwrap_or_default(),
            when: When::from_provider(&start, &end, all_day)?,
        }))
    }
}
impl CalendarSource for GoogleCalendar {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
        let (from, to) = range.bounds()?;
        let mut token = None;
        let mut result = Vec::new();
        loop {
            let mut req = self
                .0
                .request(Method::GET, &["calendars", "primary", "events"])?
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

#[cfg(test)]
mod tests {
    use super::*;
    use mockito::Matcher;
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
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap());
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
