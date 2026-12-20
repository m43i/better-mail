//! Interactive reads take priority over background downloads. A superseded request can
//! populate SQLite, but only the current selection can populate the reader.
use crate::{
    state::{Action, Screen, State},
    ui::inline_media::ReaderImages,
};
use mail_core::{Page, Result, Summary, Uuid};
use mail_engine::{Engine, Snapshot, history::HistoryProgress, threads::MessageKey};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, mpsc};

#[derive(Clone, Default)]
pub(crate) struct Downloads {
    check_on_open: Arc<AtomicBool>,
    history: Arc<OnceLock<mpsc::SyncSender<()>>>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum HistoryStatus {
    #[default]
    Idle,
    Discovering(HistoryProgress),
    Importing(HistoryProgress),
    Waiting(Option<HistoryProgress>),
}

impl HistoryStatus {
    /// Whether moving on from `previous` may have left newly found mail in the local index:
    /// a folder scan ended, or all work did.
    fn found_mail_since(self, previous: Self) -> bool {
        let scanning = |status| matches!(status, Self::Discovering(_));
        self == Self::Idle || scanning(previous) && !scanning(self)
    }
}

fn run_history(rx: mpsc::Receiver<()>, handle: rune::AppHandle<State>, requested: Arc<AtomicBool>) {
    use std::time::Duration;
    let mut previous = HistoryStatus::Idle;
    let mut report = |status| {
        if previous != status {
            let found_mail = status.found_mail_since(previous);
            previous = status;
            handle.update(move |s, _| {
                s.history_status = status;
                if found_mail {
                    s.reload_book();
                }
                if status == HistoryStatus::Idle
                    && (s.screen == Screen::Contacts || s.draft_window.is_some())
                {
                    s.reload_contacts();
                }
            });
        }
    };
    loop {
        // Release the database connection while sleeping (including the entire idle period).
        let delay = match Engine::open().and_then(|mut engine| {
            if requested.swap(false, Ordering::Relaxed)
                && let Err(error) = engine.catch_up_on_open()
            {
                requested.store(true, Ordering::Relaxed);
                return Err(error);
            }
            let Some(job) = engine.next_history_job()? else {
                engine.finish_history_if_idle()?;
                return Ok(None);
            };
            let progress = engine.history_progress()?;
            let now = chrono::Utc::now().timestamp_millis();
            if job.ready_at > now {
                report(HistoryStatus::Waiting(Some(progress)));
                return Ok(Some(Duration::from_millis((job.ready_at - now) as u64)));
            }
            report(if job.is_discovery() {
                HistoryStatus::Discovering(progress)
            } else {
                HistoryStatus::Importing(progress)
            });
            if engine
                .import_history_with_progress(&job, |p| report(HistoryStatus::Importing(p)))
                .is_err()
            {
                engine.postpone_history(&job, chrono::Utc::now().timestamp_millis() + 300_000)?;
            }
            Ok(Some(Duration::ZERO))
        }) {
            Ok(Some(Duration::ZERO)) => continue,
            Ok(None) => {
                report(HistoryStatus::Idle);
                None
            }
            Ok(Some(wait)) => Some(wait),
            Err(_) => {
                report(HistoryStatus::Waiting(None));
                Some(Duration::from_secs(60))
            }
        };
        match delay {
            Some(d) => {
                if rx.recv_timeout(d) == Err(mpsc::RecvTimeoutError::Disconnected) {
                    return;
                }
            }
            None => {
                if rx.recv().is_err() {
                    return;
                }
            }
        }
    }
}
impl Downloads {
    pub fn discover(
        &self,
        engine: &mut Engine,
        account: Uuid,
        folders: &[mail_core::Folder],
        handle: rune::AppHandle<State>,
    ) -> Result<()> {
        engine.discover_history(account, folders)?;
        self.resume_history(handle);
        Ok(())
    }
    pub fn catch_up(&self, handle: rune::AppHandle<State>) {
        self.check_on_open.store(true, Ordering::Relaxed);
        self.resume_history(handle);
    }
    fn resume_history(&self, handle: rune::AppHandle<State>) {
        let tx = self.history.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel(1);
            let requested = self.check_on_open.clone();
            std::thread::spawn(move || run_history(rx, handle, requested));
            tx
        });
        // Wakeups coalesce. All jobs, including newly discovered folders, live in SQLite.
        let _ = tx.try_send(());
    }
    /// Tells a running importer that the store may hold new work.
    pub fn wake(&self) {
        if let Some(worker) = self.history.get() {
            let _ = worker.try_send(());
        }
    }
    pub fn page(
        &self,
        engine: &mut Engine,
        account: Uuid,
        folder: &str,
        query: &str,
        cursor: Option<&str>,
    ) -> Result<Snapshot<Page>> {
        let page = engine.messages(account, folder, query, cursor)?;
        if page.warning.is_none()
            && engine.catch_up_folder(account, folder, &page.value.messages)?
        {
            self.wake();
        }
        Ok(page)
    }
}

// Two cold reads can overlap: selecting a second mail need not wait for a slow first
// download. Cached reads never occupy a slot, and queued obsolete selections are skipped.
#[derive(Default)]
struct NetworkReads {
    active: Mutex<u8>,
    available: Condvar,
}
impl NetworkReads {
    fn fetch<T>(
        &self,
        request: &std::sync::Weak<()>,
        read: impl FnOnce() -> Result<T>,
    ) -> Result<Option<T>> {
        let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let mut active = self
            .available
            .wait_while(active, |n| *n >= 2 && request.strong_count() > 0)
            .unwrap_or_else(|e| e.into_inner());
        if request.strong_count() == 0 {
            return Ok(None);
        }
        *active += 1;
        drop(active);
        let value = read();
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        self.available.notify_all();
        value.map(Some)
    }
}

/// A letter read for the reader: its snapshot, inline images, the authored layout of a
/// designed letter and the saved attachment sizes.
pub(crate) type Opened = (
    Snapshot<mail_core::Letter>,
    ReaderImages,
    Option<crate::ui::html_mail::Document>,
    Option<Vec<usize>>,
);

#[derive(Default)]
pub(crate) struct Reader {
    pub viewport_width: f32,
    pub viewport_scale: f32,
    pub disk_sizes: Option<Vec<usize>>,
    pub document: Option<crate::ui::html_mail::Document>,
    pub pending: Option<Arc<()>>,
    /// The list row being opened, shown as the reader's header until the body is ready.
    pub opening: Option<Summary>,
    /// Whether the open message was unread when it opened.
    pub opened_unread: bool,
    network: Arc<NetworkReads>,
}

impl State {
    pub(crate) fn clear_reader(&mut self) {
        self.reader.disk_sizes = None;
        self.reader.document = None;
        self.reader.pending = None;
        self.reader.opening = None;
        self.reader.opened_unread = false;
        self.selected = None;
        self.selected_key = None;
        self.reader_images = Default::default();
    }

    /// The letter the reader asked for arrived, or could not be read. A request the reader
    /// dropped meanwhile (another message opened, rows were chosen, the reader closed) shows
    /// and marks nothing.
    pub(crate) fn letter_opened(
        &mut self,
        request: &std::sync::Weak<()>,
        key: MessageKey,
        mut item: Summary,
        result: Result<Option<Opened>>,
    ) {
        if request.strong_count() == 0 {
            return;
        }
        self.reader.pending = None;
        if let Some(opening) = self.reader.opening.take() {
            item.read = opening.read;
            item.starred = opening.starred;
        }
        if !matches!(self.screen, Screen::Mail | Screen::Move)
            || self.selected_key.as_ref() != Some(&key)
        {
            return;
        }
        match result {
            Ok(Some((snapshot, images, document, disk_sizes))) => {
                self.reader.disk_sizes = disk_sizes;
                self.reader.document = document;
                let preview = mail_core::message_snippet(&snapshot.value.body);
                if !preview.is_empty() {
                    item.snippet = preview;
                }
                self.reader_images = images;
                let mark = !item.read
                    && self.edits.visible(&key, &item).is_some_and(|m| !m.read)
                    && !self.reader_leaving()
                    && self.preferences.mark_read_on_open
                    && self.triage.is_none()
                    // Chosen rows take the reader's place, so the letter is not in view.
                    && !self.selecting();
                self.selected = Some((item, snapshot.value));
                self.notice = snapshot.warning.unwrap_or_default();
                if self.sender_images_allowed() {
                    self.load_mail_images();
                }
                if mark {
                    self.change_at(key, Action::Read(true));
                }
            }
            Err(e) => self.notice = e.to_string(),
            Ok(None) => {}
        }
    }

    pub fn open_mail_at(&mut self, key: MessageKey, item: Summary) {
        if self.busy.is_some() || self.edits.is_arrival(&key) || self.edits.removing(&key) {
            return;
        }
        if self
            .triage
            .as_ref()
            .is_some_and(|t| t.current() != Some(&key))
        {
            self.stop_triage();
        }
        // The reader takes over from chosen rows, which would otherwise hide it. A plain click
        // has already let go of them and keeps its Shift anchor.
        if self.selecting() {
            self.selection.clear();
        }
        if self.unified || self.collection.role.is_some() {
            self.focus_account(key.account);
        }
        self.more_mail_actions = false;
        self.message_details = false;
        self.show_folders = false;
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.clear_reader();
        self.selected_key = Some(key.clone());
        self.notice.clear();
        let token = Arc::new(());
        let request = Arc::downgrade(&token);
        self.reader.pending = Some(token);
        self.reader.opened_unread = !item.read;
        self.reader.opening = Some(item.clone());
        let viewport = (self.reader.viewport_width, self.reader.viewport_scale);
        let network = self.reader.network.clone();
        std::thread::spawn(move || {
            let result: Result<_> = (|| {
                let mut e = Engine::open()?;
                let (mut snapshot, disk_sizes) = if let Some((value, sizes)) =
                    e.saved_reading_copy(key.account, &key.folder, &key.id)?
                {
                    (
                        Snapshot {
                            value,
                            warning: None,
                        },
                        Some(sizes),
                    )
                } else {
                    let Some(snapshot) =
                        network.fetch(&request, || e.letter(key.account, &key.folder, &key.id))?
                    else {
                        return Ok(None);
                    };
                    let sizes = snapshot.warning.is_none().then(|| {
                        snapshot
                            .value
                            .attachments
                            .iter()
                            .map(|f| f.bytes.len())
                            .collect()
                    });
                    (snapshot, sizes)
                };
                if request.strong_count() == 0 {
                    return Ok(None);
                }
                let mut images = ReaderImages::from_letter(&snapshot.value);
                use crate::ui::html_mail::{Document, Reading};
                let reading = snapshot
                    .value
                    .html_for_layout()
                    .map(|html| Document::read(html, &mut images));
                let document = match reading {
                    Some(Reading::Designed(document)) => Some(document),
                    // Only older cached HTML needs its structured copy rebuilt.
                    Some(Reading::Plain(body)) => {
                        if !body.2.is_empty() {
                            snapshot.value.set_themed_body(body);
                            let _ = e.remember_themed_body(&key, &snapshot.value);
                        }
                        None
                    }
                    Some(Reading::Stored) | None => None,
                };
                if document.is_some()
                    && let Ok(saved) = e.saved_remote_images(&key)
                {
                    images.restore(saved);
                }
                if document.is_none() {
                    images.decode();
                }
                if disk_sizes.is_some() {
                    for file in &mut snapshot.value.attachments {
                        file.bytes = Vec::new();
                    }
                }
                Ok(Some((snapshot, images, document, disk_sizes)))
            })();
            let prepare_html = matches!(&result, Ok(Some((_, _, Some(_), _))));
            let publish = move || {
                if request.strong_count() == 0 {
                    return;
                }
                let mut result = result;
                if let Ok(Some((_, images, Some(document), _))) = &mut result {
                    // Deliver the authored layout together with the cached letter. The size
                    // observer is only needed again if the reader resizes or more images arrive.
                    let (width, scale) = viewport;
                    document.prepare_for_open(
                        images,
                        if width > 0. { width } else { 600. },
                        scale.max(1.),
                        || request.strong_count() != 0,
                    );
                }
                handle.update(move |s, _| s.letter_opened(&request, key, item, result));
            };
            if prepare_html {
                crate::ui::html_mail::queue_layout(Box::new(publish));
            } else {
                publish();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversations_should_reload_when_a_folder_scan_ends_not_while_bodies_download() {
        let (scan, bodies) = (
            HistoryStatus::Discovering(HistoryProgress::default()),
            HistoryStatus::Importing(HistoryProgress::default()),
        );
        assert!(bodies.found_mail_since(scan));
        assert!(HistoryStatus::Waiting(None).found_mail_since(scan));
        assert!(HistoryStatus::Idle.found_mail_since(bodies));
        assert!(!scan.found_mail_since(scan));
        assert!(!scan.found_mail_since(HistoryStatus::Idle));
        assert!(!bodies.found_mail_since(bodies));
    }
}
