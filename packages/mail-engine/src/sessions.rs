//! Signed-in IMAP sessions kept for the next request in this process. A TLS handshake and
//! login cost about a second on hosted servers, more than the request that follows.
use mail_core::{Change, Folder, Letter, MailError, Mailbox, Page, RemoteDraft, Result, Summary};
use mail_core::{MailSearch, SpecialFolder, Uuid};
use mail_imap::Imap;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// A session used moments ago answers at once. Older ones must answer NOOP first: a server
/// that closed it fails the NOOP immediately.
const TRUSTED: Duration = Duration::from_secs(5);
/// Bounds how long a silently dropped connection (a changed network) can be kept. Ages use
/// the wall clock, so time asleep counts.
const EXPIRES: Duration = Duration::from_secs(5 * 60);
/// Interactive reads, the history worker and refreshes each hold at most one.
const IDLE_PER_ACCOUNT: usize = 3;

struct Idle {
    account: Uuid,
    since: SystemTime,
    imap: Imap,
}

impl Idle {
    fn age(&self) -> Duration {
        SystemTime::now()
            .duration_since(self.since)
            .unwrap_or(EXPIRES)
    }
}

static IDLE: Mutex<Vec<Idle>> = Mutex::new(Vec::new());

fn idle() -> std::sync::MutexGuard<'static, Vec<Idle>> {
    IDLE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The most recently used session that still answers.
pub(crate) fn checkout(account: Uuid) -> Option<Session> {
    loop {
        let session = {
            let mut idle = idle();
            let index = idle.iter().rposition(|s| s.account == account)?;
            idle.remove(index)
        };
        let age = session.age();
        if age >= EXPIRES {
            continue;
        }
        let mut imap = session.imap;
        if age < TRUSTED || imap.is_alive() {
            return Some(Session::new(account, imap));
        }
    }
}

/// Drop the sessions of a removed account.
pub(crate) fn forget(account: Uuid) {
    idle().retain(|s| s.account != account);
}

/// A session that returns to the pool when dropped, unless the provider failed: the
/// connection may then be half-read.
pub(crate) struct Session {
    account: Uuid,
    imap: Option<Imap>,
    healthy: bool,
}

impl Session {
    pub(crate) fn new(account: Uuid, imap: Imap) -> Self {
        Self {
            account,
            imap: Some(imap),
            healthy: true,
        }
    }
    fn call<T>(&mut self, run: impl FnOnce(&mut Imap) -> Result<T>) -> Result<T> {
        let Some(imap) = self.imap.as_mut() else {
            return Err(MailError::StaleMailbox);
        };
        let result = run(imap);
        // Stale IDs and refused input leave the protocol state intact.
        if let Err(error) = &result
            && !matches!(error, MailError::StaleMailbox | MailError::Invalid(_))
        {
            self.healthy = false;
        }
        result
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let Some(imap) = self.imap.take().filter(|_| self.healthy) else {
            return;
        };
        let mut idle = idle();
        idle.retain(|s| s.age() < EXPIRES);
        if idle.iter().filter(|s| s.account == self.account).count() >= IDLE_PER_ACCOUNT
            && let Some(oldest) = idle.iter().position(|s| s.account == self.account)
        {
            idle.remove(oldest);
        }
        idle.push(Idle {
            account: self.account,
            since: SystemTime::now(),
            imap,
        });
    }
}

impl Mailbox for Session {
    fn special_folder(&mut self, role: SpecialFolder) -> Result<String> {
        self.call(|m| m.special_folder(role))
    }
    fn draft_handle(&mut self, folder: &str, message: &str) -> Result<String> {
        self.call(|m| m.draft_handle(folder, message))
    }
    fn create_draft(&mut self, folder: &str, mime: &[u8]) -> Result<RemoteDraft> {
        self.call(|m| m.create_draft(folder, mime))
    }
    fn discard_draft(&mut self, folder: &str, draft: &RemoteDraft) -> Result<()> {
        self.call(|m| m.discard_draft(folder, draft))
    }
    fn create_folder(&mut self, name: &str) -> Result<Folder> {
        self.call(|m| m.create_folder(name))
    }
    fn folders(&mut self) -> Result<Vec<Folder>> {
        self.call(|m| m.folders())
    }
    fn list(&mut self, folder: &str, query: &str, cursor: Option<&str>) -> Result<Page> {
        self.call(|m| m.list(folder, query, cursor))
    }
    fn list_known(
        &mut self,
        folder: &str,
        cursor: Option<&str>,
        known: &dyn Fn(&str) -> Option<Summary>,
    ) -> Result<Page> {
        self.call(|m| m.list_known(folder, cursor, known))
    }
    fn history_page(
        &mut self,
        folder: &str,
        cursor: Option<&str>,
        previous_head: Option<&str>,
    ) -> Result<Page> {
        self.call(|m| m.history_page(folder, cursor, previous_head))
    }
    fn search(&mut self, folder: &str, search: &MailSearch, cursor: Option<&str>) -> Result<Page> {
        self.call(|m| m.search(folder, search, cursor))
    }
    fn read(&mut self, folder: &str, id: &str) -> Result<Letter> {
        self.call(|m| m.read(folder, id))
    }
    fn change(&mut self, folder: &str, id: &str, change: Change<'_>) -> Result<()> {
        self.call(|m| m.change(folder, id, change))
    }
}
