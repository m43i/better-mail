use super::*;
use mail_core::{
    calendar::{Appointment, When},
    invitations::*,
};

impl InvitationSource for ExchangeServer {
    fn invitations(&self, account_email: &str) -> Result<Vec<Invitation>> {
        let mut cursor = 0u32;
        let mut out = Vec::new();
        loop {
            let request = format!(
                r#"<m:FindItem Traversal="Shallow"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="item:Subject"/><t:FieldURI FieldURI="calendar:Location"/><t:FieldURI FieldURI="calendar:Start"/><t:FieldURI FieldURI="calendar:End"/><t:FieldURI FieldURI="calendar:IsAllDayEvent"/><t:FieldURI FieldURI="calendar:IsCancelled"/><t:FieldURI FieldURI="calendar:Organizer"/></t:AdditionalProperties></m:ItemShape><m:IndexedPageItemView MaxEntriesReturned="250" Offset="{cursor}" BasePoint="Beginning"/><m:Restriction><t:IsEqualTo><t:FieldURI FieldURI="calendar:MyResponseType"/><t:FieldURIOrConstant><t:Constant Value="NoResponseReceived"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction><m:ParentFolderIds><t:DistinguishedFolderId Id="calendar"/></m:ParentFolderIds></m:FindItem>"#
            );
            let next = self.call("FindItem", &request, |root| {
                let folder = first(root, "RootFolder")?;
                for n in folder.descendants().filter(|n| {
                    n.has_tag_name((T, "CalendarItem")) && value(*n, "IsCancelled") != "true"
                }) {
                    let identifier = first(n, "ItemId")?;
                    let event = Appointment {
                        calendar_id: None,
                        id: id(n, "ItemId")?,
                        title: value(n, "Subject").into(),
                        location: value(n, "Location").into(),
                        scheduling: Default::default(),
                        meeting: None,
                        when: When::from_provider(
                            value(n, "Start"),
                            value(n, "End"),
                            value(n, "IsAllDayEvent") == "true",
                        )?,
                    };
                    out.push(Invitation {
                        event,
                        attendee: account_email.into(),
                        organizer: first(n, "Organizer")
                            .map(|o| value(o, "EmailAddress").to_owned())
                            .unwrap_or_default(),
                        revision: identifier.attribute("ChangeKey").unwrap_or_default().into(),
                    });
                }
                offset(folder, cursor)
            })?;
            let Some(n) = next else { break };
            cursor = n;
        }
        Ok(out)
    }
    fn respond(&self, invite: &Invitation, response: Rsvp) -> Result<()> {
        let action = match response {
            Rsvp::Accept => "AcceptItem",
            Rsvp::Tentative => "TentativelyAcceptItem",
            Rsvp::Decline => "DeclineItem",
        };
        let version = if invite.revision.is_empty() {
            String::new()
        } else {
            format!(r#" ChangeKey="{}""#, escape(&invite.revision))
        };
        let body = format!(
            r#"<m:CreateItem MessageDisposition="SendAndSaveCopy"><m:Items><t:{action}><t:ReferenceItemId Id="{}"{version}/></t:{action}></m:Items></m:CreateItem>"#,
            escape(&invite.event.id)
        );
        self.call("CreateItem", &body, |_| Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn responds_to_the_version_of_the_exchange_server_meeting_in_the_inbox() {
        let mut server = mockito::Server::new();
        let reply = |xml: &str| {
            format!(
                r#"<Response xmlns:t="{T}"><ResponseCode>NoError</ResponseCode>{xml}</Response>"#
            )
        };
        let list=server.mock("POST","/EWS").match_body(mockito::Matcher::Regex("calendar:MyResponseType".into())).with_body(reply(r#"<RootFolder IncludesLastItemInRange="true"><t:CalendarItem><t:ItemId Id="m1" ChangeKey="v1"/><t:Subject>Studio</t:Subject><t:Start>2026-12-10T12:00:00Z</t:Start><t:End>2026-12-10T13:00:00Z</t:End><t:Organizer><t:Mailbox><t:EmailAddress>host@example.org</t:EmailAddress></t:Mailbox></t:Organizer></t:CalendarItem></RootFolder>"#)).create();
        let respond = server
            .mock("POST", "/EWS")
            .match_body(mockito::Matcher::Regex(
                r#"<t:AcceptItem><t:ReferenceItemId Id="m1" ChangeKey="v1"/>"#.into(),
            ))
            .with_body(reply(""))
            .create();
        let ews = ExchangeServer {
            endpoint: Url::parse(&format!("{}/EWS", server.url())).unwrap(),
            username: "user".into(),
            password: "pass".into(),
        };
        let requests = ews.invitations("me@example.org").unwrap();
        assert_eq!(requests[0].organizer, "host@example.org");
        ews.respond(&requests[0], Rsvp::Accept).unwrap();
        list.assert();
        respond.assert();
    }
}
