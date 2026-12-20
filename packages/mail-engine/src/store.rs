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
        // WAL lets the reader and list views read while history downloads write. NORMAL
        // syncing is durable across application crashes; only power loss can drop the last
        // commits, which the next sync downloads again.
        db.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get::<_, String>(0))
            .map_err(service("Account store"))?;
        db.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")
            .map_err(service("Account store"))?;
        let version = |db: &Connection| {
            db.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .map_err(service("Account store"))
        };
        if version(&db)? != 11 {
            let tx =
                rusqlite::Transaction::new_unchecked(&db, rusqlite::TransactionBehavior::Immediate)
                    .map_err(service("Account store"))?;
            let current = version(&tx)?;
            if !(0..=11).contains(&current) {
                return Err(MailError::Invalid(
                    "This mail store requires a newer version of Better Mail.".into(),
                ));
            }
            if current == 0 {
                Self::initialize(&tx)?;
            }
            if current < 2 {
                // Older stores share the folder queue and keep their in-progress cursors.
                if !tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('history_folders') WHERE name='anchor')",[],|row|row.get::<_,bool>(0)).map_err(service("Mail history"))? {
                    tx.execute_batch("ALTER TABLE history_folders ADD COLUMN anchor TEXT;
                        ALTER TABLE history_folders ADD COLUMN scan_head TEXT;
                        ALTER TABLE history_folders ADD COLUMN recheck INTEGER NOT NULL DEFAULT 0;").map_err(service("Mail history"))?;
                }
            }
            if current < 3 {
                tx.execute_batch("CREATE INDEX IF NOT EXISTS unread_by_mailbox ON thread_messages(account,folder,thread)
                    WHERE json_extract(CAST(data AS TEXT),'$.read')=0;")
                    .map_err(service("Unread inbox index"))?;
                tx.pragma_update(None, "user_version", 3)
                    .map_err(service("Account store"))?;
            }
            if current < 4 {
                tx.execute_batch(crate::history::PROGRESS_SCHEMA)
                    .map_err(service("Mail history progress"))?;
                tx.pragma_update(None, "user_version", 4)
                    .map_err(service("Account store"))?;
            }
            if current < 5 {
                // Stores created before provider address books and place maps gain their tables.
                tx.execute_batch(crate::contacts::address_book::SCHEMA)
                    .map_err(service("Address book"))?;
                tx.execute_batch(crate::places::SCHEMA)
                    .map_err(service("Places"))?;
                tx.pragma_update(None, "user_version", 5)
                    .map_err(service("Account store"))?;
            }
            if current < 6 {
                // Contacts saved on this device gain the rest of their card.
                if !tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('contacts') WHERE name='card')",[],|row|row.get::<_,bool>(0)).map_err(service("Contacts"))? {
                    tx.execute_batch("ALTER TABLE contacts ADD COLUMN card TEXT;")
                        .map_err(service("Contacts"))?;
                }
                tx.pragma_update(None, "user_version", 6)
                    .map_err(service("Account store"))?;
            }
            if current < 7 {
                crate::contacts::migrate(&tx)?;
                crate::rules::migrate(&tx)?;
                tx.pragma_update(None, "user_version", 7)
                    .map_err(service("Account store"))?;
            }
            if current < 8 {
                tx.execute_batch(crate::reminders::SCHEMA)
                    .map_err(service("Reminders"))?;
                tx.pragma_update(None, "user_version", 8)
                    .map_err(service("Account store"))?;
            }
            if current < 10 {
                // Focus lists starred mail from every folder, and Gmail changes reach every
                // label's copy; the indexes keep both lookups small. Version 9 grew while it
                // was developed, so stores already at 9 run these repeatable steps again.
                tx.execute_batch(crate::threads::FOCUS_INDEXES)
                    .map_err(service("Focus indexes"))?;
                crate::history::migrate_scanned(&tx)?;
                tx.pragma_update(None, "user_version", 10)
                    .map_err(service("Account store"))?;
            }
            if current < 11 {
                crate::comeback::migrate(&tx)?;
                tx.pragma_update(None, "user_version", 11)
                    .map_err(service("Account store"))?;
            }
            tx.commit().map_err(service("Account store"))?;
        }
        Ok(Self { db })
    }
    fn initialize(db: &Connection) -> Result<()> {
        db.execute_batch("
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
            CREATE TABLE IF NOT EXISTS letter_files (
                account TEXT NOT NULL, kind TEXT NOT NULL DEFAULT 'letter' CHECK(kind='letter'), folder TEXT NOT NULL,
                resource TEXT NOT NULL, position INTEGER NOT NULL, bytes BLOB NOT NULL,
                PRIMARY KEY(account,folder,resource,position),
                FOREIGN KEY(account,kind,folder,resource) REFERENCES cache(account,kind,folder,resource) ON DELETE CASCADE);
            CREATE TABLE IF NOT EXISTS meeting_indexed_accounts (account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE);
            CREATE TABLE IF NOT EXISTS meeting_requests (
                account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE, id TEXT NOT NULL,
                sequence INTEGER NOT NULL, stamp TEXT NOT NULL, cancelled INTEGER NOT NULL, decision TEXT, sending INTEGER,
                request BLOB NOT NULL, PRIMARY KEY(account,id));
            CREATE TABLE IF NOT EXISTS remote_images (
                account TEXT NOT NULL, kind TEXT NOT NULL DEFAULT 'letter' CHECK(kind='letter'), folder TEXT NOT NULL,
                resource TEXT NOT NULL, url TEXT NOT NULL, bytes BLOB NOT NULL,
                PRIMARY KEY(account,folder,resource,url),
                FOREIGN KEY(account,kind,folder,resource) REFERENCES cache(account,kind,folder,resource) ON DELETE CASCADE);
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
            id TEXT PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL COLLATE NOCASE UNIQUE, card TEXT);
            CREATE TABLE IF NOT EXISTS hidden_correspondents (email TEXT PRIMARY KEY COLLATE NOCASE);")
            .map_err(service("Contacts"))?;
        db.execute_batch(include_str!("threads.sql"))
            .map_err(service("Conversations"))?;
        crate::tags::migrate(db)?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS filing_conditions(
            rule TEXT PRIMARY KEY REFERENCES filing_rules(id) ON DELETE CASCADE,
            groups_json TEXT NOT NULL,tag_only INTEGER NOT NULL);
            CREATE TABLE IF NOT EXISTS filing_tags(rule TEXT NOT NULL REFERENCES filing_rules(id) ON DELETE CASCADE,
                tag TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE, PRIMARY KEY(rule,tag));
            CREATE TABLE IF NOT EXISTS pending_filing(account TEXT NOT NULL,folder TEXT NOT NULL,remote TEXT NOT NULL,initial_pile TEXT,
                PRIMARY KEY(account,folder,remote), FOREIGN KEY(account,folder,remote) REFERENCES thread_messages(account,folder,remote) ON DELETE CASCADE);")
            .map_err(service("Filing rules"))?;
        db.execute_batch(crate::contacts::recipients::SCHEMA)
            .map_err(service("Recipient history"))?;
        db.execute_batch("CREATE INDEX IF NOT EXISTS filed_threads ON threads(id) WHERE pile!='inbox'; CREATE INDEX IF NOT EXISTS folder_timeline ON thread_messages(account,folder,json_extract(data,'$.received_at_ms') DESC,remote); CREATE TABLE IF NOT EXISTS history_folders(account TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE, folder TEXT NOT NULL, cursor TEXT, done INTEGER NOT NULL DEFAULT 0, touched INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(account,folder));").map_err(service("Mail history"))?;
        db.execute_batch("CREATE TABLE IF NOT EXISTS history_bodies(account TEXT NOT NULL,folder TEXT NOT NULL,remote TEXT NOT NULL,touched INTEGER NOT NULL,
            PRIMARY KEY(account,folder,remote), FOREIGN KEY(account,folder) REFERENCES history_folders(account,folder) ON DELETE CASCADE,
            FOREIGN KEY(account,folder,remote) REFERENCES thread_messages(account,folder,remote) ON DELETE CASCADE);
            CREATE INDEX IF NOT EXISTS history_body_retry ON history_bodies(touched);").map_err(service("Mail history"))?;
        Ok(())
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
        tx.commit().map_err(service("Account store"))?;
        crate::sessions::forget(id);
        Ok(())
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
