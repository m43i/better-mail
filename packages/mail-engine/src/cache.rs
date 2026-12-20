use crate::{Engine, threads::MessageKey};
use mail_core::{Change, Folder, FolderRole, Letter, MailError, Page, Result, Uuid, service};
use rusqlite::{OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};

pub struct Snapshot<T> {
    pub value: T,
    pub warning: Option<String>,
}
pub(super) struct Key<'a> {
    pub(super) kind: &'static str,
    pub(super) folder: &'a str,
    pub(super) resource: &'a str,
}
impl Engine {
    pub(super) fn snapshot<T: Serialize + DeserializeOwned>(
        &mut self,
        id: Uuid,
        key: Key<'_>,
        fetch: impl FnOnce(&mut Engine, Uuid) -> Result<T>,
    ) -> Result<Snapshot<T>> {
        let live = fetch(self, id);
        let account = id.to_string();
        match live {
            Ok(value) => {
                let warning = self
                    .cache_store(&account, &key, &value)
                    .err()
                    .map(|e| e.to_string());
                Ok(Snapshot { value, warning })
            }
            Err(error) => {
                let Some(value) = self.cached(&account, &key)? else {
                    return Err(error);
                };
                Ok(Snapshot {
                    value,
                    warning: Some(format!("Showing the saved copy · {error}")),
                })
            }
        }
    }
    pub(super) fn cached<T: DeserializeOwned>(
        &self,
        account: &str,
        key: &Key<'_>,
    ) -> Result<Option<T>> {
        let saved: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT data FROM cache WHERE account=? AND kind=? AND folder=? AND resource=?",
                params![account, key.kind, key.folder, key.resource],
                |r| r.get(0),
            )
            .optional()
            .map_err(service("Offline cache"))?;
        saved
            .map(|data| serde_json::from_slice(&data).map_err(service("Offline cache")))
            .transpose()
    }

    pub(super) fn cache_store<T: Serialize>(
        &mut self,
        account: &str,
        key: &Key<'_>,
        value: &T,
    ) -> Result<()> {
        let bytes = serde_json::to_vec(value).map_err(service("Offline cache"))?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Ok(());
        }
        let tx = self.db.transaction().map_err(service("Offline cache"))?;
        tx.execute(
            "INSERT OR REPLACE INTO cache(account,kind,folder,resource,data) VALUES(?,?,?,?,?)",
            params![account, key.kind, key.folder, key.resource, bytes],
        )
        .map_err(service("Offline cache"))?;
        tx.execute("DELETE FROM cache WHERE rowid IN (SELECT rowid FROM (SELECT rowid, sum(length(data)) OVER (ORDER BY rowid DESC) AS bytes FROM cache WHERE account=? AND kind NOT IN ('folders','letter')) WHERE bytes>67108864)",[account]).map_err(service("Offline cache"))?;
        tx.commit().map_err(service("Offline cache"))
    }
    pub fn special_folder(&mut self, id: Uuid, role: mail_core::SpecialFolder) -> Result<String> {
        Ok(self
            .snapshot(
                id,
                Key {
                    kind: "special",
                    folder: "",
                    resource: role.exchange_name(),
                },
                |e, id| e.mailbox(id)?.special_folder(role),
            )?
            .value)
    }
    /// The special folder as last resolved by the provider, for showing saved mail at once.
    pub fn saved_special_folder(
        &self,
        id: Uuid,
        role: mail_core::SpecialFolder,
    ) -> Result<Option<String>> {
        self.cached(
            &id.to_string(),
            &Key {
                kind: "special",
                folder: "",
                resource: role.exchange_name(),
            },
        )
    }
    pub fn create_folder(&mut self, id: Uuid, name: &str) -> Result<Snapshot<Folder>> {
        if !Folder::valid_name(name) {
            return Err(MailError::Invalid("Invalid folder name.".into()));
        }
        let folder = self.mailbox(id)?.create_folder(name.trim())?;
        // A cache failure must not invite the user to repeat a successful provider write.
        let warning = self
            .remember_folder(id, &folder)
            .err()
            .map(|e| e.to_string());
        Ok(Snapshot {
            value: folder,
            warning,
        })
    }

    fn remember_folder(&self, id: Uuid, folder: &Folder) -> Result<()> {
        // Append only to an existing listing. Discovery may already have seen the new folder.
        self.db.execute(
            "UPDATE cache SET data=CAST(json_insert(CAST(data AS TEXT),'$[#]',json(?1)) AS BLOB)
             WHERE account=?2 AND kind='folders' AND folder='' AND resource=''
             AND NOT EXISTS (SELECT 1 FROM json_each(CAST(cache.data AS TEXT)) f
                             WHERE json_extract(f.value,'$.id')=?3)",
            params![serde_json::to_string(folder).map_err(service("Offline cache"))?, id.to_string(), folder.id],
        ).map_err(service("Offline cache"))?;
        Ok(())
    }

    pub fn folders(&mut self, id: Uuid) -> Result<Snapshot<Vec<Folder>>> {
        self.snapshot(
            id,
            Key {
                kind: "folders",
                folder: "",
                resource: "",
            },
            |e, id| e.mailbox(id)?.folders(),
        )
    }
    /// Last synced first page for immediate display while an inbox refreshes.
    pub fn saved_inbox(
        &self,
        account: Uuid,
        query: &str,
    ) -> Result<Option<(Vec<Folder>, String, Page)>> {
        let read = |kind: &str, folder: &str, key: &str| -> Result<Option<Vec<u8>>> {
            self.db
                .query_row(
                    "SELECT data FROM cache WHERE account=? AND kind=? AND folder=? AND resource=?",
                    params![account.to_string(), kind, folder, key],
                    |row| row.get(0),
                )
                .optional()
                .map_err(service("Saved inbox"))
        };
        let Some(data) = read("folders", "", "")? else {
            return Ok(None);
        };
        let folders: Vec<Folder> =
            serde_json::from_slice(&data).map_err(service("Saved folders"))?;
        let Some(inbox) = folders.iter().find(|f| f.inbox).map(|f| f.id.clone()) else {
            return Ok(None);
        };
        let Some(page) = self.saved_list(account, &inbox, query)? else {
            return Ok(None);
        };
        Ok(Some((folders, inbox, page)))
    }
    /// The first page as last listed by the provider for this folder and search.
    fn saved_list(&self, account: Uuid, folder: &str, query: &str) -> Result<Option<Page>> {
        let key = serde_json::to_string(&(
            mail_core::MailSearch::parse(query)?.encode(),
            Option::<&str>::None,
        ))
        .map_err(service("Page key"))?;
        let data: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT data FROM cache WHERE account=? AND kind='list' AND folder=? AND resource=?",
                params![account.to_string(), folder, key],
                |row| row.get(0),
            )
            .optional()
            .map_err(service("Saved folder"))?;
        let Some(data) = data else {
            return Ok(None);
        };
        let mut page: Page = serde_json::from_slice(&data).map_err(service("Saved folder"))?;
        self.fill_snippets(account, folder, &mut page.messages)?;
        Ok(Some(page))
    }
    /// Saved messages to show at once while a folder refreshes from the provider. A plain
    /// listing reads the local index, which history downloads fill for folders never opened.
    pub fn saved_page(&self, account: Uuid, folder: &str, query: &str) -> Result<Option<Page>> {
        let search = mail_core::MailSearch::parse(query)?;
        if !search.encode().is_empty() {
            return self.saved_list(account, folder, query);
        }
        let mut page = self
            .offline_page(account, folder, &search, 0, String::new())?
            .value;
        if page.messages.is_empty() {
            return self.saved_list(account, folder, query);
        }
        self.fill_snippets(account, folder, &mut page.messages)?;
        Ok(Some(page))
    }
    pub fn saved_letter(&self, id: Uuid, folder: &str, message: &str) -> Result<Option<Letter>> {
        Ok(self
            .load_letter(id, folder, message, false)?
            .map(|(letter, _)| letter))
    }
    /// Reading requires metadata and small inline images only. Keep other payloads on disk.
    pub fn saved_reading_copy(
        &self,
        id: Uuid,
        folder: &str,
        message: &str,
    ) -> Result<Option<(Letter, Vec<usize>)>> {
        self.load_letter(id, folder, message, true)
    }
    fn load_letter(
        &self,
        id: Uuid,
        folder: &str,
        message: &str,
        preview: bool,
    ) -> Result<Option<(Letter, Vec<usize>)>> {
        let tx = self
            .db
            .unchecked_transaction()
            .map_err(service("Saved message"))?;
        let owner = id.to_string();
        let data: Option<Vec<u8>> = tx.query_row(
            "SELECT data FROM cache WHERE account=? AND kind='letter' AND folder=? AND resource=?",
            params![owner,folder,message], |row| row.get(0)
        ).optional().map_err(service("Saved message"))?;
        let Some(data) = data else { return Ok(None) };
        let mut letter: Letter = serde_json::from_slice(&data).map_err(service("Saved message"))?;
        let mut sizes: Vec<_> = letter.attachments.iter().map(|f| f.bytes.len()).collect();
        let mut remaining = 16 * 1024 * 1024;
        let mut stmt=tx.prepare("SELECT position,length(bytes) FROM letter_files WHERE account=? AND folder=? AND resource=? ORDER BY position").map_err(service("Saved attachments"))?;
        let mut rows = stmt
            .query(params![owner, folder, message])
            .map_err(service("Saved attachments"))?;
        while let Some(row) = rows.next().map_err(service("Saved attachments"))? {
            let position = row.get::<_, u32>(0).map_err(service("Saved attachments"))? as usize;
            let size = row.get::<_, u32>(1).map_err(service("Saved attachments"))? as usize;
            let file = letter
                .attachments
                .get_mut(position)
                .ok_or_else(|| MailError::Invalid("Invalid saved attachment index.".into()))?;
            sizes[position] = size;
            if preview {
                if size > remaining.min(8 * 1024 * 1024)
                    || !letter
                        .inline_images
                        .iter()
                        .any(|img| img.attachment == position)
                {
                    continue;
                }
                remaining -= size;
            }
            file.bytes=tx.query_row("SELECT bytes FROM letter_files WHERE account=? AND folder=? AND resource=? AND position=?",params![owner,folder,message,position as i64],|r|r.get(0)).map_err(service("Saved attachment"))?;
        }
        Ok(Some((letter, sizes)))
    }
    pub fn saved_attachment(&self, key: &MessageKey, index: usize) -> Result<Vec<u8>> {
        if let Some(bytes)=self.db.query_row("SELECT bytes FROM letter_files WHERE account=? AND folder=? AND resource=? AND position=?",params![key.account.to_string(),key.folder,key.id,index as i64],|r|r.get(0)).optional().map_err(service("Saved attachment"))? {return Ok(bytes);}
        // Older versions stored the payload inside the letter JSON.
        self.saved_letter(key.account, &key.folder, &key.id)?
            .and_then(|mut l| {
                (index < l.attachments.len()).then(|| l.attachments.swap_remove(index).bytes)
            })
            .ok_or_else(|| MailError::Invalid("The attachment is no longer available.".into()))
    }

    pub fn saved_remote_images(
        &self,
        key: &crate::threads::MessageKey,
    ) -> Result<Vec<(String, Vec<u8>)>> {
        let mut stmt = self
            .db
            .prepare(
                "SELECT url,bytes FROM remote_images WHERE account=? AND folder=? AND resource=?",
            )
            .map_err(service("Saved images"))?;
        stmt.query_map(params![key.account.to_string(), key.folder, key.id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .map_err(service("Saved images"))?
        .collect::<rusqlite::Result<_>>()
        .map_err(service("Saved images"))
    }
    pub fn store_remote_image(
        &self,
        key: &crate::threads::MessageKey,
        url: &str,
        bytes: &[u8],
    ) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO remote_images(account,folder,resource,url,bytes)
            SELECT ?1,?2,?3,?4,?5 WHERE
            (SELECT coalesce(sum(length(bytes)),0) FROM remote_images WHERE account=?1 AND folder=?2 AND resource=?3 AND url!=?4)+length(?5)<=16777216",
            params![key.account.to_string(),key.folder,key.id,url,bytes]).map_err(service("Saved images"))?;
        Ok(())
    }

    /// Upgrade just the structured fields of the same cached HTML. A stale read must
    /// neither restore a removed letter nor replace newer content or attachment data.
    pub fn remember_themed_body(&self, key: &MessageKey, letter: &Letter) -> Result<()> {
        let Some(html) = &letter.html else {
            return Ok(());
        };
        let db = service("Saved message");
        self.db.execute(
            "UPDATE cache SET data=CAST(json_set(CAST(data AS TEXT),
                '$.body',?1,'$.spans',json(?2),'$.blocks',json(?3),'$.themed_html_version',?4) AS BLOB)
             WHERE account=?5 AND kind='letter' AND folder=?6 AND resource=?7
                AND json_extract(CAST(data AS TEXT),'$.html')=?8",
            params![letter.body,serde_json::to_string(&letter.spans).map_err(service("Saved spans"))?,
            serde_json::to_string(&letter.blocks).map_err(service("Saved blocks"))?,
            letter.themed_html_version,key.account.to_string(),key.folder,key.id,html]
        ).map_err(db)?;
        Ok(())
    }

    fn store_letter(
        &mut self,
        id: Uuid,
        folder: &str,
        message: &str,
        letter: &mut Letter,
        indexed_only: bool,
    ) -> Result<()> {
        // Keep searchable metadata in JSON and binary payloads in SQLite BLOBs.
        // Old rows with inline bytes are still readable without migration.
        let metadata = letter
            .attachments
            .iter()
            .map(|f| mail_core::Attachment {
                name: f.name.clone(),
                bytes: Vec::new(),
            })
            .collect();
        let files = std::mem::replace(&mut letter.attachments, metadata);
        let data = serde_json::to_vec(letter);
        letter.attachments = files;
        let data = data.map_err(service("Saved message"))?;
        let owner = id.to_string();
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(service("Saved message"))?;
        let stored = tx
            .execute(
                "INSERT OR REPLACE INTO cache(account,kind,folder,resource,data)
                SELECT ?1,'letter',?2,?3,?4 WHERE NOT ?5 OR EXISTS
                (SELECT 1 FROM thread_messages WHERE account=?1 AND folder=?2 AND remote=?3)",
                params![owner, folder, message, data, indexed_only],
            )
            .map_err(service("Saved message"))?;
        if stored != 0 {
            let queued = tx
                .execute(
                    "DELETE FROM history_bodies WHERE account=? AND folder=? AND remote=?",
                    params![owner, folder, message],
                )
                .map_err(service("Saved message"))?;
            if queued > 0 {
                tx.execute("UPDATE history_progress SET saved=saved+1 WHERE id=1", [])
                    .map_err(service("Mail history progress"))?;
            }
            crate::calendar::mail_inbox::index_mail(&tx, id, folder, letter)?;
            for (position, file) in letter.attachments.iter().enumerate() {
                tx.execute("INSERT INTO letter_files(account,folder,resource,position,bytes) VALUES(?,?,?,?,?)",
                    params![owner,folder,message,position as i64,&file.bytes]).map_err(service("Saved attachment"))?;
            }
        }
        tx.commit().map_err(service("Saved message"))?;
        self.remember_snippet(id, folder, message, &letter.body)
    }

    pub fn letter(&mut self, id: Uuid, folder: &str, message: &str) -> Result<Snapshot<Letter>> {
        if let Some(value) = self.saved_letter(id, folder, message)? {
            return Ok(Snapshot {
                value,
                warning: None,
            });
        }
        let mut value = self.mailbox(id)?.read(folder, message)?;
        let warning = self
            .store_letter(id, folder, message, &mut value, false)
            .err()
            .map(|e| e.to_string());
        Ok(Snapshot { value, warning })
    }

    /// Download missing bodies for a synced page on one authenticated connection.
    /// Reading for offline storage does not change flags on the provider.
    pub fn download_letters(&mut self, account: Uuid, folder: &str, ids: &[String]) -> Result<()> {
        let missing = self.missing_letters(account, folder, ids)?;
        if !missing.is_empty() {
            let mut mailbox = self.mailbox(account)?;
            for id in missing {
                self.download_body(&mut *mailbox, account, folder, &id)?;
            }
        }
        Ok(())
    }

    pub(super) fn missing_letters(
        &self,
        account: Uuid,
        folder: &str,
        ids: &[String],
    ) -> Result<Vec<String>> {
        let ids = serde_json::to_string(ids).map_err(service("Saved message"))?;
        self.db.prepare_cached(
            "SELECT j.value FROM json_each(?3) j JOIN thread_messages m ON m.account=?1 AND m.folder=?2 AND m.remote=j.value
             WHERE NOT EXISTS(SELECT 1 FROM cache c WHERE c.account=?1 AND c.kind='letter' AND c.folder=?2 AND c.resource=j.value AND json_type(c.data,'$.html') IS NOT NULL)"
        ).map_err(service("Saved message"))?.query_map(params![account.to_string(),folder,ids],|r|r.get(0)).map_err(service("Saved message"))?.collect::<rusqlite::Result<_>>().map_err(service("Saved message"))
    }

    pub(super) fn download_body(
        &mut self,
        mailbox: &mut dyn mail_core::Mailbox,
        account: Uuid,
        folder: &str,
        id: &str,
    ) -> Result<()> {
        match mailbox.read(folder, id) {
            Ok(mut letter) => self.store_letter(account, folder, id, &mut letter, true),
            Err(MailError::StaleMailbox) => Ok(()),
            Err(MailError::Service {
                service: "Mail service",
                message,
            }) if message.starts_with("404 ") => Ok(()),
            Err(MailError::Service {
                service: "Exchange Server",
                message,
            }) if message == "ErrorItemNotFound" => Ok(()),
            Err(err) => Err(err),
        }
    }

    pub fn change(
        &mut self,
        id: Uuid,
        folder: &str,
        message: &str,
        change: Change<'_>,
    ) -> Result<()> {
        let mut mailbox = self.mailbox(id)?;
        self.change_with(mailbox.as_mut(), id, folder, message, change)
    }

    /// Apply changes in input order, opening one mailbox per account. Each result names
    /// the original message so callers can retain failed selections after partial success.
    pub fn change_messages<'a>(
        &mut self,
        requests: impl IntoIterator<Item = (MessageKey, Change<'a>)>,
    ) -> Vec<(MessageKey, Result<()>)> {
        let mut connections = std::collections::HashMap::new();
        requests
            .into_iter()
            .map(|(key, action)| {
                let connection = connections
                    .entry(key.account)
                    .or_insert_with(|| self.mailbox(key.account));
                let result = match connection {
                    Ok(mailbox) => self.change_with(
                        mailbox.as_mut(),
                        key.account,
                        &key.folder,
                        &key.id,
                        action,
                    ),
                    Err(err) => Err(err.clone()),
                };
                (key, result)
            })
            .collect()
    }
    fn change_with(
        &mut self,
        mailbox: &mut dyn mail_core::Mailbox,
        id: Uuid,
        folder: &str,
        message: &str,
        change: Change<'_>,
    ) -> Result<()> {
        mailbox.change(folder, message, change)?;
        self.remember_change(id, folder, message, change)
    }

    /// The saved folder an accepted change files a message in, or `None` when it stays or goes
    /// to the Trash. The provider archives to its Archive folder, else All Mail.
    fn destination(&self, account: &str, change: Change<'_>) -> Result<Option<Folder>> {
        if !matches!(change, Change::Move(_) | Change::Archive) {
            return Ok(None);
        }
        let key = Key {
            kind: "folders",
            folder: "",
            resource: "",
        };
        let folders: Vec<Folder> = self.cached(account, &key)?.unwrap_or_default();
        if let Change::Move(to) = change {
            let known = folders.into_iter().find(|f| f.id == to);
            return Ok(Some(
                known.unwrap_or_else(|| Folder::custom(to.to_owned(), to.to_owned())),
            ));
        }
        Ok([FolderRole::Archive, FolderRole::AllMail]
            .into_iter()
            .find_map(|role| folders.iter().find(|f| f.effective_role() == role))
            .cloned())
    }

    /// Keep cached pages, search results and the conversation index consistent with a change
    /// the server accepted.
    pub(crate) fn remember_change(
        &mut self,
        id: Uuid,
        folder: &str,
        message: &str,
        change: Change<'_>,
    ) -> Result<()> {
        // Gmail folders are labels on one message with one ID: its flags, a move to Trash and
        // a permanent deletion reach every label. Other providers keep a separate copy per
        // folder.
        let labels = matches!(self.account(id)?.provider, mail_core::Provider::Gmail);
        let all_labels = labels && matches!(change, Change::Permanent | Change::Trash);
        let account = id.to_string();
        let destination = self.destination(&account, change)?;
        let tx = self.db.transaction().map_err(service("Offline cache"))?;
        if let Some(to) = destination.filter(|to| to.id != folder) {
            follow_move(&tx, &account, folder, message, &to, labels)?;
        }
        let mut stmt = tx
            .prepare(
                "SELECT rowid,data FROM cache WHERE account=? AND kind='list' AND (folder=? OR ?)",
            )
            .map_err(service("Offline cache"))?;
        let rows = stmt
            .query_map(params![account, folder, all_labels], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(service("Offline cache"))?;
        for row in rows {
            let (rowid, data) = row.map_err(service("Offline cache"))?;
            let mut page: Page = serde_json::from_slice(&data).map_err(service("Offline cache"))?;
            let Some(pos) = page.messages.iter().position(|m| m.id == message) else {
                continue;
            };
            match change {
                Change::Read(v) => page.messages[pos].read = v,
                Change::Star(v) => page.messages[pos].starred = v,
                Change::Move(_) | Change::Archive | Change::Trash | Change::Permanent => {
                    page.messages.remove(pos);
                }
            }
            tx.execute(
                "UPDATE cache SET data=? WHERE rowid=?",
                params![
                    serde_json::to_vec(&page).map_err(service("Offline cache"))?,
                    rowid
                ],
            )
            .map_err(service("Offline cache"))?;
        }
        drop(stmt);
        if matches!(
            change,
            Change::Permanent | Change::Move(_) | Change::Trash | Change::Archive
        ) {
            crate::comeback::dealt_with(&tx, &account, folder, message)?;
            tx.execute(
                "DELETE FROM cache WHERE account=? AND kind='letter' AND (folder=? OR ?4) AND resource=?3",
                params![account, folder, message,all_labels],
            )
            .map_err(service("Offline cache"))?;
        }
        let every_label = match change {
            Change::Read(_) | Change::Star(_) => labels,
            _ => all_labels,
        };
        let mut args: Vec<&dyn rusqlite::ToSql> = vec![&account, &message];
        if !every_label {
            args.push(&folder);
        }
        match change {
            Change::Read(v) | Change::Star(v) => {
                let field = if matches!(change, Change::Read(_)) {
                    "$.read"
                } else {
                    "$.starred"
                };
                let value = if v { "true" } else { "false" };
                let mut update: Vec<&dyn rusqlite::ToSql> = vec![&field, &value];
                update.extend(args);
                tx.execute(&copies_statement(true, every_label), update.as_slice())
                    .map_err(service("Conversation message"))?;
            }
            _ => {
                tx.execute(&copies_statement(false, every_label), args.as_slice())
                    .map_err(service("Conversation message"))?;
            }
        }
        tx.commit().map_err(service("Offline cache"))
    }
}

/// Keeps a message Focus shows in its destination (starred, in a Set aside conversation or
/// one that will return, or unread in an inbox) findable after the server moved it. A Gmail message keeps its ID under the new label, so its
/// entry is copied there. Elsewhere the moved copy has a new ID only the destination knows, so
/// that folder is scanned again, and until then its account doesn't count as indexed.
fn follow_move(
    tx: &rusqlite::Transaction<'_>,
    account: &str,
    folder: &str,
    message: &str,
    to: &Folder,
    labels: bool,
) -> Result<()> {
    let kept = "FROM thread_messages m JOIN threads t ON t.id=m.thread
        WHERE m.account=?1 AND m.folder=?2 AND m.remote=?3
        AND (json_extract(CAST(m.data AS TEXT),'$.starred')=1 OR t.pile='aside' OR t.returns_at IS NOT NULL
            OR ?5 AND json_extract(CAST(m.data AS TEXT),'$.read')=0)";
    let sql = if labels {
        format!(
            "INSERT OR IGNORE INTO thread_messages(account,folder,remote,thread,data)
            SELECT m.account,?4,m.remote,m.thread,m.data {kept}"
        )
    } else {
        // A folder just created has no scan yet. A scan already underway may have passed the
        // message, so it starts over once done.
        format!(
            "INSERT INTO history_folders(account,folder) SELECT ?1,?4 WHERE EXISTS(SELECT 1 {kept})
            ON CONFLICT(account,folder) DO UPDATE SET recheck=(done=0),touched=0,done=0,scanned=0"
        )
    };
    tx.execute(&sql, params![account, folder, message, to.id, to.inbox])
        .map(|_| ())
        .map_err(service("Moved message"))
}

/// The statement writing a change to indexed copies of a message: a flag update (taking the
/// JSON field and value first) or a removal, then the account and message ID, and the folder
/// unless the change reaches `every_label` of a Gmail message. Each form stays on an index:
/// the primary key, or `thread_messages_by_remote`.
fn copies_statement(update: bool, every_label: bool) -> String {
    let change = if update {
        "UPDATE thread_messages SET data=CAST(json_set(CAST(data AS TEXT),?,json(?)) AS BLOB)"
    } else {
        "DELETE FROM thread_messages"
    };
    let folder = if every_label { "" } else { " AND folder=?" };
    format!("{change} WHERE account=? AND remote=?{folder}")
}

#[cfg(test)]
mod tests {
    use super::*;
    /// How SQLite would run a statement, one line per step.
    fn query_plan(engine: &Engine, sql: &str) -> Vec<String> {
        let mut stmt = engine
            .db
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let mut rows = stmt.raw_query();
        let mut plan = Vec::new();
        while let Some(row) = rows.next().unwrap() {
            plan.push(row.get::<_, String>(3).unwrap());
        }
        plan
    }
    #[test]
    fn a_flag_or_removal_reaches_indexed_copies_through_an_index_never_a_scan() {
        let dir = tempfile::tempdir().unwrap();
        let engine = Engine::open_at(dir.path()).unwrap();
        for update in [true, false] {
            for every_label in [true, false] {
                let plan = query_plan(&engine, &copies_statement(update, every_label));
                let index = if every_label {
                    "INDEX thread_messages_by_remote (account=? AND remote=?)"
                } else {
                    "INDEX sqlite_autoindex_thread_messages_1 (account=? AND folder=? AND remote=?)"
                };
                assert!(
                    plan.iter()
                        .any(|step| step.starts_with("SEARCH thread_messages")
                            && step.contains(index)),
                    "update {update}, every label {every_label}: {plan:?}"
                );
                assert!(
                    !plan.iter().any(|step| step.starts_with("SCAN")),
                    "{plan:?}"
                );
            }
        }
    }
    #[test]
    fn a_created_folder_should_join_only_its_accounts_saved_listing_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(dir.path()).unwrap();
        let key = Key {
            kind: "folders",
            folder: "",
            resource: "",
        };
        let accounts = ["one@example.org", "two@example.org"].map(|email| {
            let account = mail_core::Account::new(email, mail_core::Provider::Gmail).unwrap();
            engine
                .db
                .execute(
                    "INSERT INTO accounts VALUES(?,?,?)",
                    params![
                        account.id.to_string(),
                        email,
                        serde_json::to_string(&account).unwrap()
                    ],
                )
                .unwrap();
            engine
                .cache_store(
                    &account.id.to_string(),
                    &key,
                    &vec![Folder::custom("1".into(), "Old".into())],
                )
                .unwrap();
            account.id
        });
        let new = Folder::custom("2".into(), "Receipts".into());
        engine.remember_folder(accounts[0], &new).unwrap();
        engine.remember_folder(accounts[0], &new).unwrap();
        let saved = accounts.map(|id| {
            engine
                .cached::<Vec<Folder>>(&id.to_string(), &key)
                .unwrap()
                .unwrap()
        });
        assert_eq!(saved[0].len(), 2);
        assert_eq!(saved[0][1].id, "2");
        assert_eq!(saved[1].len(), 1);
    }

    #[test]
    fn upgrading_cached_html_should_keep_attachments_and_ignore_replaced_messages() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(dir.path()).unwrap();
        let a = mail_core::Account::new("one@example.org", mail_core::Provider::Gmail).unwrap();
        engine
            .db
            .execute(
                "INSERT INTO accounts VALUES(?,?,?)",
                params![
                    a.id.to_string(),
                    a.email,
                    serde_json::to_string(&a).unwrap()
                ],
            )
            .unwrap();
        let key = MessageKey {
            account: a.id,
            folder: "INBOX".into(),
            id: "7".into(),
        };
        let mut letter =
            Letter::parse(b"Content-Type: text/html\r\n\r\n<p><b>Hello</b></p>").unwrap();
        let mut old = Letter {
            html: letter.html.clone(),
            attachments: vec![mail_core::Attachment {
                name: "notes".into(),
                bytes: vec![42],
            }],
            ..Default::default()
        };
        engine
            .store_letter(a.id, "INBOX", "7", &mut old, false)
            .unwrap();
        engine.remember_themed_body(&key, &letter).unwrap();
        letter.html = Some("<p>different</p>".into());
        letter.body = "stale".into();
        engine.remember_themed_body(&key, &letter).unwrap();
        let saved = engine.saved_letter(a.id, "INBOX", "7").unwrap().unwrap();
        assert_eq!(saved.body, "Hello");
        assert!(saved.html_for_layout().is_none());
        assert_eq!(saved.attachments[0].bytes, [42]);
        assert!(saved.spans[0].bold);
    }

    #[test]
    fn saved_mail_restores_binary_attachments_and_removed_messages_cannot_be_prefetched_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Engine::open_at(dir.path()).unwrap();
        let a = mail_core::Account::new("one@example.org", mail_core::Provider::Gmail).unwrap();
        db.db
            .execute(
                "INSERT INTO accounts VALUES(?,?,?)",
                params![
                    a.id.to_string(),
                    a.email,
                    serde_json::to_string(&a).unwrap()
                ],
            )
            .unwrap();
        let msg = mail_core::Summary {
            id: "19".into(),
            ..Default::default()
        };
        db.index_messages(a.id, "INBOX", &[msg], true).unwrap();
        let mut letter = Letter {
            body: "Hello".into(),
            attachments: vec![mail_core::Attachment {
                name: "sample.bin".into(),
                bytes: vec![0, 255, 1, 128],
            }],
            ..Default::default()
        };
        db.store_letter(a.id, "INBOX", "19", &mut letter, true)
            .unwrap();
        let key = crate::threads::MessageKey {
            account: a.id,
            folder: "INBOX".into(),
            id: "19".into(),
        };
        db.store_remote_image(&key, "https://example.org/logo", &[1, 2, 3])
            .unwrap();
        drop(db);
        let mut db = Engine::open_at(dir.path()).unwrap();
        assert_eq!(
            db.saved_remote_images(&key).unwrap(),
            [("https://example.org/logo".into(), vec![1, 2, 3])]
        );
        db.download_letters(a.id, "INBOX", &["19".into()]).unwrap();
        let saved = db.letter(a.id, "INBOX", "19").unwrap();
        assert!(saved.warning.is_none());
        assert_eq!(
            saved.value.attachments[0].bytes,
            letter.attachments[0].bytes
        );
        db.index_messages(a.id, "INBOX", &[], true).unwrap();
        db.store_letter(a.id, "INBOX", "19", &mut letter, true)
            .unwrap();
        assert!(db.saved_letter(a.id, "INBOX", "19").unwrap().is_none());
        assert!(db.saved_remote_images(&key).unwrap().is_empty());
        assert_eq!(
            db.db
                .query_row("SELECT count(*) FROM letter_files", [], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            0
        );
    }
}
