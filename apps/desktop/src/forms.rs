use crate::i18n::Label;
use mail_core::{Attachment, Draft, DraftSpan, Endpoint, InlineStyle, MailError, Result};
use mail_engine::ServerLogin;
use rune::{Block, Mark, MarkRange, TextEdit};
pub struct LoginForm {
    pub manual_open: bool,
    pub bridge_seen: bool,
    pub bridge_checked: Option<f64>,
    pub bridge_setup: bool,
    pub certificate_request: Option<mail_core::Uuid>,
    pub bridge_certificate: Option<String>,
    pub discovery_request: Option<(mail_core::Uuid, String)>,
    pub undiscovered_email: Option<String>,
    pub provider_name: String,
    pub apple: bool,
    pub client_id: TextEdit,
    pub client_secret: TextEdit,
    pub ews_url: TextEdit,
    pub email: TextEdit,
    pub incoming: TextEdit,
    pub outgoing: TextEdit,
    pub imap_port: TextEdit,
    pub smtp_port: TextEdit,
    pub username: TextEdit,
    pub password: TextEdit,
    pub smtp_user: TextEdit,
    pub smtp_password: TextEdit,
    pub imap_starttls: bool,
    pub smtp_starttls: bool,
    pub same: bool,
    /// Manual server setup shows one server at a time; this selects the outgoing tab.
    pub outgoing_tab: bool,
}
impl Default for LoginForm {
    fn default() -> Self {
        Self {
            manual_open: false,
            bridge_seen: false,
            bridge_checked: None,
            bridge_setup: false,
            certificate_request: None,
            bridge_certificate: None,
            discovery_request: None,
            undiscovered_email: None,
            provider_name: String::new(),
            apple: false,
            client_id: Default::default(),
            client_secret: TextEdit::default().secure(),
            ews_url: Default::default(),
            email: Default::default(),
            incoming: Default::default(),
            outgoing: Default::default(),
            imap_port: TextEdit::new("993"),
            smtp_port: TextEdit::new("587"),
            username: Default::default(),
            password: TextEdit::default().secure(),
            smtp_user: Default::default(),
            smtp_password: TextEdit::default().secure(),
            imap_starttls: false,
            smtp_starttls: true,
            same: true,
            outgoing_tab: false,
        }
    }
}
impl LoginForm {
    pub fn values(&self) -> Result<(String, ServerLogin, ServerLogin)> {
        let endpoint = |host: &TextEdit, port: &TextEdit, starttls| {
            if self.bridge_setup && host.text.trim() != "127.0.0.1" {
                return Err(MailError::Invalid(Label::BridgeLoopback.get().into()));
            }
            Ok::<_, MailError>(Endpoint {
                bridge_certificate: self.bridge_certificate.clone(),
                host: host.text.trim().into(),
                port: port
                    .text
                    .trim()
                    .parse::<u16>()
                    .ok()
                    .filter(|p| *p > 0)
                    .ok_or_else(|| MailError::Invalid(Label::InvalidPort.get().into()))?,
                starttls,
            })
        };
        let email = self.email.text.trim();
        let login = |input: &TextEdit| {
            if input.text.trim().is_empty() {
                email.to_owned()
            } else {
                input.text.trim().into()
            }
        };
        let incoming = ServerLogin {
            endpoint: endpoint(&self.incoming, &self.imap_port, self.imap_starttls)?,
            username: login(&self.username),
            password: self.password.text.clone(),
        };
        let outgoing = ServerLogin {
            endpoint: endpoint(&self.outgoing, &self.smtp_port, self.smtp_starttls)?,
            username: if self.same && self.smtp_user.text.trim().is_empty() {
                incoming.username.clone()
            } else {
                login(&self.smtp_user)
            },
            password: if self.same {
                incoming.password.clone()
            } else {
                self.smtp_password.text.clone()
            },
        };
        Ok((email.into(), incoming, outgoing))
    }
}
#[derive(Default)]
pub struct LinkEditor {
    pub address: TextEdit,
    pub selection: (usize, usize),
    pub has_link: bool,
    pub invalid: bool,
}
#[derive(Clone, Copy)]
pub struct RecipientPicker {
    pub field: &'static str,
    pub selected: Option<usize>,
}
#[derive(Default)]
pub struct Composer {
    pub signature: Option<mail_core::DraftSignature>,
    pub recipient_picker: Option<RecipientPicker>,
    pub show_formatting: bool,
    pub link_editor: Option<LinkEditor>,
    pub confirm_close: bool,
    pub show_cc: bool,
    pub show_bcc: bool,
    pub to: TextEdit,
    pub cc: TextEdit,
    pub bcc: TextEdit,
    pub subject: TextEdit,
    pub body: TextEdit,
    pub attachments: Vec<Attachment>,
    pub reply_id: Option<String>,
}
impl From<Draft> for Composer {
    fn from(d: Draft) -> Self {
        let marks: Vec<_> = d
            .formatting
            .into_iter()
            .map(|s| {
                MarkRange::new(
                    s.range,
                    match s.style {
                        InlineStyle::Bold => Mark::Bold,
                        InlineStyle::Italic => Mark::Italic,
                        InlineStyle::Link(url) => Mark::Link(url),
                    },
                )
            })
            .collect();
        let show_formatting = !marks.is_empty();
        let position = d
            .signature
            .as_ref()
            .and_then(|s| s.writing_position(&d.body));
        let mut body = TextEdit::from_parts(d.body, marks, vec![])
            .allow_marks([Mark::Bold, Mark::Italic, Mark::Link(String::new())])
            .allow_blocks([Block::Paragraph]);
        if let Some(position) = position {
            body.set_selection(position, position);
        }
        Self {
            signature: d.signature,
            recipient_picker: None,
            show_formatting,
            link_editor: None,
            confirm_close: false,
            show_cc: !d.cc.is_empty(),
            show_bcc: !d.bcc.is_empty(),
            to: TextEdit::new(d.to),
            cc: TextEdit::new(d.cc),
            bcc: TextEdit::new(d.bcc),
            subject: TextEdit::new(d.subject),
            body,
            attachments: d.attachments,
            reply_id: d.reply_id,
        }
    }
}
impl Composer {
    pub fn draft(&self) -> Draft {
        Draft {
            signature: self.signature.clone(),
            to: self.to.text.clone(),
            cc: self.cc.text.clone(),
            bcc: self.bcc.text.clone(),
            subject: self.subject.text.clone(),
            body: self.body.text.clone(),
            formatting: self
                .body
                .marks()
                .iter()
                .filter_map(|m| {
                    Some(DraftSpan {
                        range: m.range(),
                        style: match &m.mark {
                            Mark::Bold => InlineStyle::Bold,
                            Mark::Italic => InlineStyle::Italic,
                            Mark::Link(url) => InlineStyle::Link(url.clone()),
                            _ => return None,
                        },
                    })
                })
                .collect(),
            attachments: self.attachments.clone(),
            reply_id: self.reply_id.clone(),
        }
    }
}
