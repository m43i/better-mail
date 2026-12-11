use super::*;
use mail_core::invitations::*;
use serde_json::json;

#[derive(Deserialize)]
struct Entry {
    #[serde(flatten)]
    event: Event,
    #[serde(default)]
    etag: String,
    organizer: Option<Person>,
    #[serde(default)]
    attendees: Vec<Person>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    #[serde(default)]
    email: String,
    #[serde(rename = "self", default)]
    own: bool,
    #[serde(default)]
    response_status: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct List {
    items: Vec<Entry>,
    next_page_token: Option<String>,
}

impl InvitationSource for GoogleCalendar {
    fn invitations(&self, _: &str) -> Result<Vec<Invitation>> {
        let mut token = None;
        let mut out = Vec::new();
        loop {
            let mut req = self.0.request(Method::GET,&["calendars","primary","events"])?.query(&[
                ("maxResults","2500"),("fields","nextPageToken,items(id,etag,summary,location,status,start,end,organizer(email,self),attendees(email,self,responseStatus))")]);
            if let Some(t) = token {
                req = req.query(&[("pageToken", t)]);
            }
            let page: List = execute(req)?
                .json()
                .map_err(service("Google invitations"))?;
            for entry in page.items {
                let Some(host) = entry.organizer.filter(|o| !o.own) else {
                    continue;
                };
                let Some(guest) = entry
                    .attendees
                    .into_iter()
                    .find(|p| p.own && p.response_status == "needsAction" && !p.email.is_empty())
                else {
                    continue;
                };
                if let Some(event) = entry.event.appointment()? {
                    out.push(Invitation {
                        event,
                        organizer: host.email,
                        attendee: guest.email,
                        revision: entry.etag,
                    });
                }
            }
            token = page.next_page_token;
            if token.is_none() {
                break;
            }
        }
        Ok(out)
    }
    fn respond(&self, invite: &Invitation, response: Rsvp) -> Result<()> {
        let status = match response {
            Rsvp::Accept => "accepted",
            Rsvp::Tentative => "tentative",
            Rsvp::Decline => "declined",
        };
        // attendeesOmitted on an update changes just the participant's own response.
        let mut req = self.0.request(Method::PATCH,&["calendars","primary","events",&invite.event.id])?
            .query(&[("sendUpdates","all")])
            .json(&json!({"attendeesOmitted":true,"attendees":[{"email":invite.attendee,"responseStatus":status}]}));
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
    fn replies_to_the_current_attendee_without_replacing_the_guest_list() {
        let mut server = mockito::Server::new();
        let base = "/calendars/primary/events";
        let get=server.mock("GET",base).match_query(mockito::Matcher::Any).with_body(r#"{"items":[{"id":"inv","etag":"v2","summary":"Design","start":{"date":"2026-12-11"},"end":{"date":"2026-12-12"},"organizer":{"email":"host@example.org"},"attendees":[{"email":"alias@example.org","self":true,"responseStatus":"needsAction"},{"email":"other@example.org","responseStatus":"accepted"}]}]}"#).create();
        let patch=server.mock("PATCH","/calendars/primary/events/inv").match_query(mockito::Matcher::UrlEncoded("sendUpdates".into(),"all".into())).match_header("if-match","v2").match_body(mockito::Matcher::Json(json!({"attendeesOmitted":true,"attendees":[{"email":"alias@example.org","responseStatus":"accepted"}]}))).create();
        let api = GoogleCalendar(Api::new(&server.url(), "test".into()).unwrap(), false);
        let inbox = api.invitations("account@example.org").unwrap();
        api.respond(&inbox[0], Rsvp::Accept).unwrap();
        get.assert();
        patch.assert();
    }
}
