use crate::{Credentials, Engine};
use directories::ProjectDirs;
use keyring::Entry;
use mail_core::{Account, Draft, MailError, Result, Uuid, service};
use rusqlite::{Connection, OptionalExtension, params};
use std::path::Path;

pub(super) fn entry(id: Uuid) -> Result<Entry> {
    Entry::new("better-mail", &id.to_string()).map_err(service("System keyring"))
}
pub(super) fn account_key(id: Uuid) -> Result<orion::aead::SecretKey> {
    let secret = entry(id)?.get_secret().map_err(service("System keyring"))?;
    orion::aead::SecretKey::from_slice(&secret).map_err(service("Keyring credential"))
}
impl Engine {
    pub fn open() -> Result<Self> {
        let path = ProjectDirs::from("", "Better Mail", "better-mail").ok_or_else(|| {
            MailError::Invalid("Cannot locate the account data directory.".into())
        })?;
        Self::open_at(path.data_local_dir())
    }
    pub fn open_at(directory: &Path) -> Result<Self> {
        std::fs::create_dir_all(directory).map_err(service("Account directory"))?;
        let path = directory.join("mail.sqlite3");
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(&path)
                .map_err(service("Account store"))?;
        }
        let db = Connection::open(path).map_err(service("Account store"))?;
        db.execute_batch("PRAGMA foreign_keys=ON;
            CREATE TABLE IF NOT EXISTS accounts (id TEXT PRIMARY KEY, email TEXT NOT NULL COLLATE NOCASE UNIQUE, profile TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS calendar_versions(account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE, version TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS appointments(id TEXT PRIMARY KEY,data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS calendar_preferences(id INTEGER PRIMARY KEY CHECK(id=1),data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS mail_preferences(
                id INTEGER PRIMARY KEY CHECK(id=1),default_sender TEXT REFERENCES accounts(id) ON DELETE SET NULL,
                mark_read_on_open INTEGER NOT NULL DEFAULT 1);
            CREATE TABLE IF NOT EXISTS mail_options(
                id INTEGER PRIMARY KEY REFERENCES mail_preferences(id) ON DELETE CASCADE CHECK(id=1), data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS draft_copies(account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                owner TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,local TEXT NOT NULL,folder TEXT NOT NULL,remote TEXT NOT NULL,handle TEXT NOT NULL, UNIQUE(account,folder,remote));
            CREATE INDEX IF NOT EXISTS draft_copies_local ON draft_copies(owner,local);
            CREATE TABLE IF NOT EXISTS mailbox_options(account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS mail_signatures(
                account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE, signature TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS credentials (account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE, sealed BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS cache (
                account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                kind TEXT NOT NULL, folder TEXT NOT NULL, resource TEXT NOT NULL, data BLOB NOT NULL,
                UNIQUE(account,kind,folder,resource));
            CREATE TABLE IF NOT EXISTS drafts (account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE, id TEXT NOT NULL, subject TEXT NOT NULL, draft BLOB NOT NULL, PRIMARY KEY(account,id));").map_err(service("Account store"))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS draft_activity (
            account TEXT NOT NULL, id TEXT NOT NULL, modified INTEGER NOT NULL, PRIMARY KEY(account,id),
            FOREIGN KEY(account,id) REFERENCES drafts(account,id) ON DELETE CASCADE ON UPDATE CASCADE);
            CREATE TRIGGER IF NOT EXISTS draft_created AFTER INSERT ON drafts BEGIN
                INSERT OR REPLACE INTO draft_activity VALUES(NEW.account,NEW.id,unixepoch()*1000); END;
            CREATE TRIGGER IF NOT EXISTS draft_changed AFTER UPDATE ON drafts BEGIN
                INSERT OR REPLACE INTO draft_activity VALUES(NEW.account,NEW.id,unixepoch()*1000); END;")
            .map_err(service("Drafts"))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS contacts (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL COLLATE NOCASE UNIQUE);
            CREATE TABLE IF NOT EXISTS hidden_correspondents (email TEXT PRIMARY KEY COLLATE NOCASE);")
            .map_err(service("Contacts"))?;
        db.execute_batch(include_str!("threads.sql"))
            .map_err(service("Conversations"))?;
        crate::rules::migrate(&db)?;
        crate::tags::migrate(&db)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS filing_conditions(
            rule TEXT PRIMARY KEY REFERENCES filing_rules(id) ON DELETE CASCADE,
            groups_json TEXT NOT NULL,tag_only INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS filing_tags(rule TEXT NOT NULL REFERENCES filing_rules(id) ON DELETE CASCADE,
                tag TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE, PRIMARY KEY(rule,tag));
            CREATE TABLE IF NOT EXISTS pending_filing(account TEXT NOT NULL,folder TEXT NOT NULL,remote TEXT NOT NULL,initial_pile TEXT,
                PRIMARY KEY(account,folder,remote), FOREIGN KEY(account,folder,remote) REFERENCES thread_messages(account,folder,remote) ON DELETE CASCADE);")
            .map_err(service("Filing rules"))?;
        Ok(Self { db })
    }
    pub fn accounts(&self) -> Result<Vec<Account>> {
        let mut stmt = self
            .db
            .prepare("SELECT profile FROM accounts ORDER BY rowid")
            .map_err(service("Account store"))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(service("Account store"))?;
        rows.map(|row| {
            serde_json::from_str(&row.map_err(service("Account store"))?)
                .map_err(service("Account profile"))
        })
        .collect()
    }
    pub(super) fn account(&self, id: Uuid) -> Result<Account> {
        let data: String = self
            .db
            .query_row(
                "SELECT profile FROM accounts WHERE id=?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .map_err(service("Account store"))?;
        serde_json::from_str(&data).map_err(service("Account profile"))
    }
    pub(super) fn insert(&mut self, account: &Account, creds: &Credentials) -> Result<()> {
        let tx = self.db.transaction().map_err(service("Account store"))?;
        tx.execute(
            "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
            params![
                account.id.to_string(),
                account.email,
                serde_json::to_string(account).map_err(service("Account profile"))?
            ],
        )
        .map_err(service("Add account"))?;
        let secret = entry(account.id)?;
        let key = orion::aead::SecretKey::generate(32).map_err(service("Account key"))?;
        crate::credentials::write(&tx, account.id, &key, creds)?;
        secret
            .set_secret(key.unprotected_as_bytes())
            .map_err(service("System keyring"))?;
        if let Err(e) = tx.commit() {
            let _ = secret.delete_credential();
            return Err(service("Account store")(e));
        }
        Ok(())
    }
    pub fn remove(&mut self, id: Uuid) -> Result<()> {
        let tx = self.db.transaction().map_err(service("Account store"))?;
        tx.execute("DELETE FROM accounts WHERE id=?", [id.to_string()])
            .map_err(service("Account store"))?;
        match entry(id)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(e) => return Err(service("System keyring")(e)),
        }
        tx.commit().map_err(service("Account store"))
    }
    pub fn drafts(&self, account: Uuid) -> Result<Vec<(Uuid, String)>> {
        let mut stmt = self
            .db
            .prepare("SELECT id,subject FROM drafts WHERE account=? ORDER BY rowid DESC")
            .map_err(service("Drafts"))?;
        let rows = stmt
            .query_map([account.to_string()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(service("Drafts"))?;
        rows.map(|row| {
            let (id, subject) = row.map_err(service("Drafts"))?;
            Ok((Uuid::parse_str(&id).map_err(service("Draft ID"))?, subject))
        })
        .collect()
    }
    pub fn save_draft(&self, account: Uuid, id: Uuid, draft: &Draft) -> Result<()> {
        let data = serde_json::to_vec(draft).map_err(service("Draft"))?;
        self.db
            .execute(
                "INSERT OR REPLACE INTO drafts(account,id,subject,draft) VALUES(?,?,?,?)",
                params![account.to_string(), id.to_string(), draft.subject, data],
            )
            .map_err(service("Save draft"))?;
        Ok(())
    }
    /// Update an existing draft. A delayed autosave cannot recreate a sent or discarded draft.
    pub fn update_draft(&self, account: Uuid, id: Uuid, draft: &Draft) -> Result<()> {
        self.db
            .execute(
                "UPDATE drafts SET subject=?,draft=? WHERE account=? AND id=?",
                params![
                    draft.subject,
                    serde_json::to_vec(draft).map_err(service("Draft"))?,
                    account.to_string(),
                    id.to_string()
                ],
            )
            .map_err(service("Save draft"))?;
        Ok(())
    }
    pub fn change_draft_sender(&self, from: Uuid, to: Uuid, id: Uuid, draft: &Draft) -> Result<()> {
        let tx = self
            .db
            .unchecked_transaction()
            .map_err(service("Draft sender"))?;
        let changed = tx
            .execute(
                "UPDATE drafts SET account=?,subject=?,draft=? WHERE account=? AND id=?",
                params![
                    to.to_string(),
                    draft.subject,
                    serde_json::to_vec(draft).map_err(service("Draft"))?,
                    from.to_string(),
                    id.to_string()
                ],
            )
            .map_err(service("Draft sender"))?;
        if changed != 1 {
            return Err(MailError::Invalid("This draft has been removed.".into()));
        }
        tx.execute(
            "UPDATE draft_copies SET owner=? WHERE owner=? AND local=?",
            params![to.to_string(), from.to_string(), id.to_string()],
        )
        .map_err(service("Draft sender"))?;
        tx.commit().map_err(service("Draft sender"))
    }
    pub fn draft(&self, account: Uuid, id: Uuid) -> Result<Option<Draft>> {
        let data: Option<Vec<u8>> = self
            .db
            .query_row(
                "SELECT draft FROM drafts WHERE account=? AND id=?",
                params![account.to_string(), id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(service("Draft"))?;
        data.map(|bytes| serde_json::from_slice(&bytes).map_err(service("Draft")))
            .transpose()
    }
    pub fn clear_draft(&self, account: Uuid, id: Uuid) -> Result<()> {
        self.db
            .execute(
                "DELETE FROM drafts WHERE account=? AND id=?",
                params![account.to_string(), id.to_string()],
            )
            .map_err(service("Draft"))?;
        Ok(())
    }
}
