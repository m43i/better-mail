//! Gmail labels and messages through the Gmail v1 API.
mod address_book;
pub use address_book::address_book_contacts;
mod calendar;
use base64::{
    Engine as _,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
pub use calendar::GoogleCalendar;
use mail_core::{
    Change, Draft, Folder, Letter, Mailbox, Outbox, PAGE_SIZE, Page, Result, Summary, service,
};
use mail_http::{Api, execute};
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

pub struct Gmail(Api);
const ALL_MAIL: &str = "@all-mail";
#[derive(Deserialize)]
struct Identity {
    #[serde(rename = "emailAddress")]
    email: String,
}
#[derive(Deserialize)]
struct Id {
    id: String,
}
#[derive(Deserialize)]
struct Label {
    id: String,
    name: String,
}
#[derive(Deserialize)]
struct Labels {
    labels: Vec<Label>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct List {
    #[serde(default)]
    messages: Vec<Id>,
    next_page_token: Option<String>,
}
#[derive(Deserialize)]
struct Header {
    name: String,
    value: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    #[serde(default)]
    mime_type: String,
    #[serde(default)]
    filename: String,
    #[serde(default)]
    parts: Vec<Payload>,
    #[serde(default)]
    headers: Vec<Header>,
}
impl Payload {
    fn has_attachment(&self) -> Option<bool> {
        let disposition = self
            .headers
            .iter()
            .find(|h| h.name.eq_ignore_ascii_case("Content-Disposition"))
            .map(|h| h.value.split(';').next().unwrap_or("").trim());
        if disposition.is_some_and(|d| d.eq_ignore_ascii_case("attachment"))
            || (!self.filename.is_empty()
                && !disposition.is_some_and(|d| d.eq_ignore_ascii_case("inline")))
        {
            return Some(true);
        }
        let mut complete = !(self.mime_type.starts_with("multipart/") && self.parts.is_empty());
        for p in &self.parts {
            match p.has_attachment() {
                Some(true) => return Some(true),
                None => complete = false,
                _ => {}
            }
        }
        complete.then_some(false)
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    #[serde(default)]
    snippet: String,
    id: String,
    internal_date: Option<String>,
    thread_id: Option<String>,
    #[serde(default)]
    label_ids: Vec<String>,
    payload: Payload,
}
#[derive(Deserialize)]
struct Raw {
    raw: String,
}
impl Gmail {
    pub fn new(token: String) -> Result<Self> {
        Ok(Self(Api::new(
            "https://gmail.googleapis.com/gmail/v1/users/me/",
            token,
        )?))
    }
    pub fn email(&self) -> Result<String> {
        Ok(execute(self.0.request(Method::GET, &["profile"])?)?
            .json::<Identity>()
            .map_err(service("Gmail profile"))?
            .email)
    }
    fn summary(&self, id: &str) -> Result<Summary> {
        // A partial response contains the MIME structure and headers, never body.data or raw content.
        static FIELDS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
            let part = "mimeType,filename,headers(name,value)";
            let mut shape = part.to_owned();
            for _ in 0..8 {
                shape = format!("{part},parts({shape})");
            }
            format!("id,labelIds,threadId,internalDate,snippet,payload({shape})")
        });
        let req = self
            .0
            .request(Method::GET, &["messages", id])?
            .query(&[("format", "full"), ("fields", FIELDS.as_str())]);
        let m: Metadata = execute(req)?.json().map_err(service("Gmail headers"))?;
        let header = |key: &str| {
            m.payload
                .headers
                .iter()
                .find(|h| h.name.eq_ignore_ascii_case(key))
                .map(|h| h.value.clone())
                .unwrap_or_default()
        };
        Ok(Summary {
            internet_id: Some(header("Message-ID"))
                .filter(|v| !v.is_empty())
                .map(|v| v.trim_matches(['<', '>']).to_owned()),
            thread_keys: m
                .thread_id
                .into_iter()
                .map(|t| format!("native:{t}"))
                .collect(),
            id: m.id,
            subject: header("Subject"),
            from: header("From"),
            snippet: mail_core::message_snippet(
                &quick_xml::escape::unescape(&m.snippet)
                    .unwrap_or_else(|_| m.snippet.as_str().into()),
            ),
            to: header("To"),
            has_attachments: m.payload.has_attachment(),
            date: header("Date"),
            received_at_ms: m.internal_date.as_deref().and_then(|v| v.parse().ok()),
            read: !m.label_ids.iter().any(|l| l == "UNREAD"),
            starred: m.label_ids.iter().any(|l| l == "STARRED"),
        })
    }
}
impl Mailbox for Gmail {
    fn special_folder(&mut self, role: mail_core::SpecialFolder) -> Result<String> {
        Ok(match role {
            mail_core::SpecialFolder::Sent => "SENT",
            mail_core::SpecialFolder::Drafts => "DRAFT",
        }
        .into())
    }
    fn draft_handle(&mut self, folder: &str, message: &str) -> Result<String> {
        if folder != "DRAFT" {
            return Err(mail_core::MailError::StaleMailbox);
        }
        #[derive(Deserialize)]
        struct DraftId {
            id: String,
            message: Id,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct DraftPage {
            #[serde(default)]
            drafts: Vec<DraftId>,
            next_page_token: Option<String>,
        }
        let mut token = None;
        loop {
            let mut req = self.0.request(Method::GET, &["drafts"])?.query(&[
                ("maxResults", "500"),
                ("fields", "nextPageToken,drafts(id,message/id)"),
            ]);
            if let Some(t) = &token {
                req = req.query(&[("pageToken", t)]);
            }
            let page: DraftPage = execute(req)?.json().map_err(service("Gmail drafts"))?;
            if let Some(d) = page.drafts.into_iter().find(|d| d.message.id == message) {
                return Ok(d.id);
            }
            if page.next_page_token.is_none() || page.next_page_token == token {
                return Err(mail_core::MailError::StaleMailbox);
            }
            token = page.next_page_token;
        }
    }
    fn create_draft(&mut self, folder: &str, mime: &[u8]) -> Result<mail_core::RemoteDraft> {
        if folder != "DRAFT" {
            return Err(mail_core::MailError::Invalid(
                "Gmail stores drafts in Drafts.".into(),
            ));
        }
        #[derive(Deserialize)]
        struct MessageId {
            id: String,
        }
        #[derive(Deserialize)]
        struct Saved {
            id: String,
            message: MessageId,
        }
        let saved: Saved = execute(
            self.0
                .request(Method::POST, &["drafts"])?
                .json(&json!({"message":{"raw":URL_SAFE_NO_PAD.encode(mime)}})),
        )?
        .json()
        .map_err(service("Gmail draft"))?;
        Ok(mail_core::RemoteDraft {
            message: saved.message.id,
            handle: saved.id,
        })
    }
    fn discard_draft(&mut self, _: &str, draft: &mail_core::RemoteDraft) -> Result<()> {
        #[derive(Deserialize)]
        struct Current {
            message: Id,
        }
        let Some(response) = mail_http::execute_optional(
            self.0
                .request(Method::GET, &["drafts", &draft.handle])?
                .query(&[("fields", "message/id")]),
        )?
        else {
            return Ok(());
        };
        let current: Current = response.json().map_err(service("Gmail draft"))?;
        if current.message.id == draft.message {
            mail_http::execute_optional(
                self.0.request(Method::DELETE, &["drafts", &draft.handle])?,
            )?;
        }
        Ok(())
    }
    fn create_folder(&mut self, name: &str) -> Result<Folder> {
        let label: Label = execute(
            self.0
                .request(Method::POST, &["labels"])?
                .json(&json!({"name": name})),
        )?
        .json()
        .map_err(service("Gmail label"))?;
        Ok(Folder::custom(label.id, label.name))
    }
    fn folders(&mut self) -> Result<Vec<Folder>> {
        use mail_core::FolderRole::*;
        let labels: Labels = execute(self.0.request(Method::GET, &["labels"])?)?
            .json()
            .map_err(service("Gmail labels"))?;
        let mut folders: Vec<_> = labels
            .labels
            .into_iter()
            .map(|l| Folder {
                role: match l.id.as_str() {
                    "INBOX" => Inbox,
                    "SENT" => Sent,
                    "DRAFT" => Drafts,
                    "TRASH" => Trash,
                    "SPAM" => Spam,
                    "STARRED" => Starred,
                    "IMPORTANT" => Important,
                    "UNREAD" => Unread,
                    _ => Custom,
                },
                inbox: l.id == "INBOX",
                id: l.id,
                name: l.name,
            })
            .collect();
        folders.push(Folder {
            role: AllMail,
            id: ALL_MAIL.into(),
            name: "All mail".into(),
            inbox: false,
        });
        Ok(folders)
    }
    fn list(&mut self, folder: &str, query: &str, cursor: Option<&str>) -> Result<Page> {
        let mut req = self
            .0
            .request(Method::GET, &["messages"])?
            .query(&[("q", query)])
            .query(&[("maxResults", PAGE_SIZE)]);
        if folder != ALL_MAIL {
            req = req.query(&[("labelIds", folder), ("includeSpamTrash", "true")]);
        }
        if let Some(cursor) = cursor {
            req = req.query(&[("pageToken", cursor)]);
        }
        let page: List = execute(req)?.json().map_err(service("Gmail messages"))?;
        // Gmail lists IDs only. Limit simultaneous metadata requests and preserve the server's order.
        let gmail = &*self;
        let mut messages = Vec::with_capacity(page.messages.len());
        for group in page.messages.chunks(6) {
            std::thread::scope(|scope| -> Result<()> {
                let requests: Vec<_> = group
                    .iter()
                    .map(|m| scope.spawn(move || gmail.summary(&m.id)))
                    .collect();
                for request in requests {
                    messages.push(
                        request
                            .join()
                            .map_err(|_| service("Gmail headers")("Request worker stopped."))??,
                    );
                }
                Ok(())
            })?;
        }
        Ok(Page {
            messages,
            next: page.next_page_token,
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
        if search.unread {
            terms.push("is:unread".into());
        }
        if search.starred {
            terms.push("is:starred".into());
        }
        if search.attachments {
            terms.push("has:attachment".into());
        }
        if let Some(d) = search.after.and_then(|d| d.pred_opt()) {
            terms.push(format!("after:{}", d.format("%Y/%m/%d")));
        }
        if let Some(d) = search.before.and_then(|d| d.succ_opt()) {
            terms.push(format!("before:{}", d.format("%Y/%m/%d")));
        }
        let mut page = self.list(folder, &terms.join(" "), cursor)?;
        if search.attachments {
            for m in &mut page.messages {
                m.has_attachments.get_or_insert(true);
            }
        }
        page.messages.retain(|m| search.matches_headers(m, ""));
        Ok(page)
    }
    fn read(&mut self, _: &str, id: &str) -> Result<Letter> {
        let m: Raw = execute(
            self.0
                .request(Method::GET, &["messages", id])?
                .query(&[("format", "raw")]),
        )?
        .json()
        .map_err(service("Gmail message"))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(&m.raw)
            .or_else(|_| URL_SAFE.decode(&m.raw))
            .map_err(service("Gmail MIME"))?;
        Letter::parse(&bytes)
    }
    fn change(&mut self, folder: &str, id: &str, change: Change<'_>) -> Result<()> {
        let (add, remove) = match change {
            Change::Read(v) => {
                if v {
                    (None, Some("UNREAD"))
                } else {
                    (Some("UNREAD"), None)
                }
            }
            Change::Star(v) => {
                if v {
                    (Some("STARRED"), None)
                } else {
                    (None, Some("STARRED"))
                }
            }
            Change::Move(to) if folder == to => return Ok(()),
            Change::Archive => (None, Some("INBOX")),
            Change::Move(ALL_MAIL) => (None, Some("INBOX")),
            Change::Move(to) => (
                Some(to),
                (!matches!(folder, ALL_MAIL | "SENT" | "DRAFT")).then_some(folder),
            ),
            Change::Permanent => {
                execute(self.0.request(Method::DELETE, &["messages", id])?)?;
                return Ok(());
            }
            Change::Trash => {
                execute(self.0.request(Method::POST, &["messages", id, "trash"])?)?;
                return Ok(());
            }
        };
        let body = json!({"addLabelIds":add.into_iter().collect::<Vec<_>>(),"removeLabelIds":remove.into_iter().collect::<Vec<_>>()});
        execute(
            self.0
                .request(Method::POST, &["messages", id, "modify"])?
                .json(&body),
        )?;
        Ok(())
    }
}
impl Outbox for Gmail {
    fn send(&mut self, from: &str, draft: &Draft) -> Result<()> {
        execute(
            self.0
                .request(Method::POST, &["messages", "send"])?
                .json(&json!({"raw":URL_SAFE_NO_PAD.encode(draft.mime(from,true)?.formatted())})),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
