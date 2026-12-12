//! Exchange Online mail through Microsoft Graph v1.0.
mod address_book;
mod calendar;
mod ews;
use base64::{Engine as _, engine::general_purpose::STANDARD};
pub use ews::ExchangeServer;
use mail_core::{
    Change, Draft, Folder, Letter, Mailbox, Outbox, PAGE_SIZE, Page, Result, Summary, service,
};
use mail_http::{Api, execute};
use reqwest::{Method, blocking::RequestBuilder};
use serde::Deserialize;
use serde_json::json;
use std::collections::{HashSet, VecDeque};

pub struct Exchange(Api);
#[derive(Deserialize)]
struct Collection<T> {
    value: Vec<T>,
    #[serde(rename = "@odata.nextLink")]
    next: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    mail: Option<String>,
    user_principal_name: String,
}
#[derive(Deserialize)]
struct Id {
    id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphFolder {
    id: String,
    display_name: String,
    child_folder_count: u32,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sender {
    email_address: Address,
}
#[derive(Deserialize)]
struct Address {
    address: String,
    name: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Flag {
    flag_status: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Message {
    body_preview: Option<String>,
    internet_message_id: Option<String>,
    conversation_id: Option<String>,
    id: String,
    subject: Option<String>,
    from: Option<Sender>,
    #[serde(default)]
    to_recipients: Vec<Sender>,
    has_attachments: Option<bool>,
    received_date_time: String,
    is_read: bool,
    flag: Option<Flag>,
}
impl Exchange {
    fn collection<T: serde::de::DeserializeOwned>(
        &self,
        mut request: RequestBuilder,
        action: &'static str,
        prefer: Option<&str>,
    ) -> Result<Vec<T>> {
        let mut items = Vec::new();
        loop {
            if let Some(prefer) = prefer {
                request = request.header("Prefer", prefer);
            }
            let page: Collection<T> = execute(request)?.json().map_err(service(action))?;
            items.extend(page.value);
            match page.next {
                Some(next) => request = self.0.next(&next)?,
                None => return Ok(items),
            }
        }
    }

    pub fn new(token: String) -> Result<Self> {
        Ok(Self(Api::new(
            "https://graph.microsoft.com/v1.0/me/",
            token,
        )?))
    }
    pub fn email(&self) -> Result<String> {
        let p: Identity = execute(
            self.0
                .request(Method::GET, &[])?
                .query(&[("$select", "mail,userPrincipalName")]),
        )?
        .json()
        .map_err(service("Exchange profile"))?;
        Ok(p.mail.unwrap_or(p.user_principal_name))
    }
    fn folder_page(&self, r: RequestBuilder) -> Result<Collection<GraphFolder>> {
        execute(r)?.json().map_err(service("Exchange folders"))
    }
}
fn sender_text(sender: Sender) -> String {
    let a = sender.email_address;
    match a.name {
        Some(name) if !name.is_empty() => format!("{name} <{}>", a.address),
        _ => a.address,
    }
}
impl Exchange {
    fn page(&self, folder: &str, query: &str, filter: &str, cursor: Option<&str>) -> Result<Page> {
        let req = if let Some(cursor) = cursor {
            self.0.next(cursor)?
        } else {
            let req = self
                .0
                .request(Method::GET, &["mailFolders", folder, "messages"])?
                .query(&[("$top", PAGE_SIZE)])
                .query(&[(
                    "$select",
                    "id,subject,bodyPreview,from,toRecipients,hasAttachments,receivedDateTime,isRead,flag,internetMessageId,conversationId",
                )]);
            if !filter.is_empty() {
                req.query(&[("$filter", filter)])
            } else if query.is_empty() {
                req.query(&[("$orderby", "receivedDateTime desc")])
            } else {
                req.query(&[("$search", json!(query).to_string())])
            }
        };
        let page: Collection<Message> =
            execute(req)?.json().map_err(service("Exchange messages"))?;
        Ok(Page {
            next: page.next,
            messages: page
                .value
                .into_iter()
                .map(|m| Summary {
                    internet_id: m
                        .internet_message_id
                        .map(|v| v.trim_matches(['<', '>']).to_owned()),
                    thread_keys: m
                        .conversation_id
                        .into_iter()
                        .map(|v| format!("native:{v}"))
                        .collect(),
                    id: m.id,
                    snippet: mail_core::message_snippet(
                        m.body_preview.as_deref().unwrap_or_default(),
                    ),
                    subject: m.subject.unwrap_or_default(),
                    from: m.from.map(sender_text).unwrap_or_default(),
                    to: m
                        .to_recipients
                        .into_iter()
                        .map(sender_text)
                        .collect::<Vec<_>>()
                        .join(", "),
                    has_attachments: m.has_attachments,
                    date: m.received_date_time,
                    received_at_ms: None,
                    read: m.is_read,
                    starred: m.flag.is_some_and(|f| f.flag_status == "flagged"),
                })
                .collect(),
        })
    }
}
const SYSTEM_FOLDERS: &[(&str, mail_core::FolderRole)] = {
    use mail_core::FolderRole::*;
    &[
        ("inbox", Inbox),
        ("sentitems", Sent),
        ("drafts", Drafts),
        ("deleteditems", Trash),
        ("junkemail", Spam),
        ("outbox", Outbox),
    ]
};

impl Exchange {
    fn folder_roles(&self) -> Result<std::collections::HashMap<String, mail_core::FolderRole>> {
        let roles = SYSTEM_FOLDERS
            .iter()
            .copied()
            .chain([("archive", mail_core::FolderRole::Archive)]);
        let requests: Vec<_> = roles.clone().map(|(name,_)| json!({"id":name,"method":"GET","url":format!("/me/mailFolders/{name}?$select=id")})).collect();
        #[derive(Deserialize)]
        struct Batch {
            responses: Vec<Part>,
        }
        #[derive(Deserialize)]
        struct Part {
            id: String,
            status: u16,
            body: serde_json::Value,
        }
        let batch: Batch = execute(self.0.graph_batch()?.json(&json!({"requests":requests})))?
            .json()
            .map_err(service("Exchange folder roles"))?;
        let mut result = std::collections::HashMap::new();
        for part in batch.responses {
            if part.status == 200
                && let Some(id) = part.body["id"].as_str()
                && let Some((_, role)) = roles.clone().find(|(name, _)| *name == part.id)
            {
                result.insert(id.to_owned(), role);
            }
        }
        if !result.values().any(|r| *r == mail_core::FolderRole::Inbox) {
            return Err(mail_core::MailError::Invalid(
                "Exchange did not return its inbox folder.".into(),
            ));
        }
        Ok(result)
    }
}
impl Mailbox for Exchange {
    fn special_folder(&mut self, role: mail_core::SpecialFolder) -> Result<String> {
        let folder: Id = execute(
            self.0
                .request(Method::GET, &["mailFolders", role.exchange_name()])?
                .query(&[("$select", "id")]),
        )?
        .json()
        .map_err(service("Exchange folder"))?;
        Ok(folder.id)
    }
    fn draft_handle(&mut self, folder: &str, message: &str) -> Result<String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct DraftState {
            is_draft: bool,
        }
        let state: DraftState = execute(
            self.0
                .request(Method::GET, &["mailFolders", folder, "messages", message])?
                .query(&[("$select", "isDraft")]),
        )?
        .json()
        .map_err(service("Exchange draft"))?;
        if state.is_draft {
            Ok(message.into())
        } else {
            Err(mail_core::MailError::StaleMailbox)
        }
    }
    fn create_draft(&mut self, folder: &str, mime: &[u8]) -> Result<mail_core::RemoteDraft> {
        let default = self.special_folder(mail_core::SpecialFolder::Drafts)?;
        let mut draft: Id = execute(
            self.0
                .request(Method::POST, &["messages"])?
                .header("Content-Type", "text/plain")
                .body(STANDARD.encode(mime)),
        )?
        .json()
        .map_err(service("Exchange draft"))?;
        if folder != default {
            let moved = execute(
                self.0
                    .request(Method::POST, &["messages", &draft.id, "move"])?
                    .json(&json!({"destinationId":folder})),
            );
            match moved {
                Ok(response) => draft = response.json().map_err(service("Moved Exchange draft"))?,
                Err(error) => {
                    execute(self.0.request(Method::DELETE, &["messages", &draft.id])?)?;
                    return Err(error);
                }
            }
        }
        Ok(mail_core::RemoteDraft {
            message: draft.id.clone(),
            handle: draft.id,
        })
    }
    fn discard_draft(&mut self, folder: &str, draft: &mail_core::RemoteDraft) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Current {
            is_draft: bool,
        }
        let resource = ["mailFolders", folder, "messages", &draft.handle];
        let Some(response) = mail_http::execute_optional(
            self.0
                .request(Method::GET, &resource)?
                .query(&[("$select", "isDraft")]),
        )?
        else {
            return Ok(());
        };
        if response
            .json::<Current>()
            .map_err(service("Exchange draft"))?
            .is_draft
        {
            mail_http::execute_optional(self.0.request(Method::DELETE, &resource)?)?;
        }
        Ok(())
    }
    fn create_folder(&mut self, name: &str) -> Result<Folder> {
        let folder: GraphFolder = execute(
            self.0
                .request(Method::POST, &["mailFolders"])?
                .json(&json!({"displayName": name})),
        )?
        .json()
        .map_err(service("Exchange folder"))?;
        Ok(Folder::custom(folder.id, folder.display_name))
    }
    fn folders(&mut self) -> Result<Vec<Folder>> {
        let roles = self.folder_roles()?;
        let mut pending = VecDeque::from([(
            String::new(),
            self.0.request(Method::GET, &["mailFolders"])?,
        )]);
        let mut seen = HashSet::new();
        let mut result = vec![];
        while let Some((parent, req)) = pending.pop_front() {
            let page = self.folder_page(req)?;
            for folder in page.value {
                if !seen.insert(folder.id.clone()) {
                    continue;
                }
                let name = if parent.is_empty() {
                    folder.display_name
                } else {
                    format!("{parent} / {}", folder.display_name)
                };
                if folder.child_folder_count > 0 {
                    pending.push_back((
                        name.clone(),
                        self.0
                            .request(Method::GET, &["mailFolders", &folder.id, "childFolders"])?,
                    ));
                }
                let role = roles
                    .get(&folder.id)
                    .copied()
                    .unwrap_or(mail_core::FolderRole::Custom);
                result.push(Folder {
                    role,
                    inbox: role == mail_core::FolderRole::Inbox,
                    id: folder.id,
                    name,
                });
            }
            if let Some(next) = page.next {
                pending.push_back((parent, self.0.next(&next)?));
            }
        }
        Ok(result)
    }
    fn list(&mut self, folder: &str, query: &str, cursor: Option<&str>) -> Result<Page> {
        self.page(folder, query, "", cursor)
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
        for (field, v) in [
            ("from", &search.from),
            ("to", &search.to),
            ("subject", &search.subject),
        ] {
            if !v.is_empty() {
                terms.push(format!("{field}:{}", json!(v)));
            }
        }
        let mut filters = Vec::new();
        if terms.is_empty() {
            for (bound, op) in [(search.after, "ge"), (search.before, "lt")] {
                if let Some(day) = bound {
                    let midnight = mail_core::calendar::local_day_start(day)?.to_rfc3339();
                    filters.push(format!("receivedDateTime {op} {midnight}"));
                }
            }
            if search.unread {
                filters.push("isRead eq false".into());
            }
            if search.starred {
                filters.push("flag/flagStatus eq 'flagged'".into());
            }
            if search.attachments {
                filters.push("hasAttachments eq true".into());
            }
        }
        let mut page = self.page(folder, &terms.join(" AND "), &filters.join(" and "), cursor)?;
        page.messages.retain(|m| search.matches_headers(m, ""));
        Ok(page)
    }
    fn read(&mut self, _: &str, id: &str) -> Result<Letter> {
        let bytes = execute(self.0.request(Method::GET, &["messages", id, "$value"])?)?
            .bytes()
            .map_err(service("Exchange MIME"))?;
        Letter::parse(&bytes)
    }
    fn change(&mut self, _: &str, id: &str, change: Change<'_>) -> Result<()> {
        let req = match change {
            Change::Read(v) => self
                .0
                .request(Method::PATCH, &["messages", id])?
                .json(&json!({"isRead":v})),
            Change::Star(v) => self
                .0
                .request(Method::PATCH, &["messages", id])?
                .json(&json!({"flag":{"flagStatus":if v {"flagged"}else{"notFlagged"}}})),
            Change::Move(to) => self
                .0
                .request(Method::POST, &["messages", id, "move"])?
                .json(&json!({"destinationId":to})),
            Change::Archive => self
                .0
                .request(Method::POST, &["messages", id, "move"])?
                .json(&json!({"destinationId":"archive"})),
            Change::Permanent => self
                .0
                .request(Method::POST, &["messages", id, "permanentDelete"])?,
            Change::Trash => self
                .0
                .request(Method::POST, &["messages", id, "move"])?
                .json(&json!({"destinationId":"deleteditems"})),
        };
        execute(req)?;
        Ok(())
    }
}
impl Outbox for Exchange {
    fn send(&mut self, from: &str, draft: &Draft) -> Result<()> {
        execute(
            self.0
                .request(Method::POST, &["sendMail"])?
                .header("Content-Type", "text/plain")
                .body(STANDARD.encode(draft.mime(from, true)?.formatted())),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
