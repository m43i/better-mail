use crate::{MailError, Result, Summary, service};
use lettre::Message;
use lettre::message::{
    Attachment as MimeAttachment, Mailboxes, MultiPart, SinglePart, header::ContentType,
};
use mail_parser::{Address, MessageParser, MimeHeaders};

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Attachment {
    pub name: String,
    pub bytes: Vec<u8>,
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Draft {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<crate::DraftSignature>,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub formatting: Vec<crate::DraftSpan>,
    pub reply_id: Option<String>,
    pub attachments: Vec<Attachment>,
}
impl Draft {
    /// Prepare a transient submission copy addressed to the sender as well. Leave saved drafts
    /// and explicitly addressed copies alone. An empty recipient list still fails MIME validation.
    pub fn with_bcc_to_sender(&self, sender: &str) -> Result<std::borrow::Cow<'_, Self>> {
        let own = sender.parse::<lettre::Address>().map_err(service("From"))?;
        let mut has_recipient = false;
        for addresses in [&self.to, &self.cc, &self.bcc] {
            if addresses.trim().is_empty() {
                continue;
            }
            for recipient in addresses
                .parse::<Mailboxes>()
                .map_err(service("Recipient"))?
            {
                let address: &str = recipient.email.as_ref();
                if address.eq_ignore_ascii_case(own.as_ref()) {
                    return Ok(std::borrow::Cow::Borrowed(self));
                }
                has_recipient = true;
            }
        }
        if !has_recipient {
            return Ok(std::borrow::Cow::Borrowed(self));
        }
        let mut outgoing = self.clone();
        let bcc = self.bcc.trim();
        outgoing.bcc = if bcc.is_empty() {
            own.to_string()
        } else {
            format!("{bcc}, {own}")
        };
        Ok(std::borrow::Cow::Owned(outgoing))
    }

    /// API submission needs the Bcc header for envelope routing. SMTP uses the separate envelope.
    pub fn mime(&self, from: &str, include_bcc: bool) -> Result<Message> {
        self.build_mime(from, include_bcc, false)
    }
    pub fn draft_mime(&self, from: &str) -> Result<Message> {
        self.build_mime(from, true, true)
    }
    fn build_mime(&self, from: &str, include_bcc: bool, draft: bool) -> Result<Message> {
        let mut builder = Message::builder()
            .from(from.parse().map_err(service("From"))?)
            .subject(&self.subject)
            .message_id(None);
        if draft {
            // Editable messages may have no recipients. The envelope is never serialized.
            builder = builder.envelope(
                lettre::address::Envelope::new(None, vec![from.parse().map_err(service("From"))?])
                    .map_err(service("Draft envelope"))?,
            );
        }
        if include_bcc {
            builder = builder.keep_bcc();
        }
        for (index, list) in [&self.to, &self.cc, &self.bcc].into_iter().enumerate() {
            if list.trim().is_empty() {
                continue;
            }
            for address in list.parse::<Mailboxes>().map_err(service("Recipient"))? {
                builder = match index {
                    0 => builder.to(address),
                    1 => builder.cc(address),
                    _ => builder.bcc(address),
                };
            }
        }
        if let Some(id) = &self.reply_id {
            builder = builder
                .in_reply_to(format!("<{id}>"))
                .references(format!("<{id}>"));
        }
        let rich = crate::draft_format::alternatives(&self.body, &self.formatting)
            .map(|(plain, html)| MultiPart::alternative_plain_html(plain, html));
        if self.attachments.is_empty() {
            return match rich {
                Some(parts) => builder.multipart(parts),
                None => builder.singlepart(SinglePart::plain(self.body.clone())),
            }
            .map_err(service("Compose"));
        }
        let mut mixed = match rich {
            Some(parts) => MultiPart::mixed().multipart(parts),
            None => MultiPart::mixed().singlepart(SinglePart::plain(self.body.clone())),
        };
        for item in &self.attachments {
            mixed = mixed.singlepart(MimeAttachment::new(item.name.clone()).body(
                item.bytes.clone(),
                ContentType::parse("application/octet-stream").map_err(service("Attachment"))?,
            ));
        }
        builder.multipart(mixed).map_err(service("Compose"))
    }
}
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Letter {
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    pub reply_to: String,
    pub message_id: Option<String>,
    pub date: String,
    /// Original decoded HTML alternative. The reader interprets only supported presentation markup.
    #[serde(default)]
    pub html: Option<String>,
    /// The structured reader version that fully represents this HTML. Old cache entries
    /// and letters that require CSS layout have no such guarantee.
    #[serde(default)]
    pub themed_html_version: u8,
    pub body: String,
    #[serde(default)]
    pub spans: Vec<crate::BodySpan>,
    #[serde(default)]
    pub blocks: Vec<crate::BodyBlock>,
    #[serde(default)]
    pub inline_images: Vec<crate::InlineImage>,
    pub attachments: Vec<Attachment>,
}
fn addresses(value: Option<&Address<'_>>) -> String {
    value
        .into_iter()
        .flat_map(|group| group.iter())
        .filter_map(|a| {
            a.address.as_deref().map(|email| {
                if let Ok(addr) = email.parse::<lettre::Address>() {
                    lettre::message::Mailbox::new(a.name.as_deref().map(String::from), addr)
                        .to_string()
                } else {
                    email.to_owned()
                }
            })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Inspect the MIME parts without rendering the message or copying attachments into a Letter.
pub fn mime_has_attachment(raw: &[u8]) -> Result<bool> {
    MessageParser::default()
        .parse(raw)
        .map(|message| {
            message
                .attachments()
                .any(|part| !part.content_disposition().is_some_and(|d| d.is_inline()))
        })
        .ok_or_else(|| MailError::Invalid("Invalid MIME message.".into()))
}

pub fn summary_from_headers(bytes: &[u8]) -> Result<Summary> {
    let msg = MessageParser::default()
        .parse_headers(bytes)
        .ok_or_else(|| MailError::Invalid("Invalid message headers.".into()))?;
    Ok(Summary {
        has_attachments: if msg.content_disposition().is_some_and(|d| d.is_attachment()) {
            Some(true)
        } else if msg
            .content_type()
            .is_none_or(|t| t.c_type.eq_ignore_ascii_case("text"))
            && msg.attachment_name().is_none()
        {
            Some(false)
        } else {
            None
        },
        internet_id: msg.message_id().map(String::from),
        thread_keys: msg
            .in_reply_to()
            .as_text_list()
            .into_iter()
            .flatten()
            .chain(msg.references().as_text_list().into_iter().flatten().rev())
            .map(|r| format!("mid:{r}"))
            .collect(),
        subject: msg.subject().unwrap_or_default().into(),
        from: addresses(msg.from()),
        to: addresses(msg.to()),
        date: msg.date().map(|d| d.to_rfc822()).unwrap_or_default(),
        ..Default::default()
    })
}
// Bump when text extraction or the definition of a designed letter changes.
const THEMED_HTML_VERSION: u8 = 2;

impl Letter {
    /// Reuse the formatted text from MIME parsing whenever it covers the whole message.
    pub fn html_for_layout(&self) -> Option<&str> {
        if self.themed_html_version == THEMED_HTML_VERSION {
            None
        } else {
            self.html.as_deref()
        }
    }

    /// Refresh the structured copy of an older HTML letter after classification.
    pub fn set_themed_body(&mut self, body: crate::StructuredBody) {
        (self.body, self.spans, self.blocks) = body;
        self.themed_html_version = THEMED_HTML_VERSION;
    }

    /// A single author mailbox, independent of the display name and reply destination.
    pub fn from_address(&self) -> Option<String> {
        let mut mailboxes = self.from.parse::<Mailboxes>().ok()?.into_iter();
        let address = mailboxes.next()?.email;
        mailboxes
            .next()
            .is_none()
            .then(|| address.to_string().to_lowercase())
    }

    pub fn into_draft(self) -> Draft {
        let mut formatting = Vec::new();
        for span in self.spans {
            let styles = [
                span.bold.then_some(crate::InlineStyle::Bold),
                span.italic.then_some(crate::InlineStyle::Italic),
                span.url
                    .and_then(|u| crate::web_address(&u))
                    .map(crate::InlineStyle::Link),
            ];
            for style in styles.into_iter().flatten() {
                formatting.push(crate::DraftSpan {
                    range: span.range.clone(),
                    style,
                });
            }
        }
        Draft {
            to: self.to,
            cc: self.cc,
            bcc: self.bcc,
            subject: self.subject,
            body: self.body,
            reply_id: self.in_reply_to,
            attachments: self.attachments,
            formatting,
            signature: None,
        }
    }
    pub fn parse(raw: &[u8]) -> Result<Self> {
        let msg = MessageParser::default()
            .parse(raw)
            .ok_or_else(|| MailError::Invalid("Invalid MIME message.".into()))?;
        let ((body, spans, blocks), themed) = crate::body::read(&msg);
        Ok(Self {
            themed_html_version: if themed { THEMED_HTML_VERSION } else { 0 },
            html: msg.html_part(0).and_then(|part| match &part.body {
                mail_parser::PartType::Html(html) => Some(html.to_string()),
                _ => None,
            }),
            subject: msg.subject().unwrap_or_default().into(),
            from: addresses(msg.from()),
            reply_to: addresses(msg.reply_to().or(msg.from())),
            to: addresses(msg.to()),
            cc: addresses(msg.cc()),
            bcc: addresses(msg.bcc()),
            in_reply_to: msg
                .in_reply_to()
                .as_text_list()
                .and_then(|ids| ids.last())
                .map(|id| id.to_string()),
            date: msg.date().map(|d| d.to_rfc822()).unwrap_or_default(),
            message_id: msg.message_id().map(String::from),
            body,
            spans,
            blocks,
            inline_images: crate::InlineImage::for_message(&msg),
            attachments: msg
                .attachments()
                .chain(msg.parts.iter().enumerate().filter_map(|(id, part)| {
                    (part.is_content_type("text", "calendar")
                        && !msg.attachments.contains(&(id as u32)))
                    .then_some(part)
                }))
                .map(|part| Attachment {
                    name: part
                        .attachment_name()
                        .unwrap_or(if part.is_content_type("text", "calendar") {
                            "invitation.ics"
                        } else {
                            "attachment"
                        })
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or("attachment")
                        .into(),
                    bytes: part.contents().to_vec(),
                })
                .collect(),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ReplyMode {
    Reply,
    All,
    Forward,
}
impl Letter {
    pub fn response(&self, mode: ReplyMode, own_address: &str) -> Draft {
        self.response_with_quote(mode, own_address, true)
    }

    pub fn response_with_quote(
        &self,
        mode: ReplyMode,
        own_address: &str,
        quote_replies: bool,
    ) -> Draft {
        let forward = mode == ReplyMode::Forward;
        let prefix = if forward { "Fwd:" } else { "Re:" };
        let subject = if self
            .subject
            .get(..prefix.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(prefix))
        {
            self.subject.clone()
        } else {
            format!("{prefix} {}", self.subject)
        };
        let mut cc = Vec::new();
        if mode == ReplyMode::All {
            let mut used = std::collections::HashSet::from([own_address.to_ascii_lowercase()]);
            if let Ok(recipients) = self.reply_to.parse::<Mailboxes>() {
                used.extend(
                    recipients
                        .iter()
                        .map(|m| m.email.to_string().to_ascii_lowercase()),
                );
            }
            for input in [&self.to, &self.cc] {
                if let Ok(recipients) = input.parse::<Mailboxes>() {
                    for recipient in recipients {
                        if used.insert(recipient.email.to_string().to_ascii_lowercase()) {
                            cc.push(recipient.to_string());
                        }
                    }
                }
            }
        }
        let (body, signature) = if quote_replies || forward {
            let quote = crate::body::with_link_destinations(&self.body, &self.spans)
                .lines()
                .map(|line| format!("> {line}"))
                .collect::<Vec<_>>()
                .join("\n");
            let attribution = format!("\n\n{} · {}\n", self.from, self.date);
            (
                format!("{attribution}{quote}"),
                Some(crate::DraftSignature::before_quote(attribution)),
            )
        } else {
            (String::new(), None)
        };
        Draft {
            signature,
            to: if forward {
                String::new()
            } else {
                self.reply_to.clone()
            },
            cc: cc.join(", "),
            subject,
            body,
            reply_id: if forward {
                None
            } else {
                self.message_id.clone()
            },
            attachments: if forward {
                self.attachments.clone()
            } else {
                vec![]
            },
            ..Default::default()
        }
    }
}
