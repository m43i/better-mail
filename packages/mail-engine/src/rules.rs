//! Incoming mail rules file conversations on this device. Rules run in creation order.
mod conditions;
mod evaluation;
use crate::{Engine, threads::Pile};
pub use conditions::{Comparison, Condition, Field};
pub(super) use evaluation::{Incoming, apply, prepare_bodies};
use lettre::{Address, message::Mailboxes};
use mail_core::{Folder, MailError, Result, Uuid, service};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Destination {
    ReplyLater,
    SetAside,
    Feed,
    PaperTrail,
}

impl Destination {
    pub fn pile(self) -> Pile {
        match self {
            Self::ReplyLater => Pile::ReplyLater,
            Self::SetAside => Pile::SetAside,
            Self::Feed => Pile::Feed,
            Self::PaperTrail => Pile::PaperTrail,
        }
    }
    fn key(self) -> &'static str {
        self.pile().key()
    }
    fn from_key(key: &str) -> Self {
        match Pile::from_key(key) {
            Pile::ReplyLater => Self::ReplyLater,
            Pile::Feed => Self::Feed,
            Pile::PaperTrail => Self::PaperTrail,
            _ => Self::SetAside,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FilingRule {
    pub id: Uuid,
    pub account: Option<Uuid>,
    /// An exact address or domain. A leading @ on a domain is optional.
    pub sender: String,
    /// Case-insensitive substring. When both conditions are supplied they must both match.
    pub subject: String,
    /// Alternative groups. All tests within one group must match.
    pub groups: Vec<Vec<Condition>>,
    pub tags: Vec<Uuid>,
    /// Leave the conversation in its current place when only attaching tags.
    pub tag_only: bool,
    pub destination: Destination,
    pub enabled: bool,
}

impl Default for FilingRule {
    fn default() -> Self {
        Self {
            id: Uuid::new_v4(),
            account: None,
            sender: String::new(),
            subject: String::new(),
            groups: Vec::new(),
            tags: Vec::new(),
            tag_only: false,
            destination: Destination::SetAside,
            enabled: true,
        }
    }
}

impl FilingRule {
    /// Seed a new account-scoped rule from the displayed sender of an existing message.
    pub fn from_message(account: Uuid, sender: &str) -> Self {
        let address = sender
            .parse::<Mailboxes>()
            .ok()
            .and_then(|m| m.into_iter().next())
            .map(|m| m.email.to_string())
            .unwrap_or_default();
        Self {
            account: Some(account),
            sender: address,
            ..Self::default()
        }
    }

    fn normalized(&self) -> Result<Self> {
        let sender = self.sender.trim().trim_start_matches('@').to_lowercase();
        let subject = self.subject.trim().to_owned();
        if sender.is_empty() && subject.is_empty() && self.groups.is_empty() {
            return Err(MailError::Invalid(
                "Add at least one filing condition.".into(),
            ));
        }
        if !sender.is_empty() {
            let probe = if sender.contains('@') {
                sender.clone()
            } else {
                format!("user@{sender}")
            };
            if probe.parse::<Address>().is_err() || sender.chars().any(char::is_whitespace) {
                return Err(MailError::Invalid(
                    "Enter a complete email address or domain.".into(),
                ));
            }
        }
        for group in &self.groups {
            if group.is_empty() {
                return Err(MailError::Invalid("Add a condition to every group.".into()));
            }
            for term in group {
                term.check()?;
            }
        }
        if self.tag_only && self.tags.is_empty() {
            return Err(MailError::Invalid(
                "Choose a tag or filing destination.".into(),
            ));
        }
        let mut tags = self.tags.clone();
        tags.sort_unstable();
        tags.dedup();
        Ok(Self {
            sender,
            subject,
            tags,
            ..self.clone()
        })
    }

    /// Convert legacy sender and subject restrictions into equivalent conditions.
    pub fn condition_groups(&self) -> Vec<Vec<Condition>> {
        let mut required = Vec::new();
        if !self.sender.is_empty() {
            let sender = self.sender.trim().trim_start_matches('@');
            let field = if sender.contains('@') {
                Field::Sender
            } else {
                Field::SenderDomain
            };
            required.push(Condition::new(field, Comparison::Equals, sender));
        }
        if !self.subject.is_empty() {
            required.push(Condition::new(
                Field::Subject,
                Comparison::Contains,
                &self.subject,
            ));
        }
        if self.groups.is_empty() {
            return vec![required];
        }
        self.groups
            .iter()
            .map(|g| required.iter().chain(g).cloned().collect())
            .collect()
    }
}

impl Engine {
    pub fn filing_rules(&self) -> Result<Vec<FilingRule>> {
        list(&self.db)
    }
    pub fn save_filing_rule(&self, rule: &FilingRule) -> Result<()> {
        let rule = rule.normalized()?;
        let tx = self
            .db
            .unchecked_transaction()
            .map_err(service("Save filing rule"))?;
        tx.execute(
            "INSERT INTO filing_rules(id,account,sender,subject,destination,enabled) VALUES(?,?,?,?,?,?)
             ON CONFLICT(id) DO UPDATE SET account=excluded.account,sender=excluded.sender,
                subject=excluded.subject,destination=excluded.destination,enabled=excluded.enabled",
            params![rule.id.to_string(),rule.account.map(|id|id.to_string()),rule.sender,rule.subject,
                rule.destination.key(),rule.enabled],
        ).map_err(service("Save filing rule"))?;
        let id = rule.id.to_string();
        tx.execute("INSERT INTO filing_conditions(rule,groups_json,tag_only) VALUES(?,?,?)
                ON CONFLICT(rule) DO UPDATE SET groups_json=excluded.groups_json,tag_only=excluded.tag_only",
                params![id,serde_json::to_string(&rule.groups).map_err(service("Filing conditions"))?,rule.tag_only]).map_err(service("Save filing conditions"))?;
        tx.execute("DELETE FROM filing_tags WHERE rule=?", [&id])
            .map_err(service("Save rule tags"))?;
        for tag in rule.tags {
            tx.execute(
                "INSERT INTO filing_tags(rule,tag) VALUES(?,?)",
                params![id, tag.to_string()],
            )
            .map_err(service("Save rule tag"))?;
        }
        tx.commit().map_err(service("Save filing rule"))
    }
    pub fn remove_filing_rule(&self, id: Uuid) -> Result<()> {
        self.db
            .execute("DELETE FROM filing_rules WHERE id=?", [id.to_string()])
            .map_err(service("Remove filing rule"))?;
        Ok(())
    }
}

fn list(db: &Connection) -> Result<Vec<FilingRule>> {
    let mut stmt = db
        .prepare(
            "SELECT r.id,r.account,r.sender,r.subject,r.destination,r.enabled,coalesce(c.groups_json,'[]'),coalesce(c.tag_only,0),
            (SELECT json_group_array(tag) FROM filing_tags WHERE rule=r.id)
            FROM filing_rules r LEFT JOIN filing_conditions c ON c.rule=r.id ORDER BY r.rowid",
        )
        .map_err(service("Filing rules"))?;
    let mut rows = stmt.query([]).map_err(service("Filing rules"))?;
    let mut results = Vec::new();
    while let Some(row) = rows.next().map_err(service("Filing rules"))? {
        let id: String = row.get(0).map_err(service("Filing rules"))?;
        let account: Option<String> = row.get(1).map_err(service("Filing rules"))?;
        let destination: String = row.get(4).map_err(service("Filing rules"))?;
        results.push(FilingRule {
            id: id.parse().map_err(service("Rule ID"))?,
            account: account
                .map(|id| id.parse())
                .transpose()
                .map_err(service("Account ID"))?,
            sender: row.get(2).map_err(service("Filing rules"))?,
            subject: row.get(3).map_err(service("Filing rules"))?,
            groups: serde_json::from_str(
                &row.get::<_, String>(6).map_err(service("Filing rules"))?,
            )
            .map_err(service("Filing conditions"))?,
            tag_only: row.get(7).map_err(service("Filing rules"))?,
            tags: serde_json::from_str(&row.get::<_, String>(8).map_err(service("Filing rules"))?)
                .map_err(service("Filing tags"))?,
            destination: Destination::from_key(&destination),
            enabled: row.get(5).map_err(service("Filing rules"))?,
        });
    }
    Ok(results)
}

/// Stores created before Feed and Paper Trail restrict rule destinations with a CHECK constraint.
/// Rebuild that table once, keeping row order because the first matching rule wins.
pub(super) fn migrate(db: &Connection) -> Result<()> {
    let schema: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name='filing_rules'",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(service("Filing rules"))?;
    if schema.is_none_or(|sql| sql.contains("'paper'")) {
        return Ok(());
    }
    db.execute_batch(
        "BEGIN IMMEDIATE;
        CREATE TABLE filing_rules_next(
            id TEXT NOT NULL PRIMARY KEY, account TEXT REFERENCES accounts(id) ON DELETE CASCADE,
            sender TEXT NOT NULL, subject TEXT NOT NULL,
            destination TEXT NOT NULL CHECK(destination IN ('later','aside','feed','paper')), enabled INTEGER NOT NULL);
        INSERT INTO filing_rules_next(rowid,id,account,sender,subject,destination,enabled)
            SELECT rowid,id,account,sender,subject,destination,enabled FROM filing_rules;
        DROP TABLE filing_rules;
        ALTER TABLE filing_rules_next RENAME TO filing_rules;
        COMMIT;",
    )
    .map_err(|e| {
        let _ = db.execute_batch("ROLLBACK");
        service("Filing rules")(e)
    })
}

/// Whether this folder is the account's inbox.
pub(super) fn is_inbox(tx: &Connection, account: Uuid, folder: &str) -> Result<bool> {
    if folder.eq_ignore_ascii_case("INBOX") {
        return Ok(true);
    }
    let data: Option<Vec<u8>> = tx.query_row("SELECT data FROM cache WHERE account=? AND kind='folders' AND folder='' AND resource=''", [account.to_string()], |r|r.get(0))
        .optional().map_err(service("Inbox folder"))?;
    let Some(data) = data else {
        return Ok(false);
    };
    let folders: Vec<Folder> = serde_json::from_slice(&data).map_err(service("Inbox folder"))?;
    Ok(folders.iter().any(|f| f.inbox && f.id == folder))
}

/// IMAP and Gmail have a well-known inbox. Graph and EWS return opaque folder IDs.
pub(super) fn for_inbox(tx: &Connection, account: Uuid, folder: &str) -> Result<Vec<FilingRule>> {
    let mut rules = list(tx)?;
    rules.retain(|r| {
        r.enabled && (!r.tag_only || !r.tags.is_empty()) && r.account.is_none_or(|a| a == account)
    });
    if !rules.is_empty() && !is_inbox(tx, account, folder)? {
        rules.clear();
    }
    for rule in &mut rules {
        rule.groups = rule.condition_groups();
        rule.sender.clear();
        rule.subject.clear();
    }
    Ok(rules)
}

#[cfg(test)]
mod tests;
