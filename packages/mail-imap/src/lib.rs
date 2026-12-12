//! TLS IMAP access. IDs carry UIDVALIDITY so a rebuilt folder cannot redirect an action.
mod bridge_tls;
mod folder_name;
use imap::{Client, ClientBuilder, Connection, ConnectionMode, Session, types::Flag};
use imap_proto::types::NameAttribute;
use mail_core::{
    Change, Endpoint, Folder, FolderRole, Letter, MailError, Mailbox, PAGE_SIZE, Page, Result,
    service, summary_from_headers,
};

pub struct Imap {
    session: Session<Connection>,
    profile: Profile,
    selected: Option<(String, u32)>,
    extensions: Option<Extensions>,
}

/// Capabilities asked for once per session: every CAPABILITY is another server round trip.
#[derive(Clone, Copy)]
struct Extensions {
    sort: bool,
    moves: bool,
    uidplus: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Profile {
    Standard,
    ICloud,
    Gmail,
}
impl Profile {
    fn from_host(host: &str) -> Self {
        match host.trim_end_matches('.').to_ascii_lowercase().as_str() {
            "imap.mail.me.com" => Self::ICloud,
            "imap.gmail.com" | "imap.googlemail.com" => Self::Gmail,
            _ => Self::Standard,
        }
    }

    fn summary_fields(self) -> &'static str {
        // Some iCloud BODYSTRUCTURE responses cannot be parsed by the IMAP client.
        if self == Self::ICloud {
            "(UID FLAGS INTERNALDATE BODY.PEEK[HEADER] BODY.PEEK[TEXT]<0.1024>)"
        } else {
            "(UID FLAGS INTERNALDATE BODYSTRUCTURE BODY.PEEK[HEADER] BODY.PEEK[TEXT]<0.1024>)"
        }
    }
}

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
            .map(|session| Self {
                session,
                profile: Profile::from_host(&server.host),
                selected: None,
                extensions: None,
            })
            .map_err(|(err, _)| service("IMAP login")(err))
    }
    /// Whether an idle session still answers, so it can be reused for the next request.
    pub fn is_alive(&mut self) -> bool {
        self.session.noop().is_ok()
    }
    fn extensions(&mut self) -> Result<Extensions> {
        if let Some(extensions) = self.extensions {
            return Ok(extensions);
        }
        let caps = self
            .session
            .capabilities()
            .map_err(service("IMAP capabilities"))?;
        let rev2 = caps.has_str("IMAP4REV2");
        let extensions = Extensions {
            sort: caps.has_str("SORT"),
            moves: rev2 || caps.has_str("MOVE"),
            uidplus: rev2 || caps.has_str("UIDPLUS"),
        };
        self.extensions = Some(extensions);
        Ok(extensions)
    }
    fn select(&mut self, folder: &str) -> Result<u32> {
        self.selected = None;
        let validity = self
            .session
            .select(folder)
            .map_err(service("IMAP"))?
            .uid_validity
            .ok_or(MailError::StaleMailbox)?;
        self.selected = Some((folder.to_owned(), validity));
        Ok(validity)
    }
    fn ordered_uids(&mut self, criteria: &str) -> Result<Vec<u32>> {
        use imap::extensions::sort::{SortCharset, SortCriterion};
        if self.extensions()?.sort {
            return self
                .session
                .uid_sort(
                    &[SortCriterion::Reverse(&SortCriterion::Arrival)],
                    SortCharset::Utf8,
                    criteria,
                )
                .map_err(service("IMAP sort"));
        }
        let ids: Vec<_> = self
            .session
            .uid_search(format!("CHARSET UTF-8 {criteria}"))
            .map_err(service("IMAP search"))?
            .into_iter()
            .collect();
        let mut dates = Vec::with_capacity(ids.len());
        // Imported mail can have a newer UID and an older arrival date.
        for batch in ids.chunks(256) {
            let rows = self
                .session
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
    fn candidates(
        &mut self,
        folder: &str,
        criteria: &str,
        cursor: Option<&str>,
        require_attachments: bool,
        known: &dyn Fn(&str) -> Option<mail_core::Summary>,
    ) -> Result<Page> {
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
        // Headers and the snippet prefix are most of a listing's time. Saved messages ask
        // for their flags alone.
        let mut messages = std::collections::HashMap::new();
        let mut saved = std::collections::HashMap::new();
        let mut unknown = Vec::new();
        for &uid in page {
            match known(&format!("{validity}:{uid}")) {
                Some(summary) => {
                    saved.insert(uid, summary);
                }
                None => unknown.push(uid),
            }
        }
        if !saved.is_empty() {
            let uids: Vec<_> = saved.keys().copied().collect();
            let rows = self
                .session
                .uid_fetch(uid_set(&uids), "(UID FLAGS)")
                .map_err(service("IMAP flags"))?;
            for row in rows.iter() {
                if let Some(uid) = row.uid
                    && let Some(mut item) = saved.remove(&uid)
                {
                    item.read = row.flags().contains(&Flag::Seen);
                    item.starred = row.flags().contains(&Flag::Flagged);
                    messages.insert(uid, item);
                }
            }
        }
        if !unknown.is_empty() {
            let rows = self
                .session
                .uid_fetch(uid_set(&unknown), self.profile.summary_fields())
                .map_err(service("IMAP headers"))?;
            messages.extend(Self::summaries(&rows, validity)?);
        }
        if require_attachments {
            for (&uid, item) in &mut messages {
                if item.has_attachments.is_none() {
                    item.has_attachments =
                        Some(self.fetch_message(uid, mail_core::mime_has_attachment)?);
                }
            }
        }
        Ok(Page {
            messages: page.iter().filter_map(|id| messages.remove(id)).collect(),
            next,
        })
    }
    fn summaries(
        rows: &imap::types::Fetches,
        validity: u32,
    ) -> Result<std::collections::HashMap<u32, mail_core::Summary>> {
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
            if let Some(structure) = row.bodystructure() {
                item.has_attachments = Some(has_attachment(structure));
            }
            item.id = format!("{validity}:{uid}");
            item.read = row.flags().contains(&Flag::Seen);
            item.starred = row.flags().contains(&Flag::Flagged);
            messages.insert(uid, item);
        }
        Ok(messages)
    }
    fn fetch_message<T>(&mut self, uid: u32, parse: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
        let rows = self
            .session
            .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
            .map_err(service("IMAP read"))?;
        let bytes = rows
            .iter()
            .find(|r| r.uid == Some(uid))
            .and_then(|r| r.body())
            .ok_or(MailError::StaleMailbox)?;
        parse(bytes)
    }
    fn special(&mut self, role: FolderRole, fallback: &str) -> Result<String> {
        let folders = self.folders()?;
        folders
            .iter()
            .find(|f| f.role == role)
            .or_else(|| {
                (self.profile == Profile::Gmail && role == FolderRole::Archive)
                    .then(|| folders.iter().find(|f| f.role == FolderRole::AllMail))
                    .flatten()
            })
            .map(|f| f.id.clone())
            .ok_or_else(|| MailError::Invalid(format!("Server has no {fallback} folder.")))
    }
    fn require_uidplus(&mut self) -> Result<()> {
        if self.extensions()?.uidplus {
            Ok(())
        } else {
            Err(MailError::Invalid("This server does not support UIDPLUS for individual draft replacement or permanent deletion.".into()))
        }
    }
    pub fn file_sent(&mut self, raw: &[u8]) -> Result<()> {
        let sent = self.special(FolderRole::Sent, "Sent")?;
        self.session
            .append(&sent, raw)
            .flag(Flag::Seen)
            .finish()
            .map(|_| ())
            .map_err(service("IMAP sent copy"))
    }
    fn move_to(&mut self, uid: &str, destination: &str) -> Result<()> {
        let extensions = self.extensions()?;
        if extensions.moves {
            self.session
                .uid_mv(uid, destination)
                .map_err(service("IMAP move"))?;
        } else {
            self.session
                .uid_copy(uid, folder_name::copy_argument(destination)?)
                .map_err(service("IMAP copy"))?;
            self.session
                .uid_store(uid, "+FLAGS.SILENT (\\Deleted)")
                .map_err(service("IMAP flag copied message"))?;
            if extensions.uidplus {
                self.session
                    .uid_expunge(uid)
                    .map_err(service("IMAP expunge"))?;
            }
        }
        Ok(())
    }
}
fn resolve_aliases(folders: &mut [Folder], profile: Profile) {
    let mut assigned: std::collections::HashSet<_> = folders.iter().map(|f| f.role).collect();
    // When older clients have also created Sent or Trash, prefer Apple's native destinations.
    let mut candidates: Vec<_> = folders
        .iter_mut()
        .filter(|f| f.role == FolderRole::Unknown)
        .collect();
    candidates.sort_by_cached_key(|f| {
        let name = f.name.to_ascii_lowercase();
        let native = profile == Profile::ICloud
            && matches!(name.as_str(), "sent messages" | "deleted messages");
        (!native, name)
    });
    for folder in candidates {
        let path = &folder.name;
        let name = path
            .split_once(['/', '.'])
            .filter(|(root, _)| {
                ["INBOX", "[Gmail]", "[Google Mail]"]
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case(root))
            })
            .map_or(path.as_str(), |(_, leaf)| leaf);
        let role = FolderRole::from_mailbox_name(name);
        folder.role = if role != FolderRole::Inbox && assigned.insert(role) {
            role
        } else {
            FolderRole::Custom
        };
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
            mail_core::SpecialFolder::Sent => self.special(FolderRole::Sent, "Sent"),
            mail_core::SpecialFolder::Drafts => self.special(FolderRole::Drafts, "Drafts"),
        }
    }
    fn draft_handle(&mut self, folder: &str, message: &str) -> Result<String> {
        let uid = uid_for(message, self.select(folder)?)?;
        let rows = self
            .session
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
            .session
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
    fn create_folder(&mut self, name: &str) -> Result<Folder> {
        let wire = folder_name::encode(name);
        self.session.create(&wire).map_err(service("IMAP CREATE"))?;
        Ok(Folder::custom(wire, name.into()))
    }
    fn folders(&mut self) -> Result<Vec<Folder>> {
        let names = self
            .session
            .list(Some(""), Some("*"))
            .map_err(service("IMAP folders"))?;
        let mut folders: Vec<_> = names
            .iter()
            .filter(|n| !n.attributes().contains(&NameAttribute::NoSelect))
            .map(|n| {
                let name = folder_name::display(n.name()).unwrap_or_else(|| n.name().to_owned());
                let inbox = n.name().eq_ignore_ascii_case("INBOX");
                let role = if inbox {
                    FolderRole::Inbox
                } else {
                    n.attributes()
                        .iter()
                        .find_map(|attr| {
                            Some(match attr {
                                NameAttribute::All => FolderRole::AllMail,
                                NameAttribute::Archive => FolderRole::Archive,
                                NameAttribute::Drafts => FolderRole::Drafts,
                                NameAttribute::Flagged => FolderRole::Starred,
                                NameAttribute::Junk => FolderRole::Spam,
                                NameAttribute::Sent => FolderRole::Sent,
                                NameAttribute::Trash => FolderRole::Trash,
                                _ => return None,
                            })
                        })
                        .unwrap_or(FolderRole::Unknown)
                };
                Folder {
                    id: n.name().into(),
                    name,
                    inbox,
                    role,
                }
            })
            .collect();
        resolve_aliases(&mut folders, self.profile);
        Ok(folders)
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
    fn list_known(
        &mut self,
        folder: &str,
        cursor: Option<&str>,
        known: &dyn Fn(&str) -> Option<mail_core::Summary>,
    ) -> Result<Page> {
        self.candidates(folder, "UNDELETED", cursor, false, known)
    }
    // Scan sequence ranges from newest to oldest without sorting the entire mailbox
    // for every page. Expunges can repeat rows, but never skip a surviving older row.
    fn history_page(
        &mut self,
        folder: &str,
        cursor: Option<&str>,
        previous_head: Option<&str>,
    ) -> Result<Page> {
        self.selected = None;
        let info = self
            .session
            .examine(folder)
            .map_err(service("IMAP history"))?;
        let validity = info.uid_validity.ok_or(MailError::StaleMailbox)?;
        self.selected = Some((folder.to_owned(), validity));
        let previous_uid = previous_head.and_then(|id| uid_for(id, validity).ok());
        if cursor.is_none()
            && previous_uid.is_some_and(|uid| {
                info.uid_next
                    .is_some_and(|next| uid.checked_add(1) == Some(next))
            })
        {
            return Ok(Page::default());
        }
        let end = cursor
            .map(|c| uid_for(c, validity))
            .transpose()?
            .unwrap_or(info.exists)
            .min(info.exists);
        if end == 0 {
            return Ok(Page::default());
        }
        let start = end.saturating_sub(PAGE_SIZE as u32 - 1).max(1);
        let rows = self
            .session
            .fetch(format!("{start}:{end}"), self.profile.summary_fields())
            .map_err(service("IMAP history headers"))?;
        let reached_previous = previous_uid.is_some_and(|previous| {
            rows.iter()
                .filter_map(|row| row.uid)
                .any(|uid| uid <= previous)
        });
        let mut summaries = Self::summaries(&rows, validity)?;
        let messages = rows
            .iter()
            .rev()
            .filter(|r| {
                !r.flags().contains(&Flag::Deleted)
                    && previous_uid
                        .zip(r.uid)
                        .is_none_or(|(previous, uid)| uid > previous)
            })
            .filter_map(|r| summaries.remove(&r.uid?))
            .collect();
        Ok(Page {
            messages,
            next: (start > 1 && !reached_previous).then(|| format!("{validity}:{}", start - 1)),
        })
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
        let mut page = self.candidates(
            folder,
            &terms.join(" "),
            cursor,
            search.attachments,
            &|_| None,
        )?;
        page.messages.retain(|m| search.matches_headers(m, ""));
        Ok(page)
    }
    fn read(&mut self, folder: &str, id: &str) -> Result<Letter> {
        let validity = match &self.selected {
            Some((name, validity)) if name == folder => *validity,
            _ => self.select(folder)?,
        };
        let uid = uid_for(id, validity)?;
        self.fetch_message(uid, Letter::parse)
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
                let dest = self.special(FolderRole::Archive, "Archive")?;
                return self.move_to(&uid, &dest);
            }
            Change::Permanent => {
                self.require_uidplus()?;
                self.session
                    .uid_store(&uid, "+FLAGS.SILENT (\\Deleted)")
                    .map_err(service("IMAP delete"))?;
                self.session
                    .uid_expunge(&uid)
                    .map_err(service("IMAP expunge"))?;
                return Ok(());
            }
            Change::Trash => {
                let dest = self.special(FolderRole::Trash, "Trash")?;
                if dest == folder {
                    return Ok(());
                }
                return self.move_to(&uid, &dest);
            }
        };
        self.session
            .uid_store(uid, flags)
            .map(|_| ())
            .map_err(service("IMAP flags"))
    }
}

#[cfg(test)]
mod tests;
