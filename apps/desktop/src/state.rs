use crate::forms::{Composer, LoginForm};
use crate::i18n::Label;
use mail_core::{
    Account, Attachment, Change, Draft, Folder, Letter, Page, Result, Summary, Uuid, service,
};
use mail_engine::{ClientConfig, Cloud, Engine};
use rune::{AppHandle, TextEdit};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Accounts,
    Preset(mail_engine::discovery::Preset),
    Organize,
    Password,
    Servers,
    Ews,
    OAuth(Cloud),
    Mail,
    Calendar,
    Reminders,
    Contacts,
    Move,
    NewFolder(Uuid),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposeSize {
    Popover,
    Minimized,
    Maximized,
}
#[derive(Clone, Copy)]
pub struct DraftWindow {
    pub account: Uuid,
    pub id: Uuid,
    pub size: ComposeSize,
}
#[derive(Default)]
pub struct State {
    pub(crate) edits: crate::mail_edits::MailEdits,
    pub(crate) reader: crate::mail_reader::Reader,
    pub(crate) history_status: crate::mail_reader::HistoryStatus,
    pub(crate) downloads: crate::mail_reader::Downloads,
    pub preferences: mail_engine::MailPreferences,
    pub last_auto_sync: Option<std::time::Instant>,
    pub delete_prompt: Option<mail_engine::threads::MessageKey>,
    pub link_prompt: Option<url::Url>,
    pub settings: crate::settings::Settings,
    pub appearance: crate::themes::Appearance,
    pub theme_editor: Option<crate::themes::ThemeEditor>,
    pub rules: crate::filing_rules::Rules,
    pub screening: crate::screening::SenderScreening,
    pub triage: Option<crate::triage::Triage>,
    pub book: mail_engine::threads::ThreadBook,
    pub(crate) reader_images: crate::ui::inline_media::ReaderImages,
    pub message_details: bool,
    pub more_mail_actions: bool,
    pub expanded_thread: Option<Uuid>,
    pub message_menu: Option<crate::ui::context_menu::MessageMenu>,
    pub selection: crate::selection::Selection,
    pub drag: Option<crate::selection::DragSession>,
    pub book_loading: bool,
    /// The latest conversation snapshot requested has arrived; false while one loads or after
    /// it failed.
    pub book_ready: bool,
    /// The accounts whose mail was fully indexed when the latest conversation snapshot was read.
    pub indexed_accounts: std::collections::HashSet<Uuid>,
    pub book_request: u64,
    pub pile: mail_engine::threads::Pile,
    pub organize: crate::organize::Organize,
    pub selected_key: Option<mail_engine::threads::MessageKey>,
    pub screen: Screen,
    pub accounts: Vec<Account>,
    pub active: Option<Uuid>,
    pub unified: bool,
    /// What the unified inbox view lists; see [`crate::focus`].
    pub inbox_view: crate::focus::InboxView,
    pub(crate) focus_cache: crate::focus::FocusCache,
    pub collection: crate::collections::Collection,
    pub sections: std::collections::HashMap<Uuid, crate::inbox::Section>,
    pub expanded_accounts: std::collections::HashSet<Uuid>,
    pub timeline_limit: usize,
    pub folder_name: TextEdit,
    /// Narrows the folders offered when moving a message.
    pub folder_filter: TextEdit,
    /// The open choice of when a filed conversation returns.
    pub return_menu: Option<crate::comeback::ReturnMenu>,
    /// The date and time typed into that menu.
    pub return_time: crate::comeback::CustomTime,
    pub notifications: crate::notifications::Notifications,
    pub contacts: crate::contacts::Directory,
    pub reminders: crate::reminders::Reminders,
    pub calendar: crate::calendar::Calendar,
    pub tags: crate::tags::Tags,
    pub folders: Vec<Folder>,
    pub folder: String,
    pub revision: u64,
    pub expanded: bool,
    pub refreshing: bool,
    /// A folder page requested by the user is loading; newer requests supersede it.
    pub page_loading: Option<u64>,
    /// Inbox loads in the current refresh batch; the status bar counts finished ones against it.
    pub sync_batch: usize,
    pub last_synced: Option<chrono::DateTime<chrono::Local>>,
    pub show_folders: bool,
    pub page: Page,
    pub selected: Option<(Summary, Letter)>,
    pub filters: crate::search::Filters,
    pub search: TextEdit,
    pub universal: crate::universal::Universal,
    pub query: String,
    pub login: LoginForm,
    pub composer: Composer,
    pub draft_window: Option<DraftWindow>,
    pub mail_links: std::collections::VecDeque<crate::mail_links::PendingLink>,
    pub parked_drafts: Vec<(DraftWindow, Composer)>,
    pub draft_write: crate::drafts::DraftWriter,
    pub pending_send: Option<crate::drafts::PendingSend>,
    pub dirty: bool,
    /// The select whose list is open, by its key; see [`crate::ui::select`].
    pub open_select: Option<String>,
    pub marks: Option<crate::ui::ProviderMarks>,
    pub busy: Option<Label>,
    pub notice: String,
    pub tray: Option<rune::Tray>,
    pub handle: Option<AppHandle<Self>>,
}
impl State {
    pub fn run<T: Send + 'static>(
        &mut self,
        label: Label,
        work: impl FnOnce(&mut Engine) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, T) + Send + 'static,
    ) {
        self.run_with_result(label, work, move |s, result| match result {
            Ok(value) => done(s, value),
            Err(error) => s.notice = error.to_string(),
        });
    }

    pub(crate) fn run_with_result<T: Send + 'static>(
        &mut self,
        label: Label,
        work: impl FnOnce(&mut Engine) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, Result<T>) + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.revision = self.revision.wrapping_add(1);
        self.busy = Some(label);
        self.notice.clear();
        let writer = self.draft_write.clone();
        std::thread::spawn(move || {
            let previous = writer.finish();
            let result = Engine::open().and_then(|mut engine| work(&mut engine));
            handle.update(move |s, _| {
                s.busy = None;
                if previous.is_err() {
                    s.dirty = true;
                }
                done(s, result);
                s.resume_triage();
                s.drain_notification_clicks();
                s.open_pending_mail_link();
            });
        });
    }
    pub fn start(&mut self) {
        self.run(
            Label::Working,
            |e| {
                Ok((
                    e.accounts()?,
                    e.calendar_preferences(),
                    e.reminders(),
                    e.mail_preferences(),
                    e.unread_inbox_count(),
                ))
            },
            |s, (accounts, preferences, reminders, mail, unread)| {
                match reminders {
                    Ok(book) => s.reminders.book = book,
                    Err(err) => s.notice = err.to_string(),
                }
                match mail {
                    Ok(prefs) => s.preferences = prefs,
                    Err(err) => s.notice = err.to_string(),
                }
                if let Ok(count) = unread {
                    s.set_unread_count(count);
                }
                s.accounts = accounts;
                if s.preferences.notify_new_mail {
                    crate::notifications::request_permission();
                }
                match preferences {
                    Ok(preferences) => s.calendar.preferences = preferences,
                    Err(err) => s.notice = err.to_string(),
                }
                s.check_alerts();
                s.return_due();
                s.sync_native_calendar(true);
                s.reload_tags();
                s.reload_contacts();
                s.reload_calendar();
                s.open_accounts();
            },
        );
    }
    /// Starts the per-account work once the saved accounts are known, and opens Focus.
    pub(crate) fn open_accounts(&mut self) {
        if self.accounts.is_empty() {
            return;
        }
        self.sync_address_books();
        if let Some(handle) = self.handle.clone() {
            self.downloads.catch_up(handle);
        }
        self.reload_screening();
        self.show_focus();
    }
    pub fn load_page(&mut self, more: bool) {
        if self.collection.role.is_some() {
            self.load_collection(more, false);
            return;
        }
        if self.unified {
            if self.pile != mail_engine::threads::Pile::Inbox {
                self.reload_book();
                return;
            }
            self.refresh_inboxes(false);
            return;
        }
        let Some(id) = self.active else { return };
        if self.folder.is_empty() {
            return;
        }
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let cursor = if more { self.page.next.clone() } else { None };
        let downloads = self.downloads.clone();
        let (folder, query) = (self.folder.clone(), self.query.clone());
        // Browsing never takes the global busy state: the list, reader and search stay usable
        // while the provider answers, and a newer request (or idle refresh) replaces this one.
        self.revision = self.revision.wrapping_add(1);
        let request = self.revision;
        self.page_loading = Some(request);
        self.notice.clear();
        let show_saved = !more && self.page.messages.is_empty();
        std::thread::spawn(move || {
            let current = move |s: &State, folder: &str, query: &str| {
                s.page_loading == Some(request)
                    && s.active == Some(id)
                    && s.folder == folder
                    && s.query == query
            };
            let result = Engine::open().and_then(|mut e| {
                if show_saved && let Ok(Some(page)) = e.saved_page(id, &folder, &query) {
                    let (folder, query) = (folder.clone(), query.clone());
                    handle.update(move |s, _| {
                        if current(s, &folder, &query) && s.page.messages.is_empty() {
                            s.page = page;
                            s.reload_book();
                        }
                    });
                }
                downloads.page(&mut e, id, &folder, &query, cursor.as_deref())
            });
            handle.update(move |s, _| {
                let current = current(s, &folder, &query);
                if s.page_loading == Some(request) {
                    s.page_loading = None;
                }
                if !current {
                    return;
                }
                let snapshot = match result {
                    Ok(snapshot) => snapshot,
                    Err(error) => {
                        s.notice = error.to_string();
                        return;
                    }
                };
                if snapshot.warning.is_none() {
                    if !more && query.is_empty() {
                        s.edits.refreshed(id, &folder);
                    }
                    s.last_synced = Some(chrono::Local::now());
                }
                s.notice = snapshot.warning.unwrap_or_default();
                let page = snapshot.value;
                s.expanded = more;
                if more {
                    let mut seen: std::collections::HashSet<_> =
                        s.page.messages.iter().map(|m| m.id.clone()).collect();
                    s.page.messages.extend(
                        page.messages
                            .into_iter()
                            .filter(|m| seen.insert(m.id.clone())),
                    );
                    s.page.next = page.next;
                } else {
                    // Keep a message opened from the saved page while it is still listed.
                    let listed = s.selected_key.as_ref().is_some_and(|k| {
                        k.account == id
                            && k.folder == folder
                            && page.messages.iter().any(|m| m.id == k.id)
                    });
                    s.page = page;
                    if !listed {
                        s.clear_reader();
                    }
                }
                s.reload_book();
            });
        });
    }
    pub fn refresh_idle(&mut self, checks: &mut crate::notifications::InboxChecks) {
        if self.collection.role.is_some() && self.screen == Screen::Mail {
            if self.busy.is_none() {
                self.load_collection(false, true);
            }
            return;
        }
        if self.unified {
            if self.busy.is_none() && self.screen == Screen::Mail && self.query.is_empty() {
                self.refresh_inboxes_with(true, checks);
            }
            return;
        }
        if self.busy.is_some()
            || self.refreshing
            || self.page_loading.is_some()
            || self.screen != Screen::Mail
            || self.expanded
            || !self.query.is_empty()
            || self.folder.is_empty()
        {
            return;
        }
        let (Some(id), Some(handle)) = (self.active, self.handle.clone()) else {
            return;
        };
        let downloads = self.downloads.clone();
        let revision = self.revision;
        let folder = self.folder.clone();
        let check = if self.folders.iter().any(|f| f.id == folder && f.inbox) {
            checks.remove(&id)
        } else {
            None
        };
        self.refreshing = true;
        std::thread::spawn(move || {
            let page = Engine::open().and_then(|mut e| {
                if check.is_some()
                    && let Ok(fresh) = e.folders(id)
                    && fresh.warning.is_none()
                {
                    handle.update(move |s, _| s.apply_folder_list(id, fresh.value));
                }
                downloads.page(&mut e, id, &folder, "", None)
            });
            if let Some(check) = check
                && let Ok(snapshot) = &page
            {
                check.observe(&folder, snapshot);
            }
            handle.update(move |s, _| {
                s.refreshing = false;
                if s.revision != revision
                    || s.active != Some(id)
                    || s.screen != Screen::Mail
                    || s.folder != folder
                {
                    return;
                }
                if let Ok(snapshot) = page
                    && snapshot.warning.is_none()
                {
                    s.last_synced = Some(chrono::Local::now());
                    s.page = snapshot.value;
                    s.reload_book();
                    if s.selected_key
                        .as_ref()
                        .is_some_and(|k| k.account == id && k.folder == folder)
                        && let Some((selected, _)) = &mut s.selected
                        && let Some(row) = s.page.messages.iter().find(|r| r.id == selected.id)
                    {
                        *selected = row.clone();
                    }
                }
            });
        });
    }
    pub fn pick_folder(&mut self, folder: String) {
        self.selection.clear();
        self.folder = folder;
        self.search = TextEdit::default();
        self.query.clear();
        self.filters = Default::default();
        self.page = Page::default();
        self.stop_triage();
        self.clear_reader();
        self.load_page(false);
    }
    pub fn reader_folders(&self) -> impl Iterator<Item = &Folder> {
        let folders = self.selected_key.as_ref().and_then(|key| {
            self.sections
                .get(&key.account)
                .map(|s| &s.folders)
                .filter(|f| !f.is_empty())
                .or_else(|| (self.active == Some(key.account)).then_some(&self.folders))
        });
        folders.into_iter().flatten()
    }
    pub fn change(&mut self, action: Action) {
        let Some(key) = self
            .selected_key
            .clone()
            .filter(|_| self.selected.is_some())
        else {
            return;
        };
        self.change_at(key, action);
    }

    pub fn delete_behavior(&self, account: Uuid) -> mail_engine::DeleteBehavior {
        self.preferences
            .mailboxes
            .get(&account.to_string())
            .map(|b| b.delete)
            .unwrap_or_default()
    }
    pub fn delete_label(&self, account: Uuid) -> Label {
        match self.delete_behavior(account) {
            mail_engine::DeleteBehavior::Trash => Label::Trash,
            mail_engine::DeleteBehavior::Archive => Label::Archive,
            mail_engine::DeleteBehavior::Permanent => Label::Permanent,
        }
    }
    pub fn change_at(&mut self, key: mail_engine::threads::MessageKey, action: Action) {
        if self.edits.is_arrival(&key) || self.edits.removing(&key) {
            return;
        }
        let action = if matches!(action, Action::Trash) {
            match self.delete_behavior(key.account) {
                mail_engine::DeleteBehavior::Permanent => {
                    self.delete_prompt = Some(key);
                    return;
                }
                mail_engine::DeleteBehavior::Archive => Action::Archive,
                mail_engine::DeleteBehavior::Trash => Action::Trash,
            }
        } else {
            action
        };
        if matches!(&action, Action::Move(folder) if *folder == key.folder) {
            return;
        }
        if self.account_folders(key.account).iter().any(|f| {
            f.id == key.folder
                && matches!(
                    (&action, f.effective_role()),
                    (Action::Trash, mail_core::FolderRole::Trash)
                        | (Action::Archive, mail_core::FolderRole::Archive)
                )
        }) {
            return;
        }
        if self.screen == Screen::Move {
            self.screen = Screen::Mail;
        }
        let ticket = self.stage_message(&key, &action);
        // Power through goes on at once; a change the provider refuses shows the message again.
        if action.removes() {
            self.removed_from_triage(&key);
        }
        if self.handle.is_none() {
            self.finish_message(ticket, &key, &action, true);
            return;
        }
        let request = key.clone();
        let change = action.clone();
        self.write_mail(
            move |e| {
                e.change(
                    request.account,
                    &request.folder,
                    &request.id,
                    change.change(),
                )
            },
            move |s, result| {
                s.finish_message(ticket, &key, &action, result.is_ok());
                s.refresh_after_edits();
                if let Err(error) = result {
                    s.notice = error.to_string();
                }
            },
        );
    }

    pub(crate) fn apply_message_change(
        &mut self,
        key: &mail_engine::threads::MessageKey,
        action: &Action,
    ) {
        let labels = if action.reaches_every_label() {
            self.other_labels(key)
        } else {
            Vec::new()
        };
        if action.removes()
            && let Some(id) = self.thread_for(key).map(|t| t.id)
        {
            self.book.end_comeback(id);
        }
        for copy in std::iter::once(key).chain(&labels) {
            self.book.update_member(copy, |row| action.update_row(row));
        }
        if let Some(group) = self
            .collection
            .accounts
            .get_mut(&key.account)
            .filter(|g| g.folder == key.folder)
        {
            group.loading = None;
            action.update_page(&mut group.page, &key.id);
        }
        if let Some(group) = self.sections.get_mut(&key.account)
            && group.inbox == key.folder
        {
            group.loading = None;
            action.update_page(&mut group.page, &key.id);
        }
        if !self.unified && self.active == Some(key.account) && self.folder == key.folder {
            action.update_page(&mut self.page, &key.id);
        }
        if self.selected_key.as_ref() == Some(key)
            && let Some(opening) = &mut self.reader.opening
            && !action.update_row(opening)
        {
            self.clear_reader();
        }
        if self.selected_key.as_ref() == Some(key)
            && let Some((selected, _)) = &mut self.selected
            && !action.update_row(selected)
        {
            self.clear_reader();
        }
        if action.removes() {
            self.removed_from_triage(key);
        }
    }
    pub fn add_cloud(&mut self, cloud: Cloud) {
        self.screen = Screen::OAuth(cloud);
        self.notice.clear();
    }
    pub fn authorize(&mut self, cloud: Cloud, client: ClientConfig) {
        let email = self.login.email.text.trim().to_owned();
        self.run(
            Label::Browser,
            move |e| e.add_cloud_for(cloud, client, Some(&email)),
            Self::added,
        );
    }
    pub fn add_ews(&mut self) {
        let email = self.login.email.text.trim().to_owned();
        let user = self.login.username.text.trim();
        let user = if user.is_empty() {
            email.clone()
        } else {
            user.into()
        };
        let password = self.login.password.text.clone();
        let url = self.login.ews_url.text.trim().to_owned();
        self.run(
            Label::Working,
            move |e| e.add_exchange_server(&email, url, user, password),
            Self::added,
        );
    }
    pub fn add_imap(&mut self) {
        match self.login.values() {
            Ok((email, incoming, outgoing)) => self.run(
                Label::Working,
                move |e| e.add_imap(&email, incoming, outgoing),
                Self::added,
            ),
            Err(e) => self.notice = e.to_string(),
        }
    }
    fn added(&mut self, account: Account) {
        let id = account.id;
        self.accounts.push(account);
        self.sync_address_books();
        if self.calendar.preferences.publish_to_desktop {
            self.sync_native_calendar(true);
        }
        self.login = LoginForm::default();
        self.active = Some(id);
        self.show_focus();
        self.finish_account_setup();
    }
    pub fn remove_account(&mut self, id: Uuid) {
        self.run(
            Label::Working,
            move |e| e.remove(id),
            move |s, ()| {
                s.accounts.retain(|a| a.id != id);
                s.contacts.sync_errors.remove(&id);
                s.reload_contacts();
                s.calendar.collections.remove(&id);
                s.calendar.forget_source(Some(id));
                if s.calendar.preferences.publish_to_desktop {
                    s.sync_native_calendar(true);
                }
                s.settings.remove_confirmation = None;
                s.settings.signature_edits.remove(&id);
                if s.settings.signature_account == Some(id) {
                    s.settings.signature_account = s.accounts.first().map(|a| a.id);
                }
                s.preferences.signatures.remove(&id.to_string());
                s.preferences.mailboxes.remove(&id.to_string());
                if s.preferences.default_sender.as_deref() == Some(&id.to_string()) {
                    s.preferences.default_sender = None;
                }
                if s.draft_window.is_some_and(|w| w.account == id) {
                    s.draft_window = None;
                    s.composer = Composer::default();
                }
                s.parked_drafts.retain(|(w, _)| w.account != id);
                s.collection.accounts.remove(&id);
                s.sections.remove(&id);
                s.expanded_accounts.remove(&id);
                if let Some(a) = s.accounts.first() {
                    s.active = Some(a.id);
                    s.show_focus();
                    s.restore_settings_context();
                } else {
                    let handle = s.handle.clone();
                    s.set_unread_count(0);
                    s.notifications.reset();
                    *s = Self {
                        notifications: std::mem::take(&mut s.notifications),
                        handle,
                        tray: s.tray.take(),
                        marks: s.marks.take(),
                        preferences: std::mem::take(&mut s.preferences),
                        appearance: std::mem::take(&mut s.appearance),
                        calendar: {
                            let mut calendar = crate::calendar::Calendar::default();
                            calendar.preferences = s.calendar.preferences.clone();
                            calendar.native = std::mem::take(&mut s.calendar.native);
                            calendar
                        },
                        settings: crate::settings::Settings {
                            origin: s.settings.origin.map(|_| Screen::Accounts),
                            ..Default::default()
                        },
                        ..Default::default()
                    };
                }
            },
        );
    }
    pub fn compose(&mut self, draft: Draft) {
        let Some(account) = self.new_draft_sender() else {
            return;
        };
        self.compose_from(account, draft);
    }
    pub fn compose_from(&mut self, account: Uuid, draft: Draft) {
        let draft = self.with_signature(account, draft);
        self.replace_composer(move |s| {
            let id = Uuid::new_v4();
            if s.handle.is_none() {
                s.open_draft(account, id, draft);
                return;
            }
            s.run(
                Label::Working,
                move |e| {
                    e.save_draft(account, id, &draft)?;
                    Ok(draft)
                },
                move |s, draft| s.open_draft(account, id, draft),
            );
        });
    }
    fn open_draft(&mut self, account: Uuid, id: Uuid, draft: Draft) {
        self.reload_contacts();
        self.update_collection_draft(account, id, Some(draft.subject.clone()));
        self.composer = Composer::from(draft);
        self.dirty = false;
        self.open_select = None;
        self.draft_window = Some(DraftWindow {
            account,
            id,
            size: ComposeSize::Popover,
        });
        self.screen = Screen::Mail;
        self.notice.clear();
    }
    pub fn size_composer(&mut self, size: ComposeSize) {
        if let Some(window) = &mut self.draft_window {
            window.size = size;
        }
    }
    fn replace_composer(&mut self, next: impl FnOnce(&mut Self) + Send + 'static) {
        if self.pending_send.is_some() || self.busy.is_some() {
            return;
        }
        let Some(window) = self.draft_window else {
            next(self);
            return;
        };
        let park = move |s: &mut Self| {
            s.parked_drafts
                .push((window, std::mem::take(&mut s.composer)));
            s.draft_window = None;
            s.dirty = false;
            next(s);
        };
        if self.handle.is_none() {
            park(self);
        } else {
            let draft = self.composer.draft();
            self.run(
                Label::Working,
                move |e| e.save_draft(window.account, window.id, &draft),
                move |s, ()| park(s),
            );
        }
    }

    pub fn resume_server_draft(&mut self, key: mail_engine::threads::MessageKey) {
        self.replace_composer(move |s| {
            let account = key.account;
            let source = key.clone();
            s.run(
                Label::Working,
                move |e| e.open_server_draft(account, &source.folder, &source.id),
                move |s, (id, draft)| {
                    if let Some(page) = s.collection.accounts.get_mut(&account) {
                        page.page.messages.retain(|m| m.id != key.id);
                    }
                    s.open_draft(account, id, draft);
                },
            );
        });
    }
    pub fn resume_from(&mut self, account: Uuid, draft_id: Uuid) {
        if self
            .draft_window
            .is_some_and(|w| w.account == account && w.id == draft_id)
        {
            self.screen = Screen::Mail;
            self.size_composer(ComposeSize::Popover);
            return;
        }
        self.replace_composer(move |s| {
            if let Some(index) = s
                .parked_drafts
                .iter()
                .position(|(w, _)| w.id == draft_id && w.account == account)
            {
                let (mut window, composer) = s.parked_drafts.remove(index);
                window.size = ComposeSize::Popover;
                s.draft_window = Some(window);
                s.composer = composer;
                s.open_select = None;
                s.screen = Screen::Mail;
                return;
            }
            s.run(
                Label::Working,
                move |e| {
                    e.draft(account, draft_id)?
                        .ok_or_else(|| mail_core::MailError::Invalid("Draft was removed.".into()))
                },
                move |s, draft| s.open_draft(account, draft_id, draft),
            );
        });
    }
    pub fn finish_draft(&mut self, save: bool) {
        if self.pending_send.is_some() {
            return;
        }
        let Some(DraftWindow {
            account: id,
            id: draft_id,
            ..
        }) = self.draft_window
        else {
            return;
        };
        let draft = self.composer.draft();
        self.run(
            Label::Working,
            move |e| {
                if save {
                    e.file_draft(id, draft_id, &draft)
                } else {
                    e.discard_saved_draft(id, draft_id)
                }
            },
            move |s, ()| {
                s.update_collection_draft(
                    id,
                    draft_id,
                    save.then(|| s.composer.subject.text.clone()),
                );
                s.draft_window = None;
                s.composer = Composer::default();
                if save {
                    s.notice = Label::Saved.get().into();
                }
            },
        );
    }
    pub fn attach(&mut self) {
        self.run(
            Label::Working,
            |_| {
                rfd::FileDialog::new()
                    .pick_files()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|path| {
                        Ok(Attachment {
                            name: path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            bytes: std::fs::read(path).map_err(service("Attachment"))?,
                        })
                    })
                    .collect::<Result<Vec<_>>>()
            },
            |s, files| {
                s.dirty |= !files.is_empty();
                s.composer.attachments.extend(files)
            },
        );
    }
    pub fn save_attachment(&mut self, index: usize) {
        let Some(file) = self
            .selected
            .as_ref()
            .and_then(|(_, l)| l.attachments.get(index))
        else {
            return;
        };
        let name = file.name.clone();
        let key = self
            .selected_key
            .clone()
            .filter(|_| self.reader.disk_sizes.is_some());
        let available = key.is_none().then(|| file.bytes.clone());
        self.run(
            Label::Working,
            move |engine| {
                if let Some(path) = rfd::FileDialog::new().set_file_name(&name).save_file() {
                    let bytes = match key {
                        Some(key) => engine.saved_attachment(&key, index)?,
                        None => available.unwrap_or_default(),
                    };
                    std::fs::write(path, bytes).map_err(service("Save attachment"))?;
                }
                Ok(())
            },
            |_, ()| {},
        );
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Read(bool),
    Star(bool),
    Move(String),
    Archive,
    Trash,
    Permanent,
}

impl Action {
    pub(crate) fn change(&self) -> Change<'_> {
        match self {
            Self::Read(v) => Change::Read(*v),
            Self::Star(v) => Change::Star(*v),
            Self::Move(f) => Change::Move(f),
            Self::Trash => Change::Trash,
            Self::Archive => Change::Archive,
            Self::Permanent => Change::Permanent,
        }
    }
    /// Whether the action reaches a Gmail message under every label: Gmail keeps one set of
    /// flags and one Trash per message, while a move (Archive included) changes one label.
    /// IMAP and Exchange copies in other folders keep their own state either way.
    pub(crate) fn reaches_every_label(&self) -> bool {
        matches!(
            self,
            Self::Read(_) | Self::Star(_) | Self::Trash | Self::Permanent
        )
    }
    /// Whether the message leaves its folder.
    pub(crate) fn removes(&self) -> bool {
        matches!(
            self,
            Self::Move(_) | Self::Archive | Self::Trash | Self::Permanent
        )
    }
    pub(crate) fn update_row(&self, row: &mut Summary) -> bool {
        match self {
            Self::Read(read) => row.read = *read,
            Self::Star(starred) => row.starred = *starred,
            Self::Move(_) | Self::Archive | Self::Trash | Self::Permanent => return false,
        }
        true
    }
    fn update_page(&self, page: &mut Page, id: &str) {
        page.messages
            .retain_mut(|row| row.id != id || self.update_row(row));
    }
}
