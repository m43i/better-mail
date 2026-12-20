//! Filed conversations that return to the inbox: at the time chosen when they were filed, or
//! earlier when a reply arrives. Like the piles, this changes nothing on a server.
use crate::{Engine, threads::Pile};
use mail_core::{Result, Summary, service};
use rusqlite::{Connection, Transaction, params};

/// Whether a conversation returns to the inbox by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Comeback {
    #[default]
    None,
    /// Filed until this time, in Unix milliseconds.
    At(i64),
    /// Returned, and not dealt with since: filing, moving or deleting it ends this.
    Back,
}

impl Comeback {
    pub(crate) fn stored(returns_at: Option<i64>, returned_at: Option<i64>) -> Self {
        match (returns_at, returned_at) {
            (_, Some(_)) => Self::Back,
            (Some(at), None) => Self::At(at),
            (None, None) => Self::None,
        }
    }
}

/// Schema version 11. A conversation waits while `returns_at` is set and is back while
/// `returned_at` is.
pub(crate) fn migrate(db: &Connection) -> Result<()> {
    let added: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('threads') WHERE name='returns_at')",
            [],
            |row| row.get(0),
        )
        .map_err(service("Returning conversations"))?;
    if !added {
        db.execute_batch(
            "ALTER TABLE threads ADD COLUMN returns_at INTEGER;
            ALTER TABLE threads ADD COLUMN returned_at INTEGER;",
        )
        .map_err(service("Returning conversations"))?;
    }
    db.execute_batch(
        "CREATE INDEX IF NOT EXISTS returning_threads ON threads(returns_at)
            WHERE returns_at IS NOT NULL;
        CREATE INDEX IF NOT EXISTS returned_threads ON threads(id) WHERE returned_at IS NOT NULL;",
    )
    .map_err(service("Returning conversations"))
}

impl Engine {
    /// Returns the conversations whose time has come to the inbox, and how many there were.
    pub fn return_due(&self, now: i64) -> Result<usize> {
        self.db
            .execute(
                "UPDATE threads SET pile=?,returned_at=returns_at,returns_at=NULL
                WHERE returns_at IS NOT NULL AND returns_at<=?",
                params![Pile::Inbox.key(), now],
            )
            .map_err(service("Returning conversations"))
    }
}

/// A message newer than all of a waiting conversation's returns it at once, so a reply isn't
/// missed. Older mail found by a history download, and a copy moved back, change nothing.
pub(crate) fn return_on_reply(
    tx: &Transaction<'_>,
    inbox: bool,
    mail: &Summary,
    thread: &str,
) -> Result<()> {
    let Some(time) = mail.timestamp_ms().filter(|_| inbox) else {
        return Ok(());
    };
    tx.execute(
        "UPDATE threads SET pile=?1,returned_at=?2,returns_at=NULL
        WHERE id=?3 AND returns_at IS NOT NULL AND NOT EXISTS(
            SELECT 1 FROM thread_messages WHERE thread=?3
            AND json_extract(CAST(data AS TEXT),'$.received_at_ms')>=?2)",
        params![Pile::Inbox.key(), time, thread],
    )
    .map(|_| ())
    .map_err(service("Returning conversations"))
}

/// A returned conversation whose message was moved, archived or deleted has been dealt with.
pub(crate) fn dealt_with(
    tx: &Transaction<'_>,
    account: &str,
    folder: &str,
    message: &str,
) -> Result<()> {
    tx.execute(
        "UPDATE threads SET returned_at=NULL WHERE returned_at IS NOT NULL AND id=(
            SELECT thread FROM thread_messages WHERE account=? AND folder=? AND remote=?)",
        params![account, folder, message],
    )
    .map(|_| ())
    .map_err(service("Returning conversations"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::threads::{ConversationScope, MessageKey, ThreadEdit};
    use mail_core::{Account, Change, Provider, Uuid};

    fn store(dir: &tempfile::TempDir) -> (Engine, Uuid) {
        let e = Engine::open_at(dir.path()).unwrap();
        let account = Account::new("demo@example.org", Provider::Gmail).unwrap();
        e.db.execute(
            "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
            params![
                account.id.to_string(),
                account.email,
                serde_json::to_string(&account).unwrap()
            ],
        )
        .unwrap();
        (e, account.id)
    }

    fn mail(id: &str, time: i64, parent: Option<&str>) -> Summary {
        Summary {
            id: id.into(),
            internet_id: Some(id.into()),
            read: true,
            received_at_ms: Some(time),
            thread_keys: parent.map(|p| format!("mid:{p}")).into_iter().collect(),
            ..Default::default()
        }
    }

    fn key(account: Uuid, folder: &str, id: &str) -> MessageKey {
        MessageKey {
            account,
            folder: folder.into(),
            id: id.into(),
        }
    }

    /// A store with one conversation in the inbox, set aside until `at`.
    fn waiting(dir: &tempfile::TempDir, at: i64) -> (Engine, MessageKey) {
        let (mut e, account) = store(dir);
        e.index_messages(account, "INBOX", &[mail("first", 100, None)], false)
            .unwrap();
        let key = key(account, "INBOX", "first");
        let thread = e.conversations().unwrap().containing(&key).unwrap().id;
        e.edit_conversation(thread, ThreadEdit::File(Pile::SetAside, Some(at)))
            .unwrap();
        (e, key)
    }

    /// Where the snapshot for an empty mailbox view finds the conversation, if it has it.
    fn place(e: &Engine, key: &MessageKey) -> Option<(Pile, Comeback)> {
        e.conversation_snapshot(&ConversationScope::Mailbox(vec![]))
            .unwrap()
            .containing(key)
            .map(|t| (t.pile, t.comeback))
    }

    #[test]
    fn a_conversation_filed_until_a_time_returns_then_and_not_before() {
        let dir = tempfile::tempdir().unwrap();
        let (e, key) = waiting(&dir, 5_000);
        assert_eq!(e.return_due(4_999).unwrap(), 0);
        assert_eq!(place(&e, &key), Some((Pile::SetAside, Comeback::At(5_000))));
        assert_eq!(e.return_due(5_000).unwrap(), 1);
        assert_eq!(place(&e, &key), Some((Pile::Inbox, Comeback::Back)));
        assert_eq!(e.return_due(6_000).unwrap(), 0, "it returns once");
    }

    #[test]
    fn filing_a_conversation_again_replaces_its_return() {
        let dir = tempfile::tempdir().unwrap();
        let (mut e, key) = waiting(&dir, 5_000);
        let thread = e.conversations().unwrap().containing(&key).unwrap().id;
        e.edit_conversation(thread, ThreadEdit::File(Pile::ReplyLater, None))
            .unwrap();
        assert_eq!(e.return_due(9_000).unwrap(), 0);
        assert_eq!(place(&e, &key), Some((Pile::ReplyLater, Comeback::None)));
        e.edit_conversation(thread, ThreadEdit::File(Pile::ReplyLater, Some(9_000)))
            .unwrap();
        e.return_due(9_000).unwrap();
        e.edit_conversation(thread, ThreadEdit::File(Pile::Inbox, None))
            .unwrap();
        assert_eq!(place(&e, &key), None, "done: read inbox mail again");
    }

    #[test]
    fn a_reply_returns_a_waiting_conversation_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let (mut e, first) = waiting(&dir, 5_000);
        let reply = mail("reply", 200, Some("first"));
        e.index_messages(first.account, "Sent", std::slice::from_ref(&reply), false)
            .unwrap();
        assert_eq!(
            place(&e, &first),
            Some((Pile::SetAside, Comeback::At(5_000))),
            "the user's own reply leaves it waiting"
        );
        let answer = mail("answer", 300, Some("reply"));
        e.index_messages(first.account, "INBOX", &[answer], false)
            .unwrap();
        assert_eq!(place(&e, &first), Some((Pile::Inbox, Comeback::Back)));
    }

    #[test]
    fn older_mail_of_a_waiting_conversation_leaves_it_waiting() {
        let dir = tempfile::tempdir().unwrap();
        let (mut e, first) = waiting(&dir, 5_000);
        let older = mail("older", 50, Some("first"));
        e.index_messages(first.account, "INBOX", &[older], false)
            .unwrap();
        assert_eq!(
            place(&e, &first),
            Some((Pile::SetAside, Comeback::At(5_000)))
        );
    }

    #[test]
    fn archiving_a_returned_conversation_deals_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let (mut e, first) = waiting(&dir, 5_000);
        e.index_messages(
            first.account,
            "All Mail",
            &[mail("first", 100, None)],
            false,
        )
        .unwrap();
        e.return_due(5_000).unwrap();
        e.remember_change(first.account, "INBOX", "first", Change::Archive)
            .unwrap();
        let copy = key(first.account, "All Mail", "first");
        let book = e.conversations().unwrap();
        assert_eq!(book.containing(&copy).unwrap().comeback, Comeback::None);
    }

    #[test]
    fn a_version_10_store_gains_return_times_and_keeps_its_piles() {
        let dir = tempfile::tempdir().unwrap();
        let (mut e, first) = waiting(&dir, 5_000);
        let thread = e.conversations().unwrap().containing(&first).unwrap().id;
        e.edit_conversation(thread, ThreadEdit::File(Pile::SetAside, None))
            .unwrap();
        e.db.execute_batch(
            "DROP INDEX returning_threads; DROP INDEX returned_threads;
            ALTER TABLE threads DROP COLUMN returns_at; ALTER TABLE threads DROP COLUMN returned_at;
            PRAGMA user_version=10;",
        )
        .unwrap();
        drop(e);
        let e = Engine::open_at(dir.path()).unwrap();
        assert_eq!(place(&e, &first), Some((Pile::SetAside, Comeback::None)));
    }
}
