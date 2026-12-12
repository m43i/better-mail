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

impl GoogleCalendar {
    fn is_primary(&self, calendar: &str) -> Result<bool> {
        let listed: super::ListedCalendar = execute(
            self.0
                .request(Method::GET, &["users", "me", "calendarList", calendar])?,
        )?
        .json()
        .map_err(service("Google calendars"))?;
        Ok(listed.primary == Some(true))
    }
}

impl CalendarWriter for GoogleCalendar {
    fn create(&self, request: Uuid, event: &Appointment) -> Result<String> {
        // UUID hex is a valid base32hex Google event ID. A retry addresses the same event.
        let id = request.simple().to_string();
        let calendar = event.calendar_id.as_deref().unwrap_or("primary");
        // Appointments outside the primary calendar name their calendar, as the agenda reads
        // them. Learn which it is before creating, so a failed lookup creates nothing.
        let primary = calendar == "primary" || self.is_primary(calendar)?;
        let identity = |id: String| {
            if primary {
                id
            } else {
                format!("{id}|{calendar}")
            }
        };
        let (start, end) = moments(&event.when);
        let mut req = self
            .0
            .request(Method::POST, &["calendars", calendar, "events"])?;
        let mut data = json!({"id":id,"summary":event.title,"location":event.location,"start":start,"end":end});
        if !event.scheduling.guests.is_empty() {
            req = req.query(&[("sendUpdates", "all")]);
            data["attendees"] = Value::Array(
                event
                    .scheduling
                    .guests
                    .iter()
                    .map(|g| json!({"email":g.email}))
                    .collect(),
            );
        }
        if let Some(minutes) = event.scheduling.alert {
            data["reminders"] =
                json!({"useDefault":false,"overrides":[{"method":"popup","minutes":minutes}]});
        }
        let response = req
            .json(&data)
            .send()
            .map_err(|e| service("Google Calendar")(e.without_url()))?;
        if response.status() == StatusCode::CONFLICT {
            // Recover only our original insertion, never overwrite a conflicting event.
            let prior: super::Event = execute(
                self.0
                    .request(Method::GET, &["calendars", calendar, "events", &id])?,
            )?
            .json()
            .map_err(service("Google Calendar"))?;
            let saved = prior.appointment()?.ok_or(MailError::StaleMailbox)?;
            if saved.id == id
                && saved.title == event.title
                && saved.location == event.location
                && saved.when == event.when
                && saved.scheduling.same_guests(&event.scheduling)
                && saved.scheduling.alert == event.scheduling.alert
            {
                return Ok(identity(id));
            }
            return Err(MailError::Invalid(
                "This appointment already exists with different details. Refresh the calendar."
                    .into(),
            ));
        }
        let created: Identity = response
            .error_for_status()
            .map_err(|e| service("Google Calendar")(e.without_url()))?
            .json()
            .map_err(service("Google Calendar"))?;
        Ok(identity(created.id))
    }

    fn created_collection(&self, id: &str) -> Option<String> {
        id.split_once('|').map(|(_, calendar)| calendar.to_owned())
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
        let alert_changed = original.scheduling.alert != event.scheduling.alert;
        if !patch.is_empty() || alert_changed {
            let (id, calendar) = original
                .id
                .split_once('|')
                .unwrap_or((&original.id, "primary"));
            let mut req = self
                .0
                .request(Method::PATCH, &["calendars", calendar, "events", id])?;
            if !patch.is_empty() && !original.scheduling.guests.is_empty() {
                req = req.query(&[("sendUpdates", "all")]);
            }
            if alert_changed {
                // A Google patch replaces the entire overrides array. Read it under an
                // entity tag and change only the displayed popup, keeping other channels.
                let current: Value = execute(
                    self.0
                        .request(Method::GET, &["calendars", calendar, "events", id])?
                        .query(&[("fields", "etag,reminders")]),
                )?
                .json()
                .map_err(service("Google reminders"))?;
                let mut alerts = current["reminders"]["overrides"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let popup = alerts.iter().position(|a| a["method"] == "popup");
                if popup.and_then(|i| alerts[i]["minutes"].as_u64())
                    != original.scheduling.alert.map(u64::from)
                {
                    return Err(MailError::StaleMailbox);
                }
                if let Some(i) = popup {
                    alerts.remove(i);
                }
                if let Some(minutes) = event.scheduling.alert {
                    alerts.insert(0, json!({"method":"popup","minutes":minutes}));
                }
                patch.insert(
                    "reminders".into(),
                    json!({"useDefault":false,"overrides":alerts}),
                );
                req = req.header(
                    "If-Match",
                    current["etag"].as_str().ok_or(MailError::StaleMailbox)?,
                );
            }
            execute(req.json(&patch))?;
        }
        Ok(())
    }

    fn delete(&self, id: &str) -> Result<()> {
        let (id, calendar) = id.split_once('|').unwrap_or((id, "primary"));
        let res = self
            .0
            .request(Method::DELETE, &["calendars", calendar, "events", id])?
            .query(&[("sendUpdates", "all")])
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
    fn creating_a_meeting_should_notify_guests_and_save_a_popup() {
        let mut server = mockito::Server::new();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), false);
        let mut event=serde_json::from_value::<super::super::Event>(json!({"id":"id","summary":"Sync","start":{"date":"2026-05-04"},"end":{"date":"2026-05-05"}})).unwrap().appointment().unwrap().unwrap();
        event
            .scheduling
            .invite("a@example.org", "host@example.org")
            .unwrap();
        event.scheduling.alert = Some(10);
        let add=server.mock("POST","/calendars/primary/events").match_query(Matcher::UrlEncoded("sendUpdates".into(),"all".into()))
            .match_body(Matcher::PartialJson(json!({"attendees":[{"email":"a@example.org"}],"reminders":{"useDefault":false,"overrides":[{"method":"popup","minutes":10}]}})))
            .with_body(r#"{"id":"id"}"#).create();
        source.create(Uuid::new_v4(), &event).unwrap();
        add.assert();
    }
    #[test]
    fn changing_a_google_popup_should_preserve_other_alerts_and_guest_replies() {
        let mut server = mockito::Server::new();
        let api = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), false);
        let data = json!({"id":"abc","start":{"date":"2026-05-04"},"end":{"date":"2026-05-05"},"etag":"v1","attendees":[{"email":"a@example.org","responseStatus":"accepted"}],"reminders":{"overrides":[{"method":"popup","minutes":10},{"method":"email","minutes":30}]}});
        let event = serde_json::from_value::<super::super::Event>(data.clone())
            .unwrap()
            .appointment()
            .unwrap()
            .unwrap();
        assert_eq!(
            event.scheduling.guests[0].reply,
            Some(mail_core::invitations::Rsvp::Accept)
        );
        let path = "/calendars/primary/events/abc";
        server
            .mock("GET", path)
            .match_query(Matcher::Any)
            .with_body(data.to_string())
            .create();
        let update=server.mock("PATCH",path).match_header("if-match","v1")
          .match_body(Matcher::Json(json!({"reminders":{"useDefault":false,"overrides":[{"method":"popup","minutes":15},{"method":"email","minutes":30}]}}))).create();
        let mut edited = event.clone();
        edited.scheduling.alert = Some(15);
        api.update(&event, &edited).unwrap();
        update.assert();
    }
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
            scheduling: Default::default(),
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
            .match_query(Matcher::UrlEncoded("sendUpdates".into(), "all".into()))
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
            scheduling: Default::default(),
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
    #[test]
    fn an_appointment_in_a_secondary_calendar_should_carry_that_calendar_in_its_id() {
        let mut server = mockito::Server::new();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), true);
        let request = Uuid::new_v4();
        let id = request.simple().to_string();
        let event = Appointment {
            calendar_id: Some("family@group.calendar.google.com".into()),
            id: request.to_string(),
            title: "Dinner".into(),
            location: String::new(),
            scheduling: Default::default(),
            meeting: None,
            when: When::from_provider("2026-04-04", "2026-04-05", true).unwrap(),
        };
        let add = server
            .mock("POST", "/calendars/family@group.calendar.google.com/events")
            .with_status(200)
            .with_body(json!({"id":id}).to_string())
            .create();
        let listed = server
            .mock(
                "GET",
                "/users/me/calendarList/family@group.calendar.google.com",
            )
            .with_body(json!({"id":"family@group.calendar.google.com"}).to_string())
            .create();
        let saved = source.create(request, &event).unwrap();
        assert_eq!(saved, format!("{id}|family@group.calendar.google.com"));
        assert_eq!(
            source.created_collection(&saved).as_deref(),
            Some("family@group.calendar.google.com")
        );
        add.assert();
        listed.assert();
    }
    #[test]
    fn an_appointment_in_the_primary_calendar_should_keep_its_plain_id() {
        let mut server = mockito::Server::new();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), true);
        let request = Uuid::new_v4();
        let id = request.simple().to_string();
        let event = Appointment {
            calendar_id: Some("me@example.com".into()),
            id: request.to_string(),
            title: "Dinner".into(),
            location: String::new(),
            scheduling: Default::default(),
            meeting: None,
            when: When::from_provider("2026-04-04", "2026-04-05", true).unwrap(),
        };
        server
            .mock("POST", "/calendars/me@example.com/events")
            .with_body(json!({"id":id}).to_string())
            .create();
        server
            .mock("GET", "/users/me/calendarList/me@example.com")
            .with_body(json!({"id":"me@example.com","primary":true}).to_string())
            .create();
        assert_eq!(source.create(request, &event).unwrap(), id);
    }
    #[test]
    fn a_failed_calendar_lookup_should_create_nothing() {
        let mut server = mockito::Server::new();
        let source = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), true);
        let event = Appointment {
            calendar_id: Some("family@group.calendar.google.com".into()),
            id: String::new(),
            title: "Dinner".into(),
            location: String::new(),
            scheduling: Default::default(),
            meeting: None,
            when: When::from_provider("2026-04-04", "2026-04-05", true).unwrap(),
        };
        server
            .mock(
                "GET",
                "/users/me/calendarList/family@group.calendar.google.com",
            )
            .with_status(503)
            .create();
        let add = server
            .mock("POST", "/calendars/family@group.calendar.google.com/events")
            .expect(0)
            .create();
        assert!(source.create(Uuid::new_v4(), &event).is_err());
        add.assert();
    }
}
