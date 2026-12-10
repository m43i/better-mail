//! Sender screening and per-sender routing on this device.
//!
//! An account opts in to screening. Afterwards a conversation started by an unfamiliar sender
//! waits in the Screener until the user decides where that sender's mail belongs. Decisions are
//! remembered per address across accounts and also route new conversations from accounts that do
//! not screen. Nothing here changes, moves or deletes a server message; screened-out mail stays
//! indexed and can be screened back in.
use crate::{Engine, threads::Pile};
use lettre::message::Mailboxes;
use mail_core::{MailError, Result, Summary, Uuid, service};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::{HashMap, HashSet};

/// Where a sender's conversations go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Screening {
    Inbox,
    Feed,
    PaperTrail,
    Out,
}

impl Screening {
    pub const ALL: [Self; 4] = [Self::Inbox, Self::Feed, Self::PaperTrail, Self::Out];
    pub fn pile(self) -> Pile {
        match self {
            Self::Inbox => Pile::Inbox,
            Self::Feed => Pile::Feed,
            Self::PaperTrail => Pile::PaperTrail,
            Self::Out => Pile::ScreenedOut,
        }
    }
    fn key(self) -> &'static str {
        self.pile().key()
    }
    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }
}

/// A remembered choice for one sender address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SenderDecision {
    pub sender: String,
    pub screening: Screening,
}

/// The address of the first mailbox in a From header, lower-cased.
pub fn sender_address(from: &str) -> Option<String> {
    let mailbox = from.parse::<Mailboxes>().ok()?.into_iter().next()?;
    Some(mailbox.email.to_string().to_lowercase())
}

/// Piles a sender decision may move. Reply Later and Set Aside are personal filing and stay put.
const ROUTABLE: [Pile; 5] = [
    Pile::Inbox,
    Pile::Screener,
    Pile::Feed,
    Pile::PaperTrail,
    Pile::ScreenedOut,
];

fn db(err: rusqlite::Error) -> MailError {
    service("Screener")(err)
}

/// Routing state for one inbox index transaction.
pub(crate) struct Screen {
    /// Unix milliseconds since this account opted in; `None` when it does not screen.
    since: Option<i64>,
    decisions: HashMap<String, Screening>,
    own: HashSet<String>,
}

impl Screen {
    /// Routing applies to an account's inbox only.
    pub(crate) fn load(tx: &Transaction<'_>, account: Uuid, folder: &str) -> Result<Option<Self>> {
        let since: Option<i64> = tx
            .query_row(
                "SELECT since FROM screened_accounts WHERE account=?",
                [account.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(db)?;
        let decisions = decisions(tx)?;
        if (since.is_none() && decisions.is_empty())
            || !crate::rules::is_inbox(tx, account, folder)?
        {
            return Ok(None);
        }
        let mut stmt = tx.prepare("SELECT email FROM accounts").map_err(db)?;
        let own = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(db)?
            .map(|r| r.map(|e| e.to_lowercase()).map_err(db))
            .collect::<Result<_>>()?;
        Ok(Some(Self {
            since,
            decisions: decisions
                .into_iter()
                .map(|d| (d.sender, d.screening))
                .collect(),
            own,
        }))
    }

    /// Route a conversation that this message has just started. Filing rules run first; only a
    /// conversation still in the inbox is routed.
    pub(crate) fn route(&self, tx: &Transaction<'_>, mail: &Summary, thread: &str) -> Result<()> {
        let Some(sender) = sender_address(&mail.from) else {
            return Ok(());
        };
        let pile = match self.decisions.get(&sender) {
            Some(screening) => screening.pile(),
            None if self.screens(tx, &sender, mail)? => Pile::Screener,
            None => return Ok(()),
        };
        if pile != Pile::Inbox {
            tx.execute(
                "UPDATE threads SET pile=? WHERE id=? AND pile='inbox'",
                params![pile.key(), thread],
            )
            .map_err(db)?;
        }
        Ok(())
    }

    /// Unfamiliar senders of mail received after opting in are screened. When in doubt the mail
    /// stays in the inbox.
    fn screens(&self, tx: &Transaction<'_>, sender: &str, mail: &Summary) -> Result<bool> {
        let Some(since) = self.since else {
            return Ok(false);
        };
        if mail.timestamp_ms().is_none_or(|t| t < since) || self.own.contains(sender) {
            return Ok(false);
        }
        let saved: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM contacts WHERE email=?)",
                [sender],
                |r| r.get(0),
            )
            .map_err(db)?;
        if saved {
            return Ok(false);
        }
        // Mail already seen from or sent to this address outside the Screener.
        let mut stmt = tx.prepare_cached(
            "SELECT json_extract(CAST(m.data AS TEXT),'$.from'), json_extract(CAST(m.data AS TEXT),'$.to')
             FROM thread_messages m JOIN threads t ON t.id=m.thread
             WHERE t.pile NOT IN ('screener','out') AND (
                instr(lower(json_extract(CAST(m.data AS TEXT),'$.from')),?1)>0 OR
                instr(lower(json_extract(CAST(m.data AS TEXT),'$.to')),?1)>0)",
        ).map_err(db)?;
        let mut rows = stmt.query([sender]).map_err(db)?;
        while let Some(row) = rows.next().map_err(db)? {
            for index in [0, 1] {
                if let Some(header) = row.get::<_, Option<String>>(index).map_err(db)?
                    && crate::contacts::contains_address(&header, sender)
                {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }
}

fn decisions(tx: &rusqlite::Connection) -> Result<Vec<SenderDecision>> {
    let mut stmt = tx
        .prepare("SELECT sender,destination FROM sender_decisions ORDER BY sender")
        .map_err(db)?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(db)?;
    let mut list = Vec::new();
    for row in rows {
        let (sender, key) = row.map_err(db)?;
        if let Some(screening) = Screening::from_key(&key) {
            list.push(SenderDecision { sender, screening });
        }
    }
    Ok(list)
}

impl Engine {
    /// Accounts that screen first-time senders.
    pub fn screened_accounts(&self) -> Result<Vec<Uuid>> {
        let mut stmt = self
            .db
            .prepare("SELECT account FROM screened_accounts ORDER BY rowid")
            .map_err(db)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(db)?;
        rows.map(|r| r.map_err(db)?.parse().map_err(service("Account ID")))
            .collect()
    }

    /// Opt an account in or out of screening. Opting in screens only mail received from now on.
    /// Opting out returns that account's waiting conversations to the inbox.
    pub fn set_screening(&mut self, account: Uuid, enabled: bool) -> Result<()> {
        self.set_screening_since(account, enabled, chrono::Utc::now().timestamp_millis())
    }

    pub(crate) fn set_screening_since(
        &mut self,
        account: Uuid,
        enabled: bool,
        since: i64,
    ) -> Result<()> {
        let tx = self.db.transaction().map_err(db)?;
        let id = account.to_string();
        if enabled {
            tx.execute(
                "INSERT OR IGNORE INTO screened_accounts(account,since) VALUES(?,?)",
                params![id, since],
            )
            .map_err(db)?;
        } else {
            tx.execute("DELETE FROM screened_accounts WHERE account=?", [&id])
                .map_err(db)?;
            tx.execute(
                "UPDATE threads SET pile='inbox' WHERE pile='screener'
                 AND id IN (SELECT thread FROM thread_messages WHERE account=?)",
                [&id],
            )
            .map_err(db)?;
        }
        tx.commit().map_err(db)
    }

    pub fn sender_decisions(&self) -> Result<Vec<SenderDecision>> {
        decisions(&self.db)
    }

    /// Remember where this sender's mail goes and move the conversations they started that are
    /// in the inbox, Screener, Feed, Paper Trail or screened out. Returns how many moved.
    pub fn screen_sender(&mut self, from: &str, screening: Screening) -> Result<usize> {
        let sender = sender_address(from)
            .ok_or_else(|| MailError::Invalid("This message has no sender address.".into()))?;
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db)?;
        tx.execute(
            "INSERT INTO sender_decisions(sender,destination) VALUES(?,?)
             ON CONFLICT(sender) DO UPDATE SET destination=excluded.destination",
            params![sender, screening.key()],
        )
        .map_err(db)?;
        // A conversation belongs to the sender of its earliest message.
        let mut origin: HashMap<String, (Option<i64>, Option<String>)> = HashMap::new();
        {
            let piles =
                serde_json::to_string(&ROUTABLE.map(Pile::key)).map_err(service("Screener"))?;
            let mut stmt = tx
                .prepare(
                    "SELECT m.thread,m.data FROM thread_messages m JOIN threads t ON t.id=m.thread
                     WHERE t.pile IN (SELECT value FROM json_each(?)) ORDER BY m.rowid",
                )
                .map_err(db)?;
            let mut rows = stmt.query([piles]).map_err(db)?;
            while let Some(row) = rows.next().map_err(db)? {
                let thread: String = row.get(0).map_err(db)?;
                let mail: Summary = serde_json::from_slice(&row.get::<_, Vec<u8>>(1).map_err(db)?)
                    .map_err(service("Conversation message"))?;
                let time = mail.timestamp_ms();
                let entry = origin.entry(thread).or_insert((time, None));
                if entry.1.is_none() || time.is_some_and(|t| entry.0.is_none_or(|e| t < e)) {
                    *entry = (time, Some(sender_address(&mail.from).unwrap_or_default()));
                }
            }
        }
        let mut moved = 0;
        for (thread, (_, address)) in origin {
            if address.as_deref() == Some(sender.as_str()) {
                moved += tx
                    .execute(
                        "UPDATE threads SET pile=? WHERE id=? AND pile<>?",
                        params![screening.key(), thread, screening.key()],
                    )
                    .map_err(db)?;
            }
        }
        tx.commit().map_err(db)?;
        Ok(moved)
    }

    /// Message IDs in this folder whose conversations wait in the Screener or were routed away
    /// from the inbox. New-mail alerts skip them.
    pub fn routed_messages(&self, account: Uuid, folder: &str) -> Result<HashSet<String>> {
        let mut stmt = self
            .db
            .prepare(
                "SELECT m.remote FROM thread_messages m JOIN threads t ON t.id=m.thread
                 WHERE m.account=? AND m.folder=? AND t.pile IN ('screener','out','feed','paper')",
            )
            .map_err(db)?;
        let rows = stmt
            .query_map(params![account.to_string(), folder], |r| r.get(0))
            .map_err(db)?;
        rows.map(|r| r.map_err(db)).collect()
    }
}

#[cfg(test)]
mod tests;
