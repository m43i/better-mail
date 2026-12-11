use super::Exchange;
use crate::Id;
use mail_core::{Result, Uuid, calendar::*, service};
use mail_http::execute;
use reqwest::{Method, StatusCode};
use serde_json::{Map, Value, json};

fn add_time(body: &mut Map<String, Value>, when: &When) {
    let (a, b, all_day) = match when {
        When::Timed { start, end } => (
            start.naive_utc().format("%Y-%m-%dT%H:%M:%S%.f").to_string(),
            end.naive_utc().format("%Y-%m-%dT%H:%M:%S%.f").to_string(),
            false,
        ),
        When::AllDay { start, end } => {
            (format!("{start}T00:00:00"), format!("{end}T00:00:00"), true)
        }
    };
    body.insert("start".into(), json!({"dateTime":a,"timeZone":"UTC"}));
    body.insert("end".into(), json!({"dateTime":b,"timeZone":"UTC"}));
    body.insert("isAllDay".into(), json!(all_day));
}

impl CalendarWriter for Exchange {
    fn create(&self, request: Uuid, event: &Appointment) -> Result<String> {
        let mut data = Map::new();
        data.insert("transactionId".into(), json!(request));
        data.insert("subject".into(), json!(event.title));
        data.insert("location".into(), json!({"displayName":event.location}));
        add_time(&mut data, &event.when);
        let path = match event.calendar_id.as_deref() {
            Some(calendar) => vec!["calendars", calendar, "events"],
            None => vec!["calendar", "events"],
        };
        let id: Id = execute(self.0.request(Method::POST, &path)?.json(&data))?
            .json()
            .map_err(service("Exchange calendar"))?;
        Ok(id.id)
    }
    fn update(&self, original: &Appointment, event: &Appointment) -> Result<()> {
        let mut patch = Map::new();
        if original.title != event.title {
            patch.insert("subject".into(), json!(event.title));
        }
        if original.location != event.location {
            patch.insert("location".into(), json!({"displayName":event.location}));
        }
        if original.when != event.when {
            add_time(&mut patch, &event.when);
        }
        if !patch.is_empty() {
            execute(
                self.0
                    .request(Method::PATCH, &["events", &original.id])?
                    .json(&patch),
            )?;
        }
        Ok(())
    }
    fn delete(&self, id: &str) -> Result<()> {
        let res = self
            .0
            .request(Method::DELETE, &["events", id])?
            .send()
            .map_err(|e| service("Exchange calendar")(e.without_url()))?;
        if res.status() != StatusCode::NOT_FOUND {
            res.error_for_status()
                .map_err(|e| service("Exchange calendar")(e.without_url()))?;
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
    fn create_uses_transaction_id_and_updates_a_specific_occurrence_by_opaque_id() {
        let mut server = mockito::Server::new();
        let api = Exchange(Api::new(&format!("{}/me/", server.url()), "test".into()).unwrap());
        let request = Uuid::new_v4();
        let mut event = Appointment {
            calendar_id: None,
            id: request.to_string(),
            title: "Meeting".into(),
            location: "HQ".into(),
            meeting: None,
            when: When::from_provider(
                "2026-04-03T11:00:00+02:00",
                "2026-04-03T12:00:00+02:00",
                false,
            )
            .unwrap(),
        };
        let add=server.mock("POST","/me/calendar/events")
            .match_body(Matcher::Json(json!({"transactionId":request,"subject":"Meeting","location":{"displayName":"HQ"},"isAllDay":false,"start":{"dateTime":"2026-04-03T09:00:00","timeZone":"UTC"},"end":{"dateTime":"2026-04-03T10:00:00","timeZone":"UTC"}})))
            .with_status(201).with_body(r#"{"id":"id/occurrence="}"#).create();
        event.id = api.create(request, &event).unwrap();
        let path = "/me/events/id%2Foccurrence=";
        let change = server
            .mock("PATCH", path)
            .match_body(Matcher::Json(json!({"location":{"displayName":"Studio"}})))
            .with_body("{}")
            .create();
        api.update(
            &event,
            &Appointment {
                location: "Studio".into(),
                ..event.clone()
            },
        )
        .unwrap();
        let remove = server.mock("DELETE", path).with_status(204).create();
        api.delete(&event.id).unwrap();
        add.assert();
        change.assert();
        remove.assert();
    }
    #[test]
    fn an_appointment_should_be_created_in_the_calendar_it_names() {
        let mut server = mockito::Server::new();
        let api = Exchange(Api::new(&format!("{}/me/", server.url()), "test".into()).unwrap());
        let event = Appointment {
            calendar_id: Some("family".into()),
            id: String::new(),
            title: "Dinner".into(),
            location: String::new(),
            meeting: None,
            when: When::from_provider("2026-04-03", "2026-04-04", true).unwrap(),
        };
        let add = server
            .mock("POST", "/me/calendars/family/events")
            .with_status(201)
            .with_body(r#"{"id":"dinner"}"#)
            .create();
        assert_eq!(api.create(Uuid::new_v4(), &event).unwrap(), "dinner");
        add.assert();
    }
}
