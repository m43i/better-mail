//! Private organization of indexed messages. None of these operations modifies a server message.
use crate::{Engine, comeback::Comeback};
use mail_core::{MailError, Result, Summary, Uuid, service};
use rusqlite::{OptionalExtension, Transaction, params};
use std::collections::HashMap;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pile {
    #[default]
    Inbox,
    ReplyLater,
    SetAside,
    /// First mail from a sender awaiting a screening decision. Nothing is hidden on the server.
    Screener,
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
            Self::ScreenedOut => "out",
        }
    }
    /// Unknown keys from a newer client fall back to the inbox so their mail stays visible.
    pub(crate) fn from_key(key: &str) -> Self {
        match key {
            "later" => Self::ReplyLater,
            "aside" => Self::SetAside,
            "screener" => Self::Screener,
            "out" => Self::ScreenedOut,
            _ => Self::Inbox,
        }
    }
}
#[derive(Clone, Hash, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MessageKey {
    pub account: Uuid,
    pub folder: String,
    pub id: String,
}
/// Prefer the original folder, then follow a move using Message-ID within the account.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MessageLink {
    pub key: MessageKey,
    pub internet_id: Option<String>,
}
/// One message of a conversation. A message filed in several folders of an account is
/// indexed once per folder under one Message-ID: Gmail lists one message (one Gmail ID, one
/// set of flags) under each of its labels, IMAP keeps a separate copy with its own flags in
/// each folder. The member shows the newest indexed copy and carries the others, so views
/// that care where a message is filed (Focus) can decide over every copy.
#[derive(Clone)]
pub struct Member {
    pub key: MessageKey,
    pub mail: Summary,
    pub other_copies: Vec<(MessageKey, Summary)>,
}
impl Member {
    pub fn new(key: MessageKey, mail: Summary) -> Self {
        Self {
            key,
            mail,
            other_copies: Vec::new(),
        }
    }
    /// The member's own copy, then its other copies.
    pub fn copies(&self) -> impl Iterator<Item = (&MessageKey, &Summary)> {
        std::iter::once((&self.key, &self.mail))
            .chain(self.other_copies.iter().map(|(key, mail)| (key, mail)))
    }
}
#[derive(Clone)]
pub struct Conversation {
    pub id: Uuid,
    pub name: String,
    pub pile: Pile,
    /// Whether it returns to the inbox by itself, or already did.
    pub comeback: Comeback,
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
pub struct ThreadBook {
    threads: HashMap<Uuid, Conversation>,
    lookup: HashMap<MessageKey, Uuid>,
    revision: u64,
}
/// A number no other book, or earlier state of a book, has had.
fn next_revision() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
impl Default for ThreadBook {
    fn default() -> Self {
        Self {
            threads: HashMap::new(),
            lookup: HashMap::new(),
            revision: next_revision(),
        }
    }
}
impl ThreadBook {
    /// Changes whenever the book does, and differs between books, so views derived from it
    /// can be cached.
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn conversations(&self) -> impl Iterator<Item = &Conversation> {
        self.threads.values()
    }
    pub fn set_name(&mut self, id: Uuid, name: String) {
        if let Some(thread) = self.threads.get_mut(&id) {
            thread.name = name;
            self.revision = next_revision();
        }
    }
    /// Files a conversation, returning to the inbox at `until` in Unix milliseconds. Without a
    /// time this ends a return it was waiting for or had made.
    pub fn set_pile(&mut self, id: Uuid, pile: Pile, until: Option<i64>) {
        self.place(id, pile, until.map_or(Comeback::None, Comeback::At));
    }
    /// The user dealt with a returned conversation; it is ordinary inbox mail again.
    pub fn end_comeback(&mut self, id: Uuid) {
        if let Some(thread) = self.threads.get(&id)
            && thread.comeback == Comeback::Back
        {
            self.place(id, thread.pile, Comeback::None);
        }
    }
    fn place(&mut self, id: Uuid, pile: Pile, comeback: Comeback) {
        if let Some(thread) = self.threads.get_mut(&id) {
            thread.pile = pile;
            thread.comeback = comeback;
            self.revision = next_revision();
        }
    }

    /// Apply a confirmed change to one copy of a message in the in-memory snapshot; false
    /// removes that copy, and a member whose own copy goes shows its next copy instead.
    pub fn update_member(&mut self, key: &MessageKey, mut keep: impl FnMut(&mut Summary) -> bool) {
        let Some(id) = self.lookup.get(key).copied() else {
            return;
        };
        let Some(t) = self.threads.get_mut(&id) else {
            return;
        };
        self.revision = next_revision();
        let mut removed = false;
        t.members.retain_mut(|m| {
            if m.key == *key {
                if keep(&mut m.mail) {
                    return true;
                }
                removed = true;
                if m.other_copies.is_empty() {
                    return false;
                }
                (m.key, m.mail) = m.other_copies.remove(0);
                return true;
            }
            let count = m.other_copies.len();
            m.other_copies
                .retain_mut(|(k, mail)| k != key || keep(mail));
            removed |= count != m.other_copies.len();
            true
        });
        if removed {
            self.lookup.remove(key);
        }
        if t.members.is_empty() {
            self.threads.remove(&id);
        }
    }

    /// The member holding a copy of a message, and that copy.
    pub fn copy(&self, key: &MessageKey) -> Option<(&Member, &Summary)> {
        self.containing(key)?.members.iter().find_map(|m| {
            m.copies()
                .find(|(k, _)| *k == key)
                .map(|(_, mail)| (m, mail))
        })
    }

    pub fn contains_thread(&self, id: &Uuid) -> bool {
        self.threads.contains_key(id)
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
                for (key, _) in member.copies() {
                    book.lookup.insert(key.clone(), conversation.id);
                }
            }
            book.threads.insert(conversation.id, conversation);
        }
        book
    }
}
/// A mailbox snapshot includes complete conversations for loaded rows, filed, returned or tagged
/// mail, and the mail Focus lists: unread inbox messages and starred messages in any folder.
pub enum ConversationScope {
    All,
    Mailbox(Vec<MessageKey>),
}
pub enum ThreadEdit {
    Rename(String),
    /// File, and return to the inbox at a time in Unix milliseconds if there is one.
    File(Pile, Option<i64>),
    MergeInto(Uuid),
    MoveMessage(MessageKey, Uuid),
    Split(MessageKey),
}
/// Schema version 9: starred messages in every folder, for Focus, and a message's copies by
/// its provider ID, so a change reaches every label of a Gmail message without a scan.
pub(crate) const FOCUS_INDEXES: &str = "CREATE INDEX IF NOT EXISTS starred_messages
    ON thread_messages(thread) WHERE json_extract(CAST(data AS TEXT),'$.starred')=1;
    CREATE INDEX IF NOT EXISTS thread_messages_by_remote ON thread_messages(account,remote);";
/// Indexed unread messages in each account's inbox folders, with their conversation's pile.
const UNREAD_INBOX: &str = "FROM accounts a
    CROSS JOIN cache c ON c.account=a.id AND c.kind='folders' AND c.folder='' AND c.resource=''
    CROSS JOIN json_each(CAST(c.data AS TEXT)) f
    CROSS JOIN thread_messages m INDEXED BY unread_by_mailbox ON m.account=c.account AND m.folder=json_extract(f.value,'$.id')
    JOIN threads t ON t.id=m.thread
    WHERE json_extract(f.value,'$.inbox')=1 AND json_extract(CAST(m.data AS TEXT),'$.read')=0";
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
        let incoming_folder = crate::rules::is_inbox(&tx, account, folder)?;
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
        let own_email: String = tx
            .query_row("SELECT email FROM accounts WHERE id=?", [&account], |r| {
                r.get(0)
            })
            .map_err(db)?;
        let track_recipients = crate::contacts::recipients::tracks_folder(&tx, &account, folder)?;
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
                if track_recipients {
                    crate::contacts::recipients::index(&tx, &account, &own_email, folder, item)?;
                }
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
            if new_in_folder && !created {
                crate::comeback::return_on_reply(&tx, incoming_folder, item, &thread)?;
            }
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
            let mut stored = std::borrow::Cow::Borrowed(item);
            if item.received_at_ms.is_none()
                && let Some(time) = item.timestamp_ms()
            {
                stored.to_mut().received_at_ms = Some(time);
            }
            tx.execute("INSERT INTO thread_messages(account,folder,remote,thread,data) VALUES(?,?,?,?,?) ON CONFLICT(account,folder,remote) DO UPDATE SET data=excluded.data",params![account,folder,item.id,thread,serde_json::to_vec(&stored).map_err(service("Conversation message"))?]).map_err(db)?;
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
        self.conversation_snapshot(&ConversationScope::All)
    }
    /// Count all indexed unread inbox messages, respecting the local filing and screening rules.
    pub fn unread_inbox_count(&self) -> Result<u32> {
        self.db
            .query_row(
                &format!("SELECT count(*) {UNREAD_INBOX} AND t.pile='inbox'"),
                [],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
            .map_err(service("Unread inbox count"))
    }
    /// Resolve native notification actions against the current local message index.
    pub fn indexed_summary(&self, key: &MessageKey) -> Result<Option<Summary>> {
        let data = self
            .db
            .query_row(
                "SELECT data FROM thread_messages WHERE account=? AND folder=? AND remote=?",
                params![key.account.to_string(), key.folder, key.id],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()
            .map_err(service("Indexed message"))?;
        data.map(|bytes| serde_json::from_slice(&bytes).map_err(service("Indexed message")))
            .transpose()
    }
    pub fn linked_message(&self, link: &MessageLink) -> Result<Option<Member>> {
        let mid = link.internet_id.as_deref().filter(|id| !id.is_empty());
        if let Some(mail) = self.indexed_summary(&link.key)?
            && mid.is_none_or(|id| mail.internet_id.as_deref() == Some(id))
        {
            return Ok(Some(Member::new(link.key.clone(), mail)));
        }
        let Some(mid) = mid else { return Ok(None) };
        let account = link.key.account;
        let found = self
            .db
            .query_row(
                "SELECT folder,remote,data FROM thread_messages
             WHERE account=? AND json_extract(data,'$.internet_id')=? ORDER BY rowid DESC LIMIT 1",
                params![account.to_string(), mid],
                |r| {
                    Ok((
                        MessageKey {
                            account,
                            folder: r.get(0)?,
                            id: r.get(1)?,
                        },
                        r.get::<_, Vec<u8>>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(db)?;
        found
            .map(|(key, data)| {
                let mail = serde_json::from_slice(&data).map_err(service("Linked message"))?;
                Ok(Member::new(key, mail))
            })
            .transpose()
    }

    pub fn conversation_snapshot(&self, scope: &ConversationScope) -> Result<ThreadBook> {
        const SELECT: &str = "SELECT t.id,t.title,t.pile,m.account,m.folder,m.remote,m.data,t.returns_at,t.returned_at FROM thread_messages m JOIN threads t ON t.id=m.thread";
        let mut book = ThreadBook::default();
        let mut stmt;
        let mut rows = match scope {
            ConversationScope::All => {
                stmt = self
                    .db
                    .prepare(&format!("{SELECT} ORDER BY m.rowid DESC"))
                    .map_err(db)?;
                stmt.query([]).map_err(db)?
            }
            ConversationScope::Mailbox(keys) => {
                let ids: Vec<_> = keys.iter().map(|k| (k.account, &k.folder, &k.id)).collect();
                let ids = serde_json::to_string(&ids).map_err(service("Visible conversations"))?;
                stmt=self.db.prepare(&format!("{SELECT} WHERE m.thread IN (
                    SELECT v.thread FROM json_each(?1) j JOIN thread_messages v ON v.account=json_extract(j.value,'$[0]') AND v.folder=json_extract(j.value,'$[1]') AND v.remote=json_extract(j.value,'$[2]')
                    UNION SELECT id FROM threads WHERE pile!='inbox'
                    UNION SELECT id FROM threads WHERE returned_at IS NOT NULL
                    UNION SELECT thread FROM conversation_tags
                    UNION SELECT thread FROM thread_messages INDEXED BY starred_messages WHERE json_extract(CAST(data AS TEXT),'$.starred')=1
                    UNION SELECT m.thread {UNREAD_INBOX}
                ) ORDER BY m.rowid DESC")).map_err(db)?;
                stmt.query([ids]).map_err(db)?
            }
        };
        // The newest indexed copy of a message (by Message-ID) leads; the others ride along.
        let mut copies = HashMap::new();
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
            let name = row.get(1).map_err(db)?;
            let pile = Pile::from_key(&row.get::<_, String>(2).map_err(db)?);
            let comeback = Comeback::stored(row.get(7).map_err(db)?, row.get(8).map_err(db)?);
            let members = &mut book
                .threads
                .entry(id)
                .or_insert_with(|| Conversation {
                    id,
                    name,
                    pile,
                    comeback,
                    members: vec![],
                })
                .members;
            let Some(mid) = item.internet_id.clone() else {
                members.push(Member::new(key, item));
                continue;
            };
            match copies.entry((key.account, id, mid)) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(members.len());
                    members.push(Member::new(key, item));
                }
                std::collections::hash_map::Entry::Occupied(slot) => {
                    members[*slot.get()].other_copies.push((key, item));
                }
            }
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
            ThreadEdit::File(pile, until) => file(&tx, &source, pile, until)?,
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
/// Files a conversation by hand, which filing rules respect from then on.
fn file(tx: &Transaction<'_>, thread: &str, pile: Pile, until: Option<i64>) -> Result<usize> {
    let changed = tx
        .execute(
            "UPDATE threads SET pile=?,returns_at=?,returned_at=NULL WHERE id=?",
            params![pile.key(), until, thread],
        )
        .map_err(db)?;
    if changed > 0 {
        tx.execute(
            "INSERT OR IGNORE INTO manually_filed_threads(thread) VALUES(?)",
            [thread],
        )
        .map_err(db)?;
    }
    Ok(changed)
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
