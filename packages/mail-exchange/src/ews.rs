//! On-premises Exchange Server 2013+ via Exchange Web Services.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use curl::easy::{Auth, Easy, List};
use mail_core::{
    Change, Draft, Folder, Letter, MailError, Mailbox, Outbox, PAGE_SIZE, Page, Result, Summary,
    service,
};
use quick_xml::escape::escape;
use roxmltree::{Document, Node};
use std::time::Duration;
use url::Url;

pub struct ExchangeServer {
    endpoint: Url,
    username: String,
    password: String,
}
const M: &str = "http://schemas.microsoft.com/exchange/services/2006/messages";
const T: &str = "http://schemas.microsoft.com/exchange/services/2006/types";
fn invalid() -> MailError {
    MailError::Invalid("Unexpected Exchange Web Services response.".into())
}
fn first<'a, 'b>(node: Node<'a, 'b>, tag: &str) -> Result<Node<'a, 'b>> {
    node.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == tag)
        .ok_or_else(invalid)
}
fn value<'a>(node: Node<'a, '_>, tag: &str) -> &'a str {
    first(node, tag)
        .ok()
        .and_then(|n| n.text())
        .unwrap_or_default()
}
fn display_mailbox(node: Node<'_, '_>) -> String {
    let name = value(node, "Name");
    let email = value(node, "EmailAddress");
    match (name.is_empty(), email.is_empty()) {
        (true, _) => email.into(),
        (_, true) => name.into(),
        _ => format!("{name} <{email}>"),
    }
}
fn id(node: Node<'_, '_>, tag: &str) -> Result<String> {
    Ok(first(node, tag)?
        .attribute("Id")
        .ok_or_else(invalid)?
        .into())
}
fn offset(root: Node<'_, '_>, current: u32) -> Result<Option<u32>> {
    if root.attribute("IncludesLastItemInRange") == Some("true") {
        return Ok(None);
    }
    root.attribute("IndexedPagingOffset")
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| *n > current)
        .map(Some)
        .ok_or_else(invalid)
}
impl ExchangeServer {
    pub fn new(endpoint: &str, username: String, password: String) -> Result<Self> {
        let endpoint = Url::parse(endpoint).map_err(service("EWS URL"))?;
        if endpoint.scheme() != "https"
            || endpoint.host_str().is_none()
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(MailError::Invalid(
                "Enter an HTTPS Exchange Web Services endpoint.".into(),
            ));
        }
        Ok(Self {
            endpoint,
            username,
            password,
        })
    }
    fn call<R>(
        &self,
        action: &str,
        body: &str,
        read: impl FnOnce(Node<'_, '_>) -> Result<R>,
    ) -> Result<R> {
        let envelope = format!(
            r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" xmlns:m="{M}" xmlns:t="{T}"><s:Header><t:RequestServerVersion Version="Exchange2013"/></s:Header><s:Body>{body}</s:Body></s:Envelope>"#
        );
        let mut curl = Easy::new();
        let err = service("EWS connection");
        curl.url(self.endpoint.as_str()).map_err(err)?;
        curl.username(&self.username)
            .map_err(service("EWS authentication"))?;
        curl.password(&self.password)
            .map_err(service("EWS authentication"))?;
        let mut auth = Auth::new();
        auth.basic(true).ntlm(true).gssnegotiate(true);
        curl.http_auth(&auth)
            .map_err(service("EWS authentication"))?;
        curl.timeout(Duration::from_secs(45))
            .map_err(service("EWS connection"))?;
        curl.post_fields_copy(envelope.as_bytes())
            .map_err(service("EWS request"))?;
        let mut headers = List::new();
        headers
            .append("Content-Type: text/xml; charset=utf-8")
            .map_err(service("EWS request"))?;
        headers
            .append(&format!("SOAPAction: \"{M}/{action}\""))
            .map_err(service("EWS request"))?;
        curl.http_headers(headers).map_err(service("EWS request"))?;
        let mut data = Vec::new();
        {
            let mut transfer = curl.transfer();
            transfer
                .write_function(|bytes| {
                    data.extend_from_slice(bytes);
                    Ok(bytes.len())
                })
                .map_err(service("EWS transport"))?;
            transfer.perform().map_err(service("EWS transport"))?;
        }
        let status = curl.response_code().map_err(service("EWS connection"))?;
        if status != 200 {
            return Err(service("EWS HTTP")(status));
        }
        let document = Document::parse(std::str::from_utf8(&data).map_err(service("EWS XML"))?)
            .map_err(service("EWS XML"))?;
        let root = document.root_element();
        let response = first(root, "ResponseCode")?.text().ok_or_else(invalid)?;
        if response != "NoError" {
            return Err(service("EWS")(response));
        }
        read(root)
    }
    fn folders_of_class(&self, class: &str, kind: &str) -> Result<Vec<(String, String)>> {
        let deleted: std::collections::HashSet<_> = self
            .folders_in("deleteditems", class, kind)?
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let mut folders = self.folders_in("msgfolderroot", class, kind)?;
        folders.retain(|(id, _)| !deleted.contains(id));
        Ok(folders)
    }

    fn folders_in(&self, parent: &str, class: &str, kind: &str) -> Result<Vec<(String, String)>> {
        let mut folders = Vec::new();
        let mut start = 0;
        loop {
            let body = format!(
                r#"<m:FindFolder Traversal="Deep"><m:FolderShape><t:BaseShape>Default</t:BaseShape></m:FolderShape><m:IndexedPageFolderView MaxEntriesReturned="100" Offset="{start}" BasePoint="Beginning"/><m:Restriction><t:IsEqualTo><t:FieldURI FieldURI="folder:FolderClass"/><t:FieldURIOrConstant><t:Constant Value="{class}"/></t:FieldURIOrConstant></t:IsEqualTo></m:Restriction><m:ParentFolderIds><t:DistinguishedFolderId Id="{parent}"/></m:ParentFolderIds></m:FindFolder>"#
            );
            let next = self.call("FindFolder", &body, |root| {
                let root = first(root, "RootFolder")?;
                for folder in first(root, "Folders")?
                    .children()
                    .filter(|n| n.has_tag_name((T, kind)))
                {
                    folders.push((id(folder, "FolderId")?, value(folder, "DisplayName").into()));
                }
                offset(root, start)
            })?;
            let Some(next) = next else { return Ok(folders) };
            start = next;
        }
    }

    fn distinguished(&self, folder: &str) -> Result<String> {
        self.call("GetFolder",&format!(r#"<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds><t:DistinguishedFolderId Id="{}"/></m:FolderIds></m:GetFolder>"#,escape(folder)),|root|id(root,"FolderId"))
    }
}
impl Mailbox for ExchangeServer {
    fn special_folder(&mut self, role: mail_core::SpecialFolder) -> Result<String> {
        self.distinguished(role.exchange_name())
    }
    fn draft_handle(&mut self, folder: &str, message: &str) -> Result<String> {
        let body = format!(
            r#"<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="item:IsDraft"/><t:FieldURI FieldURI="item:ParentFolderId"/></t:AdditionalProperties></m:ItemShape><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds></m:GetItem>"#,
            escape(message)
        );
        self.call("GetItem", &body, |root| {
            if value(root, "IsDraft") == "true" && id(root, "ParentFolderId")? == folder {
                Ok(message.into())
            } else {
                Err(MailError::StaleMailbox)
            }
        })
    }
    fn create_draft(&mut self, folder: &str, mime: &[u8]) -> Result<mail_core::RemoteDraft> {
        let body = format!(
            r#"<m:CreateItem MessageDisposition="SaveOnly"><m:SavedItemFolderId><t:FolderId Id="{}"/></m:SavedItemFolderId><m:Items><t:Message><t:MimeContent>{}</t:MimeContent><t:ExtendedProperty><t:ExtendedFieldURI PropertyTag="0x0E07" PropertyType="Integer"/><t:Value>8</t:Value></t:ExtendedProperty></t:Message></m:Items></m:CreateItem>"#,
            escape(folder),
            STANDARD.encode(mime)
        );
        let item = self.call("CreateItem", &body, |root| id(root, "ItemId"))?;
        Ok(mail_core::RemoteDraft {
            message: item.clone(),
            handle: item,
        })
    }
    fn discard_draft(&mut self, folder: &str, draft: &mail_core::RemoteDraft) -> Result<()> {
        match self.draft_handle(folder, &draft.message) {
            Ok(id) => self.change(folder, &id, Change::Trash),
            Err(MailError::StaleMailbox) => Ok(()),
            Err(MailError::Service {
                service: "EWS",
                message,
            }) if message == "ErrorItemNotFound" => Ok(()),
            Err(error) => Err(error),
        }
    }
    fn create_folder(&mut self, name: &str) -> Result<Folder> {
        let body = format!(
            r#"<m:CreateFolder><m:ParentFolderId><t:DistinguishedFolderId Id="msgfolderroot"/></m:ParentFolderId><m:Folders><t:Folder><t:DisplayName>{}</t:DisplayName></t:Folder></m:Folders></m:CreateFolder>"#,
            escape(name)
        );
        self.call("CreateFolder", &body, |root| {
            Ok(Folder::custom(id(root, "FolderId")?, name.into()))
        })
    }
    fn folders(&mut self) -> Result<Vec<Folder>> {
        let requested: Vec<_> = super::SYSTEM_FOLDERS
            .iter()
            .copied()
            .chain([("msgfolderroot", mail_core::FolderRole::Custom)])
            .collect();
        let ids: String = requested
            .iter()
            .map(|(name, _)| format!(r#"<t:DistinguishedFolderId Id="{name}"/>"#))
            .collect();
        let roles = self.call("GetFolder",&format!(r#"<m:GetFolder><m:FolderShape><t:BaseShape>IdOnly</t:BaseShape></m:FolderShape><m:FolderIds>{ids}</m:FolderIds></m:GetFolder>"#), |root| {
            let mut roles = std::collections::HashMap::new();
            for ((_,role), response) in requested.iter().zip(root.descendants().filter(|n| n.has_tag_name((M,"GetFolderResponseMessage")))) {
                if value(response,"ResponseCode") == "NoError" { roles.insert(id(response,"FolderId")?, *role); }
            }
            Ok(roles)
        })?;
        let mut folders = vec![];
        let mut start = 0;
        loop {
            let body = format!(
                r#"<m:FindFolder Traversal="Deep"><m:FolderShape><t:BaseShape>Default</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="folder:FolderClass"/><t:FieldURI FieldURI="folder:ParentFolderId"/></t:AdditionalProperties></m:FolderShape><m:IndexedPageFolderView MaxEntriesReturned="100" Offset="{start}" BasePoint="Beginning"/><m:ParentFolderIds><t:DistinguishedFolderId Id="msgfolderroot"/></m:ParentFolderIds></m:FindFolder>"#
            );
            let next = self.call("FindFolder", &body, |root| {
                let root = first(root, "RootFolder")?;
                for f in first(root, "Folders")?.children().filter(|n| {
                    n.has_tag_name((T, "Folder")) || n.has_tag_name((T, "SearchFolder"))
                }) {
                    let class = value(f, "FolderClass");
                    if !class.is_empty() && !class.starts_with("IPF.Note") {
                        continue;
                    }
                    let parent = first(f, "ParentFolderId")
                        .ok()
                        .and_then(|n| n.attribute("Id"));
                    let id = id(f, "FolderId")?;
                    let name = value(f, "DisplayName");
                    let mut role = roles
                        .get(&id)
                        .copied()
                        .unwrap_or(mail_core::FolderRole::Custom);
                    if role == mail_core::FolderRole::Custom
                        && parent.and_then(|id| roles.get(id))
                            == Some(&mail_core::FolderRole::Custom)
                        && mail_core::FolderRole::from_mailbox_name(name)
                            == mail_core::FolderRole::Archive
                    {
                        role = mail_core::FolderRole::Archive;
                    }
                    folders.push(Folder {
                        role,
                        inbox: role == mail_core::FolderRole::Inbox,
                        id,
                        name: value(f, "DisplayName").into(),
                    });
                }
                offset(root, start)
            })?;
            let Some(next) = next else { break };
            start = next;
        }
        Ok(folders)
    }
    fn list(&mut self, folder: &str, query: &str, cursor: Option<&str>) -> Result<Page> {
        let start = cursor
            .unwrap_or("0")
            .parse::<u32>()
            .map_err(service("EWS page"))?;
        let query = if query.is_empty() {
            String::new()
        } else {
            format!("<m:QueryString>{}</m:QueryString>", escape(query))
        };
        let folder = escape(folder);
        let body = format!(
            r#"<m:FindItem Traversal="Shallow"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="item:Subject"/><t:FieldURI FieldURI="item:Preview"/><t:FieldURI FieldURI="message:InternetMessageId"/><t:FieldURI FieldURI="item:ConversationId"/><t:FieldURI FieldURI="item:DateTimeReceived"/><t:FieldURI FieldURI="message:From"/><t:FieldURI FieldURI="item:HasAttachments"/><t:FieldURI FieldURI="item:DisplayTo"/><t:FieldURI FieldURI="message:IsRead"/><t:FieldURI FieldURI="item:Flag"/></t:AdditionalProperties></m:ItemShape><m:IndexedPageItemView MaxEntriesReturned="{PAGE_SIZE}" Offset="{start}" BasePoint="Beginning"/><m:SortOrder><t:FieldOrder Order="Descending"><t:FieldURI FieldURI="item:DateTimeReceived"/></t:FieldOrder></m:SortOrder><m:ParentFolderIds><t:FolderId Id="{folder}"/></m:ParentFolderIds>{query}</m:FindItem>"#
        );
        self.call("FindItem", &body, |root| {
            let root = first(root, "RootFolder")?;
            let mut messages = vec![];
            for m in first(root, "Items")?.children().filter(Node::is_element) {
                let from = first(m, "From")
                    .map(|f| display_mailbox(f))
                    .unwrap_or_default();
                messages.push(Summary {
                    internet_id: Some(
                        value(m, "InternetMessageId")
                            .trim_matches(['<', '>'])
                            .to_owned(),
                    )
                    .filter(|v| !v.is_empty()),
                    thread_keys: id(m, "ConversationId")
                        .ok()
                        .into_iter()
                        .map(|v| format!("native:{v}"))
                        .collect(),
                    id: id(m, "ItemId")?,
                    from,
                    to: value(m, "DisplayTo").into(),
                    has_attachments: value(m, "HasAttachments").parse().ok(),
                    snippet: mail_core::message_snippet(value(m, "Preview")),
                    subject: value(m, "Subject").into(),
                    date: value(m, "DateTimeReceived").into(),
                    received_at_ms: None,
                    read: value(m, "IsRead") == "true",
                    starred: value(m, "FlagStatus") == "Flagged",
                });
            }
            Ok(Page {
                messages,
                next: offset(root, start)?.map(|v| v.to_string()),
            })
        })
    }
    fn search(
        &mut self,
        folder: &str,
        search: &mail_core::MailSearch,
        cursor: Option<&str>,
    ) -> Result<Page> {
        let mut terms = Vec::new();
        if !search.text.is_empty() {
            terms.push(search.text.clone());
        }
        for (field, value) in [
            ("from", &search.from),
            ("to", &search.to),
            ("subject", &search.subject),
        ] {
            if !value.is_empty() {
                terms.push(format!("{field}:{}", serde_json::json!(value)));
            }
        }
        if search.attachments {
            terms.push("hasattachment:true".into());
        }
        if search.unread {
            terms.push("isread:false".into());
        }
        if search.starred {
            terms.push("isflagged:true".into());
        }
        // The Exchange server evaluates AQS dates in its own timezone.
        if let Some(d) = search.after.and_then(|d| d.pred_opt()) {
            terms.push(format!("received:>={}", d.format("%m/%d/%Y")));
        }
        if let Some(d) = search.before.and_then(|d| d.succ_opt()) {
            terms.push(format!("received:<{}", d.format("%m/%d/%Y")));
        }
        let mut page = self.list(folder, &terms.join(" AND "), cursor)?;
        if !search.to.is_empty() && !page.messages.is_empty() {
            let ids = page
                .messages
                .iter()
                .map(|m| format!(r#"<t:ItemId Id="{}"/>"#, escape(&m.id)))
                .collect::<String>();
            let body = format!(
                r#"<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="message:ToRecipients"/></t:AdditionalProperties></m:ItemShape><m:ItemIds>{ids}</m:ItemIds></m:GetItem>"#
            );
            self.call("GetItem", &body, |root| {
                for m in root
                    .descendants()
                    .filter(|n| n.has_tag_name((T, "Message")))
                {
                    if let Some(summary) = page
                        .messages
                        .iter_mut()
                        .find(|s| Some(&s.id) == id(m, "ItemId").ok().as_ref())
                    {
                        summary.to = m
                            .descendants()
                            .filter(|n| n.has_tag_name((T, "Mailbox")))
                            .map(display_mailbox)
                            .collect::<Vec<_>>()
                            .join(", ");
                    }
                }
                Ok(())
            })?;
        }
        page.messages.retain(|m| search.matches_headers(m, ""));
        Ok(page)
    }
    fn read(&mut self, _: &str, item: &str) -> Result<Letter> {
        let body = format!(
            r#"<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:IncludeMimeContent>true</t:IncludeMimeContent></m:ItemShape><m:ItemIds><t:ItemId Id="{}"/></m:ItemIds></m:GetItem>"#,
            escape(item)
        );
        self.call("GetItem", &body, |root| {
            let mime = value(root, "MimeContent")
                .split_ascii_whitespace()
                .collect::<String>();
            Letter::parse(&STANDARD.decode(mime).map_err(service("EWS MIME"))?)
        })
    }
    fn change(&mut self, _: &str, item: &str, change: Change<'_>) -> Result<()> {
        let item = escape(item);
        let (action, body) = match change {
            Change::Archive => {
                let archive = self
                    .folders()?
                    .into_iter()
                    .find(|f| f.role == mail_core::FolderRole::Archive)
                    .ok_or_else(|| {
                        MailError::Invalid("Choose an archive folder using Move to folder.".into())
                    })?;
                (
                    "MoveItem",
                    format!(
                        r#"<m:MoveItem><m:ToFolderId><t:FolderId Id="{}"/></m:ToFolderId><m:ItemIds><t:ItemId Id="{item}"/></m:ItemIds></m:MoveItem>"#,
                        escape(&archive.id)
                    ),
                )
            }
            Change::Permanent => (
                "DeleteItem",
                format!(
                    r#"<m:DeleteItem DeleteType="HardDelete"><m:ItemIds><t:ItemId Id="{item}"/></m:ItemIds></m:DeleteItem>"#
                ),
            ),
            Change::Trash => (
                "MoveItem",
                format!(
                    r#"<m:MoveItem><m:ToFolderId><t:DistinguishedFolderId Id="deleteditems"/></m:ToFolderId><m:ItemIds><t:ItemId Id="{item}"/></m:ItemIds></m:MoveItem>"#
                ),
            ),
            Change::Move(to) => (
                "MoveItem",
                format!(
                    r#"<m:MoveItem><m:ToFolderId><t:FolderId Id="{}"/></m:ToFolderId><m:ItemIds><t:ItemId Id="{item}"/></m:ItemIds></m:MoveItem>"#,
                    escape(to)
                ),
            ),
            change => {
                let (uri, field) = match change {
                    Change::Read(v) => ("message:IsRead", format!("<t:IsRead>{v}</t:IsRead>")),
                    Change::Star(v) => (
                        "item:Flag",
                        format!(
                            "<t:Flag><t:FlagStatus>{}</t:FlagStatus></t:Flag>",
                            if v { "Flagged" } else { "NotFlagged" }
                        ),
                    ),
                    _ => return Err(invalid()),
                };
                (
                    "UpdateItem",
                    format!(
                        r#"<m:UpdateItem MessageDisposition="SaveOnly" ConflictResolution="AlwaysOverwrite"><m:ItemChanges><t:ItemChange><t:ItemId Id="{item}"/><t:Updates><t:SetItemField><t:FieldURI FieldURI="{uri}"/><t:Message>{field}</t:Message></t:SetItemField></t:Updates></t:ItemChange></m:ItemChanges></m:UpdateItem>"#
                    ),
                )
            }
        };
        self.call(action, &body, |_| Ok(()))
    }
}
impl Outbox for ExchangeServer {
    fn send(&mut self, from: &str, draft: &Draft) -> Result<()> {
        let encoded = STANDARD.encode(draft.mime(from, true)?.formatted());
        let body = format!(
            r#"<m:CreateItem MessageDisposition="SendAndSaveCopy"><m:SavedItemFolderId><t:DistinguishedFolderId Id="sentitems"/></m:SavedItemFolderId><m:Items><t:Message><t:MimeContent>{encoded}</t:MimeContent></t:Message></m:Items></m:CreateItem>"#
        );
        self.call("CreateItem", &body, |_| Ok(()))
    }
}

impl ExchangeServer {
    fn calendar_events(
        &self,
        folder: Option<&str>,
        range: mail_core::calendar::DateRange,
    ) -> Result<Vec<mail_core::calendar::Appointment>> {
        use mail_core::calendar::*;
        let (start, end) = range.bounds()?;
        let parent = folder.map_or_else(
            || r#"<t:DistinguishedFolderId Id="calendar"/>"#.to_owned(),
            |id| format!(r#"<t:FolderId Id="{}"/>"#, escape(id)),
        );
        let request = format!(
            r#"<m:FindItem Traversal="Shallow"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:AdditionalProperties><t:FieldURI FieldURI="item:Subject"/><t:FieldURI FieldURI="calendar:Location"/><t:FieldURI FieldURI="calendar:Start"/><t:FieldURI FieldURI="calendar:End"/><t:FieldURI FieldURI="calendar:IsAllDayEvent"/></t:AdditionalProperties></m:ItemShape><m:CalendarView StartDate="{start}" EndDate="{end}"/><m:ParentFolderIds>{parent}</m:ParentFolderIds></m:FindItem>"#
        );
        let (rows, complete) = self.call("FindItem", &request, |root| {
            let results = first(root, "RootFolder")?;
            let rows = results
                .descendants()
                .filter(|n| n.has_tag_name((T, "CalendarItem")))
                .map(|n| {
                    Ok(Appointment {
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
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            Ok((
                rows,
                results.attribute("IncludesLastItemInRange") != Some("false"),
            ))
        })?;
        if complete {
            return Ok(rows);
        }
        let middle = range.start + (range.end - range.start) / 2;
        if middle == range.start {
            return Err(MailError::Invalid(
                "Exchange returned an incomplete calendar day.".into(),
            ));
        }
        let mut events = self.calendar_events(
            folder,
            DateRange {
                start: range.start,
                end: middle,
            },
        )?;
        let mut ids = events
            .iter()
            .map(|e| e.id.clone())
            .collect::<std::collections::HashSet<_>>();
        events.extend(
            self.calendar_events(
                folder,
                DateRange {
                    start: middle,
                    end: range.end,
                },
            )?
            .into_iter()
            .filter(|e| ids.insert(e.id.clone())),
        );
        Ok(events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mockito::{Matcher, Server};
    #[test]
    fn ews_should_escape_new_folder_names_and_return_the_folder_id() {
        let mut server = Server::new();
        let post = server.mock("POST", "/")
            .match_body(Matcher::Regex(r#"<m:CreateFolder>.*Id="msgfolderroot".*<t:DisplayName>A &amp; B</t:DisplayName>"#.into()))
            .with_body(format!(r#"<m:CreateFolderResponse xmlns:m="{M}" xmlns:t="{T}"><m:ResponseCode>NoError</m:ResponseCode><m:Folders><t:Folder><t:FolderId Id="123"/></t:Folder></m:Folders></m:CreateFolderResponse>"#))
            .create();
        let mut ews = ExchangeServer {
            endpoint: Url::parse(&server.url()).unwrap(),
            username: "user".into(),
            password: "fixture".into(),
        };
        assert_eq!(ews.create_folder("A & B").unwrap().id, "123");
        post.assert();
    }

    #[test]
    fn ews_should_parse_message_ids_flags_and_indexed_paging() {
        let mut server = Server::new();
        let reply = format!(
            r#"<m:FindItemResponse xmlns:m="{M}" xmlns:t="{T}"><m:ResponseCode>NoError</m:ResponseCode><m:RootFolder IncludesLastItemInRange="false" IndexedPagingOffset="40"><t:Items><t:Message><t:ItemId Id="m1"/><t:Subject>Notes</t:Subject><t:From><t:Mailbox><t:Name>Ada</t:Name></t:Mailbox></t:From><t:IsRead>true</t:IsRead><t:Flag><t:FlagStatus>Flagged</t:FlagStatus></t:Flag></t:Message></t:Items></m:RootFolder></m:FindItemResponse>"#
        );
        let post = server
            .mock("POST", "/")
            .match_body(Matcher::Regex(r#"<t:FolderId Id="a&amp;b"/>"#.into()))
            .with_body(reply)
            .create();
        let mut ews = ExchangeServer {
            endpoint: Url::parse(&server.url()).unwrap(),
            username: "user".into(),
            password: "fixture".into(),
        };
        let page = ews.list("a&b", "", None).unwrap();
        assert_eq!(page.next.as_deref(), Some("40"));
        assert_eq!(page.messages[0].from, "Ada");
        assert!(page.messages[0].read && page.messages[0].starred);
        post.assert();
    }
}
impl mail_core::calendar::CalendarSource for ExchangeServer {
    fn appointments(
        &self,
        range: mail_core::calendar::DateRange,
    ) -> Result<Vec<mail_core::calendar::Appointment>> {
        self.calendar_events(None, range)
    }

    fn agenda(
        &self,
        range: mail_core::calendar::DateRange,
    ) -> Result<mail_core::calendar::CalendarAgenda> {
        use mail_core::calendar::{CalendarAgenda, CalendarCollection};
        let mut agenda = CalendarAgenda::default();
        for (id, name) in self.folders_of_class("IPF.Appointment", "CalendarFolder")? {
            let events = self.calendar_events(Some(&id), range);
            agenda.add_collection(
                CalendarCollection {
                    id,
                    name,
                    color: None,
                    writable: false,
                    creatable: Some(false),
                },
                events,
            );
        }
        Ok(agenda)
    }
}

mod address_book;
mod invitations;
