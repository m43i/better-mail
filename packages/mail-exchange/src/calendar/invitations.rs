use super::*;
use crate::Collection;
use mail_core::invitations::*;
use mail_http::execute;
use serde_json::json;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    #[serde(flatten)]
    event: Event,
    response_status: Status,
    is_organizer: bool,
    organizer: Organizer,
    #[serde(rename = "@odata.etag", default)]
    revision: String,
}
#[derive(Deserialize)]
struct Status {
    response: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Organizer {
    email_address: Address,
}
#[derive(Deserialize)]
struct Address {
    address: String,
}
impl InvitationSource for Exchange {
    fn invitations(&self, account_email: &str) -> Result<Vec<Invitation>> {
        let mut req = self.0.request(Method::GET,&["events"])?.query(&[
            ("$top","250"),("$select","id,subject,location,start,end,originalStartTimeZone,isAllDay,isCancelled,isOrganizer,organizer,responseStatus")]);
        let mut out = Vec::new();
        loop {
            let page: Collection<Entry> =
                execute(req.header("Prefer", "outlook.timezone=\"UTC\""))?
                    .json()
                    .map_err(service("Exchange invitations"))?;
            for e in page.value {
                if e.is_organizer
                    || e.event.is_cancelled
                    || !matches!(e.response_status.response.as_str(), "none" | "notResponded")
                {
                    continue;
                }
                out.push(Invitation {
                    event: e.event.appointment()?,
                    organizer: e.organizer.email_address.address,
                    attendee: account_email.into(),
                    revision: e.revision,
                });
            }
            if let Some(url) = page.next {
                req = self.0.next(&url)?
            } else {
                break;
            }
        }
        Ok(out)
    }
    fn respond(&self, invite: &Invitation, response: Rsvp) -> Result<()> {
        let verb = match response {
            Rsvp::Accept => "accept",
            Rsvp::Tentative => "tentativelyAccept",
            Rsvp::Decline => "decline",
        };
        let mut req = self
            .0
            .request(Method::POST, &["events", &invite.event.id, verb])?
            .json(&json!({"sendResponse":true}));
        if !invite.revision.is_empty() {
            req = req.header("If-Match", &invite.revision);
        }
        execute(req)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn responds_to_a_pending_exchange_invitation_and_notifies_the_organizer() {
        let mut server = mockito::Server::new();
        let get=server.mock("GET","/me/events").match_query(mockito::Matcher::Any)
            .with_body(r#"{"value":[{"id":"ev","start":{"dateTime":"2026-12-11T08:00:00Z"},"end":{"dateTime":"2026-12-11T09:00:00Z"},"isAllDay":false,"isCancelled":false,"isOrganizer":false,"organizer":{"emailAddress":{"address":"host@example.org"}},"responseStatus":{"response":"notResponded"}}]}"#).create();
        let post = server
            .mock("POST", "/me/events/ev/tentativelyAccept")
            .match_body(mockito::Matcher::Json(json!({"sendResponse":true})))
            .with_status(202)
            .create();
        let api =
            Exchange(mail_http::Api::new(&format!("{}/me/", server.url()), "test".into()).unwrap());
        let inbox = api.invitations("me@example.org").unwrap();
        api.respond(&inbox[0], Rsvp::Tentative).unwrap();
        get.assert();
        post.assert();
    }
}
