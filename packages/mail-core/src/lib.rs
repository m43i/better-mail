//! Shared account model, mail operations and MIME handling for Better Mail clients.
mod contact_card;
pub use contact_card::{CardField, CardList, ContactCard, birthday};
mod folders;
pub use folders::FolderRole;
mod snippet;
pub use snippet::{message_snippet, mime_snippet};
mod inline_image;
pub use inline_image::InlineImage;
mod body;
pub use body::{
    BodyBlock, BodyKind, BodySpan, StructuredBody, designed_html, html_body, html_text,
    image_source, spacer_image,
};
pub mod search;
pub use search::MailSearch;
pub mod calendar;
pub mod invitations;
mod mailto;
pub use mailto::message_link;
mod mime;
pub use mime::{Attachment, Draft, Letter, ReplyMode, mime_has_attachment, summary_from_headers};
pub use uuid::Uuid;
mod signature;
pub use signature::DraftSignature;
mod draft_format;
pub use draft_format::{DraftSpan, InlineStyle, parse_web_address, web_address};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Clone, Debug, Error)]
pub enum MailError {
    #[error("{0}")]
    Invalid(String),
    #[error("{service}: {message}")]
    Service {
        service: &'static str,
        message: String,
    },
    #[error("Mailbox contents changed. Refresh and try again.")]
    StaleMailbox,
    #[error("Reconnect {0} to grant permission to edit its calendar.")]
    CalendarConsent(String),
    #[error("Reconnect this account to grant access to its address book.")]
    ContactConsent,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AddressBookContact {
    /// Opaque provider identity, scoped to the connected account.
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub card: ContactCard,
}

pub type Result<T> = std::result::Result<T, MailError>;

pub fn service<E: std::fmt::Display>(name: &'static str) -> impl FnOnce(E) -> MailError {
    move |error| MailError::Service {
        service: name,
        message: error.to_string(),
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub starttls: bool,
    /// Optional public certificate exported by the local Proton Mail Bridge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge_certificate: Option<String>,
}
impl Endpoint {
    pub fn validate(&self) -> Result<()> {
        if self.bridge_certificate.is_some() && self.host != "127.0.0.1" {
            return Err(MailError::Invalid(
                "Bridge certificates require a loopback endpoint.".into(),
            ));
        }
        if self.port == 0
            || self.host.is_empty()
            || self.host.contains(['/', '@'])
            || self.host.chars().any(char::is_whitespace)
        {
            return Err(MailError::Invalid(
                "Enter a server hostname and a port from 1 to 65535.".into(),
            ));
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum Provider {
    Imap {
        incoming: Endpoint,
        outgoing: Endpoint,
        username: String,
        smtp_username: String,
    },
    Gmail,
    Exchange,
    ExchangeServer {
        endpoint: String,
        username: String,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: Uuid,
    pub email: String,
    pub provider: Provider,
}

impl Account {
    pub fn new(email: &str, provider: Provider) -> Result<Self> {
        let email = email
            .trim()
            .parse::<lettre::Address>()
            .map_err(service("Email address"))?
            .to_string();
        if let Provider::Imap {
            incoming,
            outgoing,
            username,
            smtp_username,
        } = &provider
        {
            incoming.validate()?;
            outgoing.validate()?;
            if username.trim().is_empty() || smtp_username.trim().is_empty() {
                return Err(MailError::Invalid("Enter a login name.".into()));
            }
        }
        Ok(Self {
            id: Uuid::new_v4(),
            email,
            provider,
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Folder {
    #[serde(default)]
    pub role: FolderRole,
    pub id: String,
    pub name: String,
    pub inbox: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Summary {
    #[serde(default)]
    pub internet_id: Option<String>,
    #[serde(default)]
    pub thread_keys: Vec<String>,
    pub id: String,
    pub subject: String,
    #[serde(default)]
    pub snippet: String,
    pub from: String,
    #[serde(default)]
    pub to: String,
    #[serde(default)]
    pub has_attachments: Option<bool>,
    pub date: String,
    /// Server receipt time in Unix milliseconds, when supplied separately from the Date header.
    #[serde(default)]
    pub received_at_ms: Option<i64>,
    pub read: bool,
    pub starred: bool,
}
impl Summary {
    pub fn timestamp_ms(&self) -> Option<i64> {
        self.received_at_ms.or_else(|| {
            chrono::DateTime::parse_from_rfc3339(&self.date)
                .or_else(|_| chrono::DateTime::parse_from_rfc2822(&self.date))
                .ok()
                .map(|d| d.timestamp_millis())
        })
    }
}

/// Merge loaded inbox pages from all accounts. Remote IDs are scoped to their account.
pub fn inbox_timeline<'a>(
    accounts: impl IntoIterator<Item = (&'a Account, &'a Page)>,
) -> Vec<(&'a Account, &'a Summary, Option<i64>)> {
    let mut rows: Vec<_> = accounts
        .into_iter()
        .flat_map(|(account, page)| {
            page.messages
                .iter()
                .map(move |message| (account, message, message.timestamp_ms()))
        })
        .collect();
    rows.sort_unstable_by(|(a, m, t), (b, n, u)| {
        u.cmp(t)
            .then_with(|| a.id.cmp(&b.id))
            .then_with(|| m.id.cmp(&n.id))
    });
    rows
}
#[derive(Default, Serialize, Deserialize)]
pub struct Page {
    pub messages: Vec<Summary>,
    pub next: Option<String>,
}
pub const PAGE_SIZE: usize = 40;

#[derive(Clone, Copy)]
pub enum Change<'a> {
    Read(bool),
    Star(bool),
    Move(&'a str),
    Archive,
    Trash,
    Permanent,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpecialFolder {
    Sent,
    Drafts,
}
impl SpecialFolder {
    pub fn exchange_name(self) -> &'static str {
        match self {
            Self::Sent => "sentitems",
            Self::Drafts => "drafts",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RemoteDraft {
    pub message: String,
    pub handle: String,
}
/// A mailbox is bound to one authenticated account. Message IDs belong to the folder that returned them.
pub trait Mailbox {
    fn special_folder(&mut self, role: SpecialFolder) -> Result<String>;
    /// Resolve a current draft message to the handle used to retire its provider copy.
    fn draft_handle(&mut self, folder: &str, message: &str) -> Result<String>;
    fn create_draft(&mut self, folder: &str, mime: &[u8]) -> Result<RemoteDraft>;
    fn discard_draft(&mut self, folder: &str, draft: &RemoteDraft) -> Result<()>;
    /// Create a folder in this account and return its provider-assigned identity.
    fn create_folder(&mut self, name: &str) -> Result<Folder>;
    fn folders(&mut self) -> Result<Vec<Folder>>;
    fn list(&mut self, folder: &str, query: &str, cursor: Option<&str>) -> Result<Page>;
    /// A plain listing that may reuse summaries the caller already stores. A provider that can
    /// ask for flags alone returns `known(id)` with its current read and starred state and
    /// downloads headers only for unknown messages.
    fn list_known(
        &mut self,
        folder: &str,
        cursor: Option<&str>,
        _known: &dyn Fn(&str) -> Option<Summary>,
    ) -> Result<Page> {
        self.list(folder, "", cursor)
    }
    /// One page of the offline import. Its cursor is private to this operation.
    fn history_page(
        &mut self,
        folder: &str,
        cursor: Option<&str>,
        _previous_head: Option<&str>,
    ) -> Result<Page> {
        self.list(folder, "", cursor)
    }
    /// One server page. Implementations may narrow candidates on the server and verify fields locally.
    fn search(&mut self, folder: &str, search: &MailSearch, cursor: Option<&str>) -> Result<Page> {
        let mut page = self.list(folder, &search.text, cursor)?;
        page.messages.retain(|m| search.matches_headers(m, ""));
        Ok(page)
    }
    fn read(&mut self, folder: &str, id: &str) -> Result<Letter>;
    fn change(&mut self, folder: &str, id: &str, change: Change<'_>) -> Result<()>;
}
pub trait Outbox {
    fn send(&mut self, from: &str, draft: &Draft) -> Result<()>;
}

#[cfg(test)]
mod tests;
