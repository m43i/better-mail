//! Local working copies are autosaved even while offline. Explicit Save as draft
//! also files a native copy in the account's chosen mailbox.
use crate::Engine;
use mail_core::{Draft, RemoteDraft, Result, SpecialFolder, Uuid, service};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DraftDestination {
    #[default]
    Device,
    Account,
    Folder(String),
}
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeleteBehavior {
    #[default]
    Trash,
    Archive,
    Permanent,
}
#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailboxOptions {
    pub drafts: DraftDestination,
    pub delete: DeleteBehavior,
}

impl Engine {
    pub fn open_server_draft(
        &mut self,
        account: Uuid,
        folder: &str,
        message: &str,
    ) -> Result<(Uuid, Draft)> {
        let existing: Option<String> = self.db.query_row(
            "SELECT local FROM draft_copies WHERE owner=?1 AND account=?1 AND folder=?2 AND remote=?3",
            params![account.to_string(),folder,message],
            |r|r.get(0),
        ).optional().map_err(service("Drafts"))?;
        if let Some(existing) = existing {
            let id = Uuid::parse_str(&existing).map_err(service("Draft ID"))?;
            let draft = self
                .draft(account, id)?
                .ok_or(mail_core::MailError::StaleMailbox)?;
            return Ok((id, draft));
        }
        let mut mailbox = self.mailbox(account)?;
        let handle = mailbox.draft_handle(folder, message)?;
        let draft = mailbox.read(folder, message)?.into_draft();
        let id = Uuid::new_v4();
        let tx = self
            .db
            .unchecked_transaction()
            .map_err(service("Open server draft"))?;
        self.save_draft(account, id, &draft)?;
        tx.execute("INSERT INTO draft_copies(account,owner,local,folder,remote,handle) VALUES(?1,?1,?2,?3,?4,?5)",
            params![account.to_string(),id.to_string(),folder,message,handle]).map_err(service("Open server draft"))?;
        tx.commit().map_err(service("Open server draft"))?;
        Ok((id, draft))
    }

    pub fn search_drafts(
        &self,
        account: Uuid,
        query: &mail_core::MailSearch,
    ) -> Result<Vec<(Uuid, String)>> {
        let email = self.account(account)?.email;
        if !query.accepts_account(&email) {
            return Ok(Vec::new());
        }
        // Project headers and text in SQLite so searching does not load attachment bytes.
        let mut stmt=self.db.prepare(
            "SELECT d.id,d.subject,json_extract(CAST(d.draft AS TEXT),'$.to'),json_extract(CAST(d.draft AS TEXT),'$.cc'),
             json_extract(CAST(d.draft AS TEXT),'$.bcc'),json_extract(CAST(d.draft AS TEXT),'$.body'),json_array_length(CAST(d.draft AS TEXT),'$.attachments'),a.modified
             FROM drafts d LEFT JOIN draft_activity a USING(account,id)
             WHERE d.account=? ORDER BY a.modified DESC,d.rowid DESC"
        ).map_err(service("Search drafts"))?;
        let rows = stmt
            .query_map([account.to_string()], |r| {
                let recipients = [r.get::<_, String>(2)?, r.get(3)?, r.get(4)?].join(", ");
                Ok((
                    mail_core::Summary {
                        id: r.get(0)?,
                        subject: r.get(1)?,
                        from: email.clone(),
                        to: recipients,
                        read: true,
                        has_attachments: Some(r.get::<_, i64>(6)? > 0),
                        received_at_ms: r.get(7)?,
                        ..Default::default()
                    },
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(service("Search drafts"))?;
        let mut results = Vec::new();
        for row in rows {
            let (summary, body) = row.map_err(service("Search drafts"))?;
            if query.matches_saved(&summary, "", &body) {
                results.push((
                    Uuid::parse_str(&summary.id).map_err(service("Draft ID"))?,
                    summary.subject,
                ));
            }
        }
        Ok(results)
    }

    pub fn file_draft(&mut self, account: Uuid, id: Uuid, draft: &Draft) -> Result<()> {
        self.save_draft(account, id, draft)?;
        let destination = self
            .mail_preferences()?
            .mailboxes
            .remove(&account.to_string())
            .unwrap_or_default()
            .drafts;
        let folder = match destination {
            DraftDestination::Device => return self.remove_draft_copies(account, id, None),
            DraftDestination::Account => self.special_folder(account, SpecialFolder::Drafts)?,
            DraftDestination::Folder(name) => name,
        };
        let raw = draft.draft_mime(&self.account(account)?.email)?.formatted();
        let mut mailbox = self.mailbox(account)?;
        let saved = mailbox.create_draft(&folder, &raw)?;
        if let Err(error) = self.db.execute(
            "INSERT INTO draft_copies(account,owner,local,folder,remote,handle) VALUES(?1,?1,?2,?3,?4,?5)",
            params![
                account.to_string(),
                id.to_string(),
                folder,
                saved.message,
                saved.handle
            ],
        ) {
            mailbox.discard_draft(&folder, &saved)?;
            return Err(service("Index server draft")(error));
        }
        let keep = self.db.last_insert_rowid();
        self.remove_draft_copies(account, id, Some(keep))
    }

    pub fn discard_saved_draft(&mut self, account: Uuid, id: Uuid) -> Result<()> {
        self.remove_draft_copies(account, id, None)?;
        self.clear_draft(account, id)
    }

    pub(super) fn remove_draft_copies(
        &mut self,
        owner: Uuid,
        id: Uuid,
        keep: Option<i64>,
    ) -> Result<()> {
        let mut query = self
            .db
            .prepare(
                "SELECT rowid, account, folder, remote, handle FROM draft_copies
             WHERE owner=? AND local=? AND rowid IS NOT ?",
            )
            .map_err(service("Server drafts"))?;
        let copies = query
            .query_map(params![owner.to_string(), id.to_string(), keep], |r| {
                let draft = RemoteDraft {
                    message: r.get(3)?,
                    handle: r.get(4)?,
                };
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    draft,
                ))
            })
            .and_then(|rows| rows.collect::<rusqlite::Result<Vec<_>>>())
            .map_err(service("Server drafts"))?;
        drop(query);
        for (row, owner, folder, draft) in copies {
            let account = Uuid::parse_str(&owner).map_err(service("Draft account"))?;
            self.mailbox(account)?.discard_draft(&folder, &draft)?;
            self.db
                .execute("DELETE FROM draft_copies WHERE rowid=?", [row])
                .map_err(service("Server drafts"))?;
        }
        Ok(())
    }

    pub fn known_draft_messages(
        &self,
        account: Uuid,
        folder: &str,
    ) -> Result<std::collections::HashSet<String>> {
        self.db
            .prepare("SELECT remote FROM draft_copies WHERE account=? AND folder=?")
            .and_then(|mut q| {
                q.query_map(params![account.to_string(), folder], |r| r.get(0))?
                    .collect()
            })
            .map_err(service("Server drafts"))
    }
}
