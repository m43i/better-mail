//! Durable, independent checkpoints for importing every selectable folder into local storage.
use crate::Engine;
use mail_core::{Folder, MailError, Result, Uuid, service};
use rusqlite::{OptionalExtension, params};
use std::collections::HashSet;

pub(super) const PROGRESS_SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS history_progress(
        id INTEGER PRIMARY KEY CHECK(id=1), saved INTEGER NOT NULL, pending INTEGER NOT NULL);
    INSERT OR IGNORE INTO history_progress SELECT 1,0,count(*) FROM history_bodies;
    CREATE TRIGGER IF NOT EXISTS history_body_queued AFTER INSERT ON history_bodies BEGIN
        UPDATE history_progress SET pending=pending+1 WHERE id=1;
    END;
    CREATE TRIGGER IF NOT EXISTS history_body_removed AFTER DELETE ON history_bodies BEGIN
        UPDATE history_progress SET pending=pending-1 WHERE id=1;
    END;
    CREATE INDEX IF NOT EXISTS folder_body_batch ON history_bodies(account,folder,touched);";

/// Remembers that a folder was once scanned to its oldest message, until a message Focus keeps
/// moves into it. `done` resets on every recheck, and an empty folder never gets an anchor.
pub(super) fn migrate_scanned(db: &rusqlite::Connection) -> Result<()> {
    let exists =
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('history_folders') WHERE name='scanned')";
    if db
        .query_row(exists, [], |row| row.get(0))
        .map_err(service("Mail history"))?
    {
        return Ok(());
    }
    db.execute_batch(
        "ALTER TABLE history_folders ADD COLUMN scanned INTEGER NOT NULL DEFAULT 0;
        UPDATE history_folders SET scanned=1 WHERE done=1 OR anchor IS NOT NULL;",
    )
    .map_err(service("Mail history"))
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
pub struct HistoryProgress {
    pub saved: i64,
    pub pending: i64,
    pub folders_checked: i64,
    pub folders: i64,
}

impl HistoryProgress {
    pub fn total(self) -> i64 {
        self.saved + self.pending
    }
}

pub struct HistoryJob {
    pub account: Uuid,
    pub folder: String,
    cursor: Option<String>,
    pub ready_at: i64,
    body: Option<String>,
    anchor: Option<String>,
}

impl HistoryJob {
    pub fn is_discovery(&self) -> bool {
        self.body.is_none()
    }
}

// Graph and Gmail return HTTP 410 or 400 when they no longer accept a page token.
fn expired_cursor(error: &MailError) -> bool {
    match error {
        MailError::StaleMailbox => true,
        MailError::Service {
            service: "Mail service",
            message,
        } => matches!(message.split_whitespace().next(), Some("400" | "410")),
        _ => false,
    }
}

impl Engine {
    pub fn history_progress(&self) -> Result<HistoryProgress> {
        self.db
            .query_row(
                "SELECT saved,pending,
            (SELECT count(*) FROM history_folders WHERE done=1),
            (SELECT count(*) FROM history_folders) FROM history_progress WHERE id=1",
                [],
                |row| {
                    Ok(HistoryProgress {
                        saved: row.get(0)?,
                        pending: row.get(1)?,
                        folders_checked: row.get(2)?,
                        folders: row.get(3)?,
                    })
                },
            )
            .map_err(service("Mail history progress"))
    }

    /// Whether the latest scan of this folder is complete, so its local index holds every
    /// older message. While a scan catches up, listings page from the provider.
    pub(crate) fn history_imported(&self, account: Uuid, folder: &str) -> Result<bool> {
        self.db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM history_folders
                    WHERE account=? AND folder=? AND done=1 AND anchor IS NOT NULL)",
                params![account.to_string(), folder],
                |row| row.get(0),
            )
            .map_err(service("Mail history"))
    }

    /// The accounts whose every known folder has been scanned to its oldest message at least
    /// once, so the local index knows all their mail. Rechecking a folder for newer mail or
    /// downloading bodies doesn't take an account off the list. Read it before the snapshot it
    /// vouches for.
    pub fn indexed_accounts(&self) -> Result<HashSet<Uuid>> {
        self.db
            .prepare_cached(
                "SELECT account FROM history_folders GROUP BY account HAVING min(scanned)=1",
            )
            .map_err(service("Mail history"))?
            .query_map([], |row| row.get::<_, String>(0))
            .map_err(service("Mail history"))?
            .map(|owner| {
                Uuid::parse_str(&owner.map_err(service("Mail history"))?)
                    .map_err(service("Mail history"))
            })
            .collect()
    }

    pub fn finish_history_if_idle(&self) -> Result<()> {
        self.db
            .execute(
                "UPDATE history_progress SET saved=0 WHERE id=1 AND pending=0 AND saved!=0
            AND NOT EXISTS(SELECT 1 FROM history_folders WHERE done=0)",
                [],
            )
            .map_err(service("Mail history progress"))?;
        Ok(())
    }

    /// Reopen completed folders. An interrupted scan finishes from its cursor, then checks the head.
    pub fn catch_up_on_open(&self) -> Result<()> {
        self.finish_history_if_idle()?;
        self.db
            .execute(
                "UPDATE history_folders SET recheck=(cursor IS NOT NULL),touched=0,done=0",
                [],
            )
            .map_err(service("Mail history"))?;
        Ok(())
    }

    /// A visible page and the background importer share one queue. Folder discovery
    /// starts the worker; seeing uncached mail wakes it again after a completed scan.
    pub fn catch_up_folder(
        &self,
        account: Uuid,
        folder: &str,
        items: &[mail_core::Summary],
    ) -> Result<bool> {
        if items.is_empty() {
            return Ok(false);
        }
        let ids = items.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        Ok(self.queue_bodies(account, folder, &ids)? > 0)
    }

    fn queue_bodies(&self, account: Uuid, folder: &str, ids: &[String]) -> Result<usize> {
        let pending = serde_json::to_string(ids).map_err(service("Mail history"))?;
        self.db.execute("INSERT OR IGNORE INTO history_bodies(account,folder,remote,touched)
            SELECT m.account,m.folder,m.remote,0 FROM json_each(?3) j JOIN thread_messages m
            ON m.account=?1 AND m.folder=?2 AND m.remote=j.value JOIN history_folders f ON f.account=m.account AND f.folder=m.folder
            WHERE NOT EXISTS(SELECT 1 FROM cache c WHERE c.account=m.account AND c.folder=m.folder
                AND c.kind='letter' AND c.resource=m.remote AND json_type(c.data,'$.html') IS NOT NULL)",
            params![account.to_string(),folder,pending]).map_err(service("Mail history"))
    }

    /// Call with the complete result of a successful provider folder listing.
    pub fn discover_history(&mut self, account: Uuid, folders: &[Folder]) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(service("Mail history"))?;
        let owner = account.to_string();
        let ids: Vec<_> = folders.iter().map(|f| &f.id).collect();
        let json = serde_json::to_string(&ids).map_err(service("Mail history"))?;
        tx.execute("DELETE FROM history_folders WHERE account=? AND folder NOT IN (SELECT value FROM json_each(?))",params![owner,json]).map_err(service("Mail history"))?;
        for folder in folders
            .iter()
            .filter(|f| f.inbox)
            .chain(folders.iter().filter(|f| !f.inbox))
        {
            tx.execute(
                "INSERT OR IGNORE INTO history_folders(account,folder) VALUES(?,?)",
                params![owner, folder.id],
            )
            .map_err(service("Mail history"))?;
        }
        tx.commit().map_err(service("Mail history"))
    }

    pub fn next_history_job(&self) -> Result<Option<HistoryJob>> {
        // Find the first item in each queue using its own ordering. A future retry
        // never prevents discovery or downloads that can run now.
        self.db.query_row("WITH scan AS (
            SELECT account,folder,cursor,touched,NULL AS body,anchor FROM history_folders
            WHERE done=0 ORDER BY touched,rowid LIMIT 1), download AS (
            SELECT account,folder,NULL AS cursor,touched,remote AS body,NULL AS anchor
            FROM history_bodies ORDER BY touched,rowid LIMIT 1)
            SELECT * FROM (SELECT * FROM scan UNION ALL SELECT * FROM download)
            ORDER BY CASE WHEN touched>?1 THEN 2 WHEN body IS NULL THEN 0 ELSE 1 END,touched LIMIT 1",
            [chrono::Utc::now().timestamp_millis()],|row|{
                let owner:String=row.get(0)?;
                Ok((owner,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?,row.get(5)?))
            }).optional().map_err(service("Mail history"))?.map(|(owner,folder,cursor,ready_at,body,anchor)|Ok(HistoryJob{
                account:Uuid::parse_str(&owner).map_err(service("Mail history"))?,folder,cursor,ready_at,body,anchor,
            })).transpose()
    }

    /// Discover a page of missing IDs or save a batch of discovered messages.
    pub fn import_history_page(&mut self, job: &HistoryJob) -> Result<()> {
        self.import_history_with_progress(job, |_| {})
    }

    pub fn import_history_with_progress(
        &mut self,
        job: &HistoryJob,
        mut report: impl FnMut(HistoryProgress),
    ) -> Result<()> {
        if job.body.is_some() {
            let ids=self.db.prepare_cached("SELECT remote FROM history_bodies WHERE account=?1 AND folder=?2 AND touched<=?3 ORDER BY touched,rowid LIMIT ?4")
                .map_err(service("Mail history"))?.query_map(params![job.account.to_string(),job.folder,job.ready_at.max(chrono::Utc::now().timestamp_millis()),mail_core::PAGE_SIZE as i64],|r|r.get(0))
                .map_err(service("Mail history"))?.collect::<rusqlite::Result<Vec<String>>>().map_err(service("Mail history"))?;
            let missing = self.missing_letters(job.account, &job.folder, &ids)?;
            let mut mailbox = if missing.is_empty() {
                None
            } else {
                Some(self.mailbox(job.account)?)
            };
            let mut last_report = None;
            for id in ids {
                if let Some(mailbox) = &mut mailbox
                    && missing.contains(&id)
                    && self
                        .download_body(&mut **mailbox, job.account, &job.folder, &id)
                        .is_err()
                {
                    self.db.execute("UPDATE history_bodies SET touched=? WHERE account=? AND folder=? AND remote=?",
                        params![chrono::Utc::now().timestamp_millis()+300_000, job.account.to_string(), job.folder, id])
                        .map_err(service("Mail history"))?;
                    break;
                }
                // A stored letter dequeues itself atomically. Retire a disappeared
                // server message or a body already stored by the interactive reader.
                self.db
                    .execute(
                        "DELETE FROM history_bodies WHERE account=? AND folder=? AND remote=?",
                        params![job.account.to_string(), job.folder, id],
                    )
                    .map_err(service("Mail history"))?;
                if last_report.is_none_or(|t: std::time::Instant| {
                    t.elapsed() >= std::time::Duration::from_millis(150)
                }) {
                    report(self.history_progress()?);
                    last_report = Some(std::time::Instant::now());
                }
            }
            return Ok(());
        }
        let mut mailbox = self.mailbox(job.account)?;
        let page =
            match mailbox.history_page(&job.folder, job.cursor.as_deref(), job.anchor.as_deref()) {
                Err(error) if job.cursor.is_some() && expired_cursor(&error) => {
                    self.history_checkpoint(
                        job,
                        None,
                        false,
                        chrono::Utc::now().timestamp_millis(),
                    )?;
                    return Err(MailError::StaleMailbox);
                }
                result => result?,
            };
        if page.next.is_some() && page.next == job.cursor {
            self.history_checkpoint(
                job,
                None,
                false,
                chrono::Utc::now().timestamp_millis() + 300_000,
            )?;
            return Err(MailError::StaleMailbox);
        }
        self.index_messages(job.account, &job.folder, &page.messages, false)?;
        let head = page.messages.first().map(|m| m.id.clone());
        let ids = page.messages.into_iter().map(|m| m.id).collect::<Vec<_>>();
        self.queue_bodies(job.account, &job.folder, &ids)?;
        self.finish_scan_page(job, page.next.as_deref(), head.as_deref())
    }

    /// Records one scanned page of a folder, its newest message `head` and where the scan goes
    /// on, or that it reached the oldest message when `next` is `None`.
    pub(crate) fn finish_scan_page(
        &self,
        job: &HistoryJob,
        next: Option<&str>,
        head: Option<&str>,
    ) -> Result<()> {
        // Publish the new anchor only after the whole scan is committed. A relaunch
        // midway through a scan can therefore never skip an older, unfinished page.
        self.db
            .execute(
                "UPDATE history_folders SET cursor=?1,
            anchor=CASE WHEN ?1 IS NULL THEN coalesce(scan_head,?2,anchor) ELSE anchor END,
            scan_head=CASE WHEN ?1 IS NULL THEN NULL ELSE coalesce(scan_head,?2) END,
            scanned=(scanned OR (?1 IS NULL AND recheck=0)),done=(?1 IS NULL AND recheck=0), recheck=(?1 IS NOT NULL AND recheck!=0),touched=?3
            WHERE account=?4 AND folder=?5 AND done=0 AND cursor IS ?6",
                params![
                    next,
                    head,
                    chrono::Utc::now().timestamp_millis(),
                    job.account.to_string(),
                    job.folder,
                    job.cursor
                ],
            )
            .map_err(service("Mail history"))?;
        Ok(())
    }

    pub fn postpone_history(&self, job: &HistoryJob, until: i64) -> Result<()> {
        if job.body.is_some() {
            self.db
                .execute(
                    "UPDATE history_bodies SET touched=? WHERE account=? AND folder=? AND touched<=?",
                    params![until, job.account.to_string(), job.folder, chrono::Utc::now().timestamp_millis()],
                )
                .map_err(service("Mail history"))?;
            Ok(())
        } else {
            self.history_checkpoint(job, job.cursor.as_deref(), false, until)
        }
    }
    fn history_checkpoint(
        &self,
        job: &HistoryJob,
        cursor: Option<&str>,
        done: bool,
        touched: i64,
    ) -> Result<()> {
        self.db.execute("UPDATE history_folders SET cursor=?1,done=?2,touched=?3, scan_head=CASE WHEN ?1 IS NULL THEN NULL ELSE scan_head END WHERE account=?4 AND folder=?5 AND done=0 AND cursor IS ?6",
            params![cursor,done,touched,job.account.to_string(),job.folder,job.cursor]).map_err(service("Mail history"))?;
        Ok(())
    }
}
