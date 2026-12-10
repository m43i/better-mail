//! TLS IMAP access. IDs carry UIDVALIDITY so a rebuilt folder cannot redirect an action.
mod bridge_tls;
mod folder_name;
use imap::{Client, ClientBuilder, Connection, ConnectionMode, Session, types::Flag};
use imap_proto::types::NameAttribute;
use mail_core::{
    Change, Endpoint, Folder, Letter, MailError, Mailbox, PAGE_SIZE, Page, Result, service,
    summary_from_headers,
};

pub struct Imap(Session<Connection>);
impl Imap {
    pub fn connect(server: &Endpoint, username: &str, password: &str) -> Result<Self> {
        let mode = if server.starttls {
            ConnectionMode::StartTls
        } else {
            ConnectionMode::Tls
        };
        let transport = if let Some(pem) = &server.bridge_certificate {
            bridge_tls::connect(server, pem)?
        } else {
            ClientBuilder::new(&server.host, server.port)
                .mode(mode)
                .connect()
                .map_err(service("IMAP connection"))?
        };
        let mut stream = transport.into_inner().map_err(service("IMAP connection"))?;
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(30)))
            .map_err(service("IMAP timeout"))?;
        Client::new(stream)
            .login(username, password)
            .map(Self)
            .map_err(|(err, _)| service("IMAP login")(err))
    }
    fn select(&mut self, folder: &str) -> Result<u32> {
        self.0
            .select(folder)
            .map_err(service("IMAP"))?
            .uid_validity
            .ok_or(MailError::StaleMailbox)
    }
    fn ordered_uids(&mut self, criteria: &str) -> Result<Vec<u32>> {
        use imap::extensions::sort::{SortCharset, SortCriterion};
        if self
            .0
            .capabilities()
            .map_err(service("IMAP capabilities"))?
            .has_str("SORT")
        {
            return self
                .0
                .uid_sort(
                    &[SortCriterion::Reverse(&SortCriterion::Arrival)],
                    SortCharset::Utf8,
                    criteria,
                )
                .map_err(service("IMAP sort"));
        }
        let ids: Vec<_> = self
            .0
            .uid_search(format!("CHARSET UTF-8 {criteria}"))
            .map_err(service("IMAP search"))?
            .into_iter()
            .collect();
        let mut dates = Vec::with_capacity(ids.len());
        // Imported mail can have a newer UID and an older arrival date.
        for batch in ids.chunks(256) {
            let rows = self
                .0
                .uid_fetch(uid_set(batch), "(UID INTERNALDATE)")
                .map_err(service("IMAP receipt dates"))?;
            dates.extend(
                rows.iter()
                    .filter_map(|row| Some((std::cmp::Reverse(row.internal_date()), row.uid?))),
            );
        }
        dates.sort_unstable();
        Ok(dates.into_iter().map(|(_, uid)| uid).collect())
    }
    fn candidates(&mut self, folder: &str, criteria: &str, cursor: Option<&str>) -> Result<Page> {
        let validity = self.select(folder)?;
        let before = cursor.map(|id| uid_for(id, validity)).transpose()?;
        let ids = self.ordered_uids(criteria)?;
        let start = match before {
            Some(uid) => {
                ids.iter()
                    .position(|&id| id == uid)
                    .ok_or(MailError::StaleMailbox)?
                    + 1
            }
            None => 0,
        };
        let end = ids.len().min(start + PAGE_SIZE);
        let page = &ids[start..end];
        let Some(last) = page.last() else {
            return Ok(Page::default());
        };
        let next = (end < ids.len()).then(|| format!("{validity}:{last}"));
        let set = uid_set(page);
        let rows = self
            .0
            .uid_fetch(
                set,
                "(UID FLAGS INTERNALDATE BODYSTRUCTURE BODY.PEEK[HEADER] BODY.PEEK[TEXT]<0.1024>)",
            )
            .map_err(service("IMAP headers"))?;
        let mut messages = std::collections::HashMap::new();
        for row in rows.iter() {
            let (Some(uid), Some(header)) = (row.uid, row.header()) else {
                continue;
            };
            let mut item = summary_from_headers(header)?;
            item.received_at_ms = row.internal_date().map(|d| d.timestamp_millis());
            item.snippet = row
                .text()
                .map(|prefix| mail_core::mime_snippet(header, prefix))
                .unwrap_or_default();
            item.has_attachments = row.bodystructure().map(has_attachment);
            item.id = format!("{validity}:{uid}");
            item.read = row.flags().contains(&Flag::Seen);
            item.starred = row.flags().contains(&Flag::Flagged);
            messages.insert(uid, item);
        }
        Ok(Page {
            messages: page.iter().filter_map(|id| messages.remove(id)).collect(),
            next,
        })
    }
    fn special(&mut self, attr: NameAttribute<'_>, fallback: &str) -> Result<String> {
        let names = self
            .0
            .list(Some(""), Some("*"))
            .map_err(service("IMAP folders"))?;
        names
            .iter()
            .find(|f| f.attributes().contains(&attr))
            .or_else(|| {
                names
                    .iter()
                    .find(|f| f.name().eq_ignore_ascii_case(fallback))
            })
            .map(|f| f.name().to_owned())
            .ok_or_else(|| MailError::Invalid(format!("Server has no {fallback} folder.")))
    }
    fn require_uidplus(&mut self) -> Result<()> {
        let caps = self
            .0
            .capabilities()
            .map_err(service("IMAP capabilities"))?;
        if caps.has_str("UIDPLUS") || caps.has_str("IMAP4REV2") {
            Ok(())
        } else {
            Err(MailError::Invalid("This server does not support UIDPLUS for individual draft replacement or permanent deletion.".into()))
        }
    }
    pub fn file_sent(&mut self, raw: &[u8]) -> Result<()> {
        let sent = self.special(NameAttribute::Sent, "Sent")?;
        self.0
            .append(&sent, raw)
            .flag(Flag::Seen)
            .finish()
            .map(|_| ())
            .map_err(service("IMAP sent copy"))
    }
    fn move_to(&mut self, uid: &str, destination: &str) -> Result<()> {
        let caps = self
            .0
            .capabilities()
            .map_err(service("IMAP capabilities"))?;
        if caps.has_str("MOVE") || caps.has_str("IMAP4REV2") {
            self.0
                .uid_mv(uid, destination)
                .map_err(service("IMAP move"))?;
        } else {
            self.0
                .uid_copy(uid, destination)
                .map_err(service("IMAP copy"))?;
            self.0
                .uid_store(uid, "+FLAGS.SILENT (\\Deleted)")
                .map_err(service("IMAP flag copied message"))?;
            if caps.has_str("UIDPLUS") {
                self.0.uid_expunge(uid).map_err(service("IMAP expunge"))?;
            }
        }
        Ok(())
    }
}
fn has_attachment(part: &imap_proto::types::BodyStructure<'_>) -> bool {
    use imap_proto::types::BodyStructure::*;
    let common = match part {
        Basic { common, .. }
        | Text { common, .. }
        | Message { common, .. }
        | Multipart { common, .. } => common,
    };
    if let Some(disposition) = &common.disposition {
        if disposition.ty.eq_ignore_ascii_case("attachment") {
            return true;
        }
        if disposition.ty.eq_ignore_ascii_case("inline") {
            return false;
        }
    }
    if common
        .ty
        .params
        .iter()
        .flatten()
        .any(|(name, _)| name.eq_ignore_ascii_case("name"))
    {
        return true;
    }
    matches!(part, Multipart{bodies,..} if bodies.iter().any(has_attachment))
}
fn uid_set(ids: &[u32]) -> String {
    ids.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}
fn uid_for(id: &str, validity: u32) -> Result<u32> {
    let (generation, uid) = id.split_once(':').ok_or(MailError::StaleMailbox)?;
    if generation.parse().ok() != Some(validity) {
        return Err(MailError::StaleMailbox);
    }
    uid.parse::<u32>()
        .ok()
        .filter(|v| *v != 0)
        .ok_or(MailError::StaleMailbox)
}
impl Mailbox for Imap {
    fn special_folder(&mut self, role: mail_core::SpecialFolder) -> Result<String> {
        match role {
            mail_core::SpecialFolder::Sent => self.special(NameAttribute::Sent, "Sent"),
            mail_core::SpecialFolder::Drafts => self.special(NameAttribute::Drafts, "Drafts"),
        }
    }
    fn draft_handle(&mut self, folder: &str, message: &str) -> Result<String> {
        let uid = uid_for(message, self.select(folder)?)?;
        let rows = self
            .0
            .uid_fetch(uid.to_string(), "(UID FLAGS)")
            .map_err(service("IMAP draft"))?;
        if rows
            .iter()
            .any(|r| r.uid == Some(uid) && r.flags().contains(&Flag::Draft))
        {
            Ok(message.into())
        } else {
            Err(MailError::StaleMailbox)
        }
    }
    fn create_draft(&mut self, folder: &str, mime: &[u8]) -> Result<mail_core::RemoteDraft> {
        self.require_uidplus()?;
        let saved = self
            .0
            .append(folder, mime)
            .flags([Flag::Seen, Flag::Draft])
            .finish()
            .map_err(service("IMAP draft"))?;
        let (Some(validity), Some([imap_proto::UidSetMember::Uid(uid)])) =
            (saved.uid_validity, saved.uids.as_deref())
        else {
            return Err(MailError::Invalid(
                "The IMAP server did not return the saved draft UID.".into(),
            ));
        };
        let id = format!("{validity}:{uid}");
        Ok(mail_core::RemoteDraft {
            message: id.clone(),
            handle: id,
        })
    }
    fn discard_draft(&mut self, folder: &str, draft: &mail_core::RemoteDraft) -> Result<()> {
        match self.draft_handle(folder, &draft.message) {
            Ok(id) => self.change(folder, &id, Change::Permanent),
            Err(MailError::StaleMailbox) => Ok(()),
            Err(error) => Err(error),
        }
    }
    fn folders(&mut self) -> Result<Vec<Folder>> {
        let names = self
            .0
            .list(Some(""), Some("*"))
            .map_err(service("IMAP folders"))?;
        Ok(names
            .iter()
            .filter(|f| !f.attributes().contains(&NameAttribute::NoSelect))
            .map(|f| Folder {
                id: f.name().into(),
                name: folder_name::display(f.name()).unwrap_or_else(|| f.name().to_owned()),
                inbox: f.name().eq_ignore_ascii_case("INBOX"),
            })
            .collect())
    }
    fn list(&mut self, folder: &str, query: &str, cursor: Option<&str>) -> Result<Page> {
        self.search(
            folder,
            &mail_core::MailSearch {
                text: query.into(),
                ..Default::default()
            },
            cursor,
        )
    }
    fn search(
        &mut self,
        folder: &str,
        search: &mail_core::MailSearch,
        cursor: Option<&str>,
    ) -> Result<Page> {
        let mut terms = vec!["UNDELETED".to_owned()];
        for (key, value) in [
            ("TEXT", &search.text),
            ("FROM", &search.from),
            ("TO", &search.to),
            ("SUBJECT", &search.subject),
        ] {
            if value.chars().any(char::is_control) {
                return Err(MailError::Invalid("Invalid search text.".into()));
            }
            if !value.is_empty() {
                terms.push(format!(
                    "{key} \"{}\"",
                    value.replace('\\', "\\\\").replace('"', "\\\"")
                ));
            }
        }
        if search.unread {
            terms.push("UNSEEN".into());
        }
        if search.starred {
            terms.push("FLAGGED".into());
        }
        // IMAP compares date-only values in the server's offset. Widen by a day, then verify locally.
        if let Some(d) = search.after.and_then(|d| d.pred_opt()) {
            terms.push(format!("SINCE {}", d.format("%d-%b-%Y")));
        }
        if let Some(d) = search.before.and_then(|d| d.succ_opt()) {
            terms.push(format!("BEFORE {}", d.format("%d-%b-%Y")));
        }
        let mut page = self.candidates(folder, &terms.join(" "), cursor)?;
        page.messages.retain(|m| search.matches_headers(m, ""));
        Ok(page)
    }
    fn read(&mut self, folder: &str, id: &str) -> Result<Letter> {
        let uid = uid_for(id, self.select(folder)?)?;
        let rows = self
            .0
            .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
            .map_err(service("IMAP read"))?;
        let bytes = rows
            .iter()
            .find(|r| r.uid == Some(uid))
            .and_then(|r| r.body())
            .ok_or(MailError::StaleMailbox)?;
        Letter::parse(bytes)
    }
    fn change(&mut self, folder: &str, id: &str, change: Change<'_>) -> Result<()> {
        let uid = uid_for(id, self.select(folder)?)?.to_string();
        let flags = match change {
            Change::Read(true) => "+FLAGS.SILENT (\\Seen)",
            Change::Read(false) => "-FLAGS.SILENT (\\Seen)",
            Change::Star(true) => "+FLAGS.SILENT (\\Flagged)",
            Change::Star(false) => "-FLAGS.SILENT (\\Flagged)",
            Change::Move(dest) => return self.move_to(&uid, dest),
            Change::Archive => {
                let dest = self.special(NameAttribute::Archive, "Archive")?;
                return self.move_to(&uid, &dest);
            }
            Change::Permanent => {
                self.require_uidplus()?;
                self.0
                    .uid_store(&uid, "+FLAGS.SILENT (\\Deleted)")
                    .map_err(service("IMAP delete"))?;
                self.0.uid_expunge(&uid).map_err(service("IMAP expunge"))?;
                return Ok(());
            }
            Change::Trash => {
                let dest = self.special(NameAttribute::Trash, "Trash")?;
                if dest == folder {
                    return Ok(());
                }
                return self.move_to(&uid, &dest);
            }
        };
        self.0
            .uid_store(uid, flags)
            .map(|_| ())
            .map_err(service("IMAP flags"))
    }
}
