use super::GoogleCalendar;
use mail_core::{MailError, Result, Uuid, calendar::*, service};
use mail_http::execute;
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Identity {
    id: String,
}

fn moments(when: &When) -> (Value, Value) {
    match when {
        When::AllDay { start, end } => (json!({"date":start}), json!({"date":end})),
        When::Timed { start, end } => (
            json!({"dateTime":start.to_rfc3339()}),
            json!({"dateTime":end.to_rfc3339()}),
        ),
    }
}

impl CalendarWriter for GoogleCalendar {
    fn create(&self, request: Uuid, event: &Appointment) -> Result<String> {
        // UUID hex is a valid base32hex Google event ID. A retry addresses the same event.
        let id = request.simple().to_string();
        let (start, end) = moments(&event.when);
        let response = self.0.request(Method::POST,&["calendars","primary","events"])?
            .json(&json!({"id":id,"summary":event.title,"location":event.location,"start":start,"end":end}))
            .send().map_err(|e| service("Google Calendar")(e.without_url()))?;
        if response.status() == StatusCode::CONFLICT {
            // Recover only our original insertion, never overwrite a conflicting event.
            let prior: super::Event = execute(
                self.0
                    .request(Method::GET, &["calendars", "primary", "events", &id])?,
            )?
            .json()
            .map_err(service("Google Calendar"))?;
            let saved = prior.appointment()?.ok_or(MailError::StaleMailbox)?;
            if saved.id == id
                && saved.title == event.title
                && saved.location == event.location
                && saved.when == event.when
            {
                return Ok(id);
            }
            return Err(MailError::Invalid(
                "This appointment already exists with different details. Refresh the calendar."
                    .into(),
            ));
        }
        let identity: Identity = response
            .error_for_status()
            .map_err(|e| service("Google Calendar")(e.without_url()))?
            .json()
            .map_err(service("Google Calendar"))?;
        Ok(identity.id)
    }

    fn update(&self, original: &Appointment, event: &Appointment) -> Result<()> {
        let mut patch = serde_json::Map::new();
        if original.title != event.title {
            patch.insert("summary".into(), json!(event.title));
        }
        if original.location != event.location {
            patch.insert("location".into(), json!(event.location));
        }
        if original.when != event.when {
            let (mut start, mut end) = moments(&event.when);
            // Google recursively merges patch fields. Clear the mutually exclusive old representation.
            if std::mem::discriminant(&original.when) != std::mem::discriminant(&event.when) {
                let unused = if matches!(event.when, When::Timed { .. }) {
                    "date"
                } else {
                    "dateTime"
                };
                for moment in [&mut start, &mut end] {
                    moment[unused] = Value::Null;
                    moment["timeZone"] = Value::Null;
                }
            }
            patch.insert("start".into(), start);
            patch.insert("end".into(), end);
        }
        if !patch.is_empty() {
            let (id, calendar) = original
                .id
                .split_once('|')
                .unwrap_or((&original.id, "primary"));
            execute(
                self.0
                    .request(Method::PATCH, &["calendars", calendar, "events", id])?
                    .json(&patch),
            )?;
        }
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<()> {
        let (id, calendar) = id.split_once('|').unwrap_or((id, "primary"));
        let res = self
            .0
            .request(Method::DELETE, &["calendars", calendar, "events", id])?
            .send()
            .map_err(|e| service("Google Calendar")(e.without_url()))?;
        if !matches!(res.status(), StatusCode::NOT_FOUND | StatusCode::GONE) {
            res.error_for_status()
                .map_err(|e| service("Google Calendar")(e.without_url()))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_http::Api;
    use mockito::Matcher;
    #[test]
    fn primary_calendar_uses_stable_id_and_patches_only_edited_fields() {
        let mut server = mockito::Server::new();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), false);
        let request = Uuid::new_v4();
        let id = request.simple().to_string();
        let path = format!("/calendars/primary/events/{id}");
        let mut event = Appointment {
            calendar_id: None,
            id: request.to_string(),
            title: "Deadline".into(),
            location: "Desk".into(),
            meeting: None,
            when: When::from_provider("2026-03-26", "2026-03-27", true).unwrap(),
        };
        let add=server.mock("POST","/calendars/primary/events")
            .match_header("authorization","Bearer test")
            .match_body(Matcher::Json(json!({"id":id,"summary":"Deadline","location":"Desk","start":{"date":"2026-03-26"},"end":{"date":"2026-03-27"}})))
            .with_status(201).with_body(json!({"id":id}).to_string()).create();
        event.id = source.create(request, &event).unwrap();
        assert_eq!(event.id, id);
        let patch = server
            .mock("PATCH", path.as_str())
            .match_body(Matcher::Json(json!({"summary":"Print deadline"})))
            .with_body("{}")
            .create();
        let changed = Appointment {
            title: "Print deadline".into(),
            ..event.clone()
        };
        source.update(&event, &changed).unwrap();
        let remove = server
            .mock("DELETE", path.as_str())
            .with_status(204)
            .create();
        source.delete(&event.id).unwrap();
        add.assert();
        patch.assert();
        remove.assert();
    }
    #[test]
    fn retry_after_an_ambiguous_google_creation_recovers_matching_event() {
        let mut server = mockito::Server::new();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), false);
        let request = Uuid::new_v4();
        let id = request.simple().to_string();
        let event = Appointment {
            calendar_id: None,
            id: request.to_string(),
            title: "Trip".into(),
            location: String::new(),
            meeting: None,
            when: When::from_provider("2026-04-04", "2026-04-06", true).unwrap(),
        };
        server
            .mock("POST", "/calendars/primary/events")
            .with_status(409)
            .create();
        let path = format!("/calendars/primary/events/{id}");
        let get=server.mock("GET",path.as_str()).with_body(json!({"id":id,"summary":"Trip","start":{"date":"2026-04-04"},"end":{"date":"2026-04-06"}}).to_string()).create();
        assert_eq!(source.create(request, &event).unwrap(), id);
        get.assert();
    }
}
