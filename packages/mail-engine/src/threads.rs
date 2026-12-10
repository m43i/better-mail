//! Private organization of indexed messages. None of these operations modifies a server message.
use crate::Engine;
use mail_core::{MailError, Result, Summary, Uuid, service};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::{HashMap, HashSet};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pile {
    #[default]
    Inbox,
    ReplyLater,
    SetAside,
    /// First mail from a sender awaiting a screening decision. Nothing is hidden on the server.
    Screener,
    /// Newsletters and other reading routed away from the inbox.
    Feed,
    /// Receipts, confirmations and other transactional mail.
    PaperTrail,
    /// Mail from senders the user screened out. It stays indexed and can be screened back in.
    ScreenedOut,
}
impl Pile {
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Inbox => "inbox",
            Self::ReplyLater => "later",
            Self::SetAside => "aside",
            Self::Screener => "screener",
            Self::Feed => "feed",
            Self::PaperTrail => "paper",
            Self::ScreenedOut => "out",
        }
    }
    /// Unknown keys from a newer client fall back to the inbox so their mail stays visible.
    pub(crate) fn from_key(key: &str) -> Self {
        match key {
            "later" => Self::ReplyLater,
            "aside" => Self::SetAside,
            "screener" => Self::Screener,
            "feed" => Self::Feed,
            "paper" => Self::PaperTrail,
            "out" => Self::ScreenedOut,
            _ => Self::Inbox,
        }
    }
}
#[derive(Clone, Hash, Debug, PartialEq, Eq)]
pub struct MessageKey {
    pub account: Uuid,
    pub folder: String,
    pub id: String,
}
#[derive(Clone)]
pub struct Member {
    pub key: MessageKey,
    pub mail: Summary,
}
#[derive(Clone)]
pub struct Conversation {
    pub id: Uuid,
    pub name: String,
    pub pile: Pile,
    pub members: Vec<Member>,
}
impl Conversation {
    pub fn title(&self) -> &str {
        if self.name.is_empty() {
            self.members.first().map_or("", |m| m.mail.subject.as_str())
        } else {
            &self.name
        }
    }
}
#[derive(Default)]
pub struct ThreadBook {
    threads: HashMap<Uuid, Conversation>,
    lookup: HashMap<MessageKey, Uuid>,
}
impl ThreadBook {
    pub fn conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.threads.values()
    }
    pub fn containing(&self, key: &MessageKey) -> Option<&Conversation> {
        self.threads.get(self.lookup.get(key)?)
    }
}
impl FromIterator<Conversation> for ThreadBook {
    fn from_iter<I: IntoIterator<Item = Conversation>>(conversations: I) -> Self {
        let mut book = Self::default();
        for conversation in conversations {
            for member in &conversation.members {
                book.lookup.insert(member.key.clone(), conversation.id);
            }
            book.threads.insert(conversation.id, conversation);
        }
        book
    }
}
pub enum ThreadEdit {
    Rename(String),
    File(Pile),
    MergeInto(Uuid),
    MoveMessage(MessageKey, Uuid),
    Split(MessageKey),
}
fn new_thread(tx: &Transaction<'_>) -> rusqlite::Result<String> {
    let id = Uuid::new_v4().to_string();
    tx.execute("INSERT INTO threads(id) VALUES(?)", [&id])?;
    Ok(id)
}
fn db(err: rusqlite::Error) -> MailError {
    service("Conversations")(err)
}
impl Engine {
    pub(super) fn index_messages(
        &mut self,
        account: Uuid,
        folder: &str,
        items: &[Summary],
        complete_folder: bool,
    ) -> Result<()> {
        if items.is_empty() && !complete_folder {
            return Ok(());
        }
        let bodies = crate::rules::prepare_bodies(self, account, folder, items)?;
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db)?;
        let rules = crate::rules::for_inbox(&tx, account, folder)?;
        let screen = crate::screener::Screen::load(&tx, account, folder)?;
        let account = account.to_string();
        if complete_folder {
            let ids: Vec<_> = items.iter().map(|m| &m.id).collect();
            tx.execute(
                "DELETE FROM thread_messages WHERE account=? AND folder=?
                 AND remote NOT IN (SELECT value FROM json_each(?))",
                params![
                    account,
                    folder,
                    serde_json::to_string(&ids).map_err(service("Conversation IDs"))?
                ],
            )
            .map_err(db)?;
        }
        for item in items {
            let own = item.internet_id.as_ref().map(|m| format!("mid:{m}"));
            let keys = own.iter().chain(&item.thread_keys);
            let mut thread: Option<String> = tx
                .query_row(
                    "SELECT thread FROM thread_messages WHERE account=? AND folder=? AND remote=?",
                    params![account, folder, item.id],
                    |r| r.get(0),
                )
                .optional()
                .map_err(db)?;
            let new_in_folder = thread.is_none();
            if new_in_folder {
                for key in keys.clone() {
                    thread = tx
                        .query_row(
                            "SELECT thread FROM thread_keys WHERE account=? AND key=?",
                            params![account, key],
                            |r| r.get(0),
                        )
                        .optional()
                        .map_err(db)?;
                    if thread.is_some() {
                        break;
                    }
                }
            }
            let created = thread.is_none();
            let thread = match thread {
                Some(id) => id,
                None => new_thread(&tx).map_err(db)?,
            };
            let pending: Option<Option<String>> = if new_in_folder {
                None
            } else {
                tx.query_row("SELECT initial_pile FROM pending_filing WHERE account=? AND folder=? AND remote=?",
                    params![account,folder,item.id],|r|r.get(0)).optional().map_err(db)?
            };
            let complete = if new_in_folder || pending.is_some() {
                let incoming = crate::rules::Incoming {
                    account: &account,
                    folder,
                    mail: item,
                    thread: &thread,
                };
                crate::rules::apply(
                    &tx,
                    &rules,
                    incoming,
                    bodies.get(&item.id).map(String::as_str),
                    pending.as_ref().and_then(|v| v.as_deref()),
                )?
            } else {
                true
            };
            if created && let Some(screen) = &screen {
                screen.route(&tx, item, &thread)?;
            }
            for key in keys {
                tx.execute(
                    "INSERT OR IGNORE INTO thread_keys(account,key,thread) VALUES(?,?,?)",
                    params![account, key, thread],
                )
                .map_err(db)?;
            }
            tx.execute("INSERT INTO thread_messages(account,folder,remote,thread,data) VALUES(?,?,?,?,?) ON CONFLICT(account,folder,remote) DO UPDATE SET data=excluded.data",params![account,folder,item.id,thread,serde_json::to_vec(item).map_err(service("Conversation message"))?]).map_err(db)?;
            if !complete && pending.is_none() {
                tx.execute(
                    "INSERT OR IGNORE INTO pending_filing(account,folder,remote,initial_pile)
                    SELECT ?,?,?,CASE WHEN ? THEN pile END FROM threads WHERE id=?",
                    params![account, folder, item.id, created, thread],
                )
                .map_err(db)?;
            } else if complete && pending.is_some() {
                tx.execute(
                    "DELETE FROM pending_filing WHERE account=? AND folder=? AND remote=?",
                    params![account, folder, item.id],
                )
                .map_err(db)?;
            }
        }
        tx.commit().map_err(db)
    }
    pub fn conversations(&self) -> Result<ThreadBook> {
        let mut book = ThreadBook::default();
        let mut stmt=self.db.prepare("SELECT t.id,t.title,t.pile,m.account,m.folder,m.remote,m.data FROM thread_messages m JOIN threads t ON t.id=m.thread ORDER BY m.rowid DESC").map_err(db)?;
        let mut rows = stmt.query([]).map_err(db)?;
        let mut copies = HashSet::new();
        while let Some(row) = rows.next().map_err(db)? {
            let uuid = |n| -> Result<Uuid> {
                Uuid::parse_str(&row.get::<_, String>(n).map_err(db)?)
                    .map_err(service("Conversation ID"))
            };
            let id = uuid(0)?;
            let key = MessageKey {
                account: uuid(3)?,
                folder: row.get(4).map_err(db)?,
                id: row.get(5).map_err(db)?,
            };
            book.lookup.insert(key.clone(), id);
            let item: Summary = serde_json::from_slice(&row.get::<_, Vec<u8>>(6).map_err(db)?)
                .map_err(service("Conversation message"))?;
            if let Some(mid) = &item.internet_id
                && !copies.insert((key.account, id, mid.clone()))
            {
                continue;
            }
            let name = row.get(1).map_err(db)?;
            let pile = Pile::from_key(&row.get::<_, String>(2).map_err(db)?);
            book.threads
                .entry(id)
                .or_insert_with(|| Conversation {
                    id,
                    name,
                    pile,
                    members: vec![],
                })
                .members
                .push(Member { key, mail: item });
        }
        for t in book.threads.values_mut() {
            t.members
                .sort_by_cached_key(|m| std::cmp::Reverse(m.mail.timestamp_ms()));
        }
        Ok(book)
    }
    pub fn edit_conversation(&mut self, thread: Uuid, edit: ThreadEdit) -> Result<()> {
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db)?;
        let source = thread.to_string();
        if let ThreadEdit::MergeInto(target) | ThreadEdit::MoveMessage(_, target) = &edit {
            if *target == thread {
                return Ok(());
            }
            keep_destination_title(&tx, &target.to_string())?;
        }
        let changed = match edit {
            ThreadEdit::Rename(title) => tx
                .execute(
                    "UPDATE threads SET title=? WHERE id=?",
                    params![title.trim(), source],
                )
                .map_err(db)?,
            ThreadEdit::File(pile) => {
                let changed = tx
                    .execute(
                        "UPDATE threads SET pile=? WHERE id=?",
                        params![pile.key(), source],
                    )
                    .map_err(db)?;
                if changed > 0 {
                    tx.execute(
                        "INSERT OR IGNORE INTO manually_filed_threads(thread) VALUES(?)",
                        [&source],
                    )
                    .map_err(db)?;
                }
                changed
            }
            ThreadEdit::MergeInto(target) => {
                let target = target.to_string();
                tx.execute(
                    "UPDATE thread_messages SET thread=? WHERE thread=?",
                    params![target, source],
                )
                .map_err(db)?;
                tx.execute(
                    "UPDATE thread_keys SET thread=? WHERE thread=?",
                    params![target, source],
                )
                .map_err(db)?;
                crate::tags::carry_conversation(&tx, &source, &target).map_err(db)?;
                tx.execute("DELETE FROM threads WHERE id=?", [source])
                    .map_err(db)?
            }
            ThreadEdit::MoveMessage(key, target) => {
                move_member(&tx, &source, &target.to_string(), key)?
            }
            ThreadEdit::Split(key) => {
                let target = new_thread(&tx).map_err(db)?;
                move_member(&tx, &source, &target, key)?
            }
        };
        if changed == 0 {
            return Err(MailError::StaleMailbox);
        }
        tx.commit().map_err(db)
    }
}
// Keep the destination identifiable even if the incoming message is newer and has an unrelated subject.
fn keep_destination_title(tx: &Transaction<'_>, target: &str) -> Result<()> {
    let title: Option<String> = tx
        .query_row("SELECT title FROM threads WHERE id=?", [target], |r| {
            r.get(0)
        })
        .optional()
        .map_err(db)?;
    let Some(title) = title else {
        return Err(MailError::StaleMailbox);
    };
    if !title.is_empty() {
        return Ok(());
    }
    let mut stmt = tx
        .prepare("SELECT data FROM thread_messages WHERE thread=? ORDER BY rowid DESC")
        .map_err(db)?;
    let mut members = stmt.query([target]).map_err(db)?;
    let mut latest: Option<(Option<i64>, String)> = None;
    while let Some(row) = members.next().map_err(db)? {
        let mail: Summary = serde_json::from_slice(&row.get::<_, Vec<u8>>(0).map_err(db)?)
            .map_err(service("Conversation message"))?;
        let timestamp = mail.timestamp_ms();
        if latest.as_ref().is_none_or(|(time, _)| timestamp > *time) {
            latest = Some((timestamp, mail.subject));
        }
    }
    let (_, subject) = latest.ok_or(MailError::StaleMailbox)?;
    tx.execute(
        "UPDATE threads SET title=? WHERE id=?",
        params![subject, target],
    )
    .map_err(db)?;
    Ok(())
}
fn move_member(tx: &Transaction<'_>, source: &str, target: &str, key: MessageKey) -> Result<usize> {
    let account = key.account.to_string();
    let data:Vec<u8>=tx.query_row("SELECT data FROM thread_messages WHERE account=? AND folder=? AND remote=? AND thread=?",params![account,key.folder,key.id,source],|r|r.get(0)).map_err(db)?;
    let summary: Summary =
        serde_json::from_slice(&data).map_err(service("Conversation message"))?;
    let changed = if let Some(mid) = summary.internet_id {
        tx.execute(
            "UPDATE thread_keys SET thread=? WHERE account=? AND key=?",
            params![target, account, format!("mid:{mid}")],
        )
        .map_err(db)?;
        tx.execute(
            "UPDATE thread_messages SET thread=? WHERE account=? AND thread=?
             AND json_extract(CAST(data AS TEXT),'$.internet_id')=?",
            params![target, account, source, mid],
        )
    } else {
        tx.execute(
            "UPDATE thread_messages SET thread=? WHERE account=? AND folder=? AND remote=? AND thread=?",
            params![target, account, key.folder, key.id, source],
        )
    }.map_err(db)?;
    // Future replies to an entirely relocated conversation follow its new home.
    if source != target && changed > 0 {
        tx.execute(
            "UPDATE thread_keys SET thread=? WHERE thread=?
             AND NOT EXISTS (SELECT 1 FROM thread_messages WHERE thread=?)",
            params![target, source, source],
        )
        .map_err(db)?;
        let emptied: bool = tx
            .query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM thread_messages WHERE thread=?)",
                [source],
                |r| r.get(0),
            )
            .map_err(db)?;
        if emptied {
            crate::tags::carry_conversation(tx, source, target).map_err(db)?;
        }
        tx.execute("DELETE FROM threads WHERE id=? AND NOT EXISTS (SELECT 1 FROM thread_messages WHERE thread=?)", params![source,source]).map_err(db)?;
    }
    Ok(changed)
}
