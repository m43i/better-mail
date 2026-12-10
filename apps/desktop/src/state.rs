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
    Contacts,
    Move,
    Remove,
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
    pub book_loading: bool,
    pub book_request: u64,
    pub pile: mail_engine::threads::Pile,
    pub organize: crate::organize::Organize,
    pub selected_key: Option<mail_engine::threads::MessageKey>,
    pub screen: Screen,
    pub accounts: Vec<Account>,
    pub active: Option<Uuid>,
    pub unified: bool,
    pub collection: crate::collections::Collection,
    pub sections: std::collections::HashMap<Uuid, crate::inbox::Section>,
    pub expanded_accounts: std::collections::HashSet<Uuid>,
    pub timeline_limit: usize,
    pub managed_account: Option<Uuid>,
    pub notifications: crate::notifications::Notifications,
    pub contacts: crate::contacts::Directory,
    pub calendar: crate::calendar::Calendar,
    pub tags: crate::tags::Tags,
    pub folders: Vec<Folder>,
    pub folder: String,
    pub revision: u64,
    pub expanded: bool,
    pub refreshing: bool,
    /// Inbox loads in the current refresh batch; the status bar counts finished ones against it.
    pub sync_batch: usize,
    pub last_synced: Option<chrono::DateTime<chrono::Local>>,
    pub show_folders: bool,
    pub page: Page,
    pub selected: Option<(Summary, Letter)>,
    pub filters: crate::search::Filters,
    pub search: TextEdit,
    pub query: String,
    pub login: LoginForm,
    pub composer: Composer,
    pub draft_window: Option<DraftWindow>,
    pub parked_drafts: Vec<(DraftWindow, Composer)>,
    pub draft_write: crate::drafts::DraftWriter,
    pub pending_send: Option<crate::drafts::PendingSend>,
    pub dirty: bool,
    pub choose_sender: bool,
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
                    e.mail_preferences(),
                ))
            },
            |s, (accounts, preferences, mail)| {
                match mail {
                    Ok(prefs) => s.preferences = prefs,
                    Err(err) => s.notice = err.to_string(),
                }
                s.accounts = accounts;
                match preferences {
                    Ok(preferences) => s.calendar.preferences = preferences,
                    Err(err) => s.notice = err.to_string(),
                }
                s.reload_tags();
                if !s.accounts.is_empty() {
                    s.reload_screening();
                    s.all_inboxes();
                }
            },
        );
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
        let cursor = if more { self.page.next.clone() } else { None };
        let (folder, query) = (self.folder.clone(), self.query.clone());
        self.run(
            Label::Working,
            move |e| e.messages(id, &folder, &query, cursor.as_deref()),
            move |s, snapshot| {
                s.reload_book();
                if snapshot.warning.is_none() {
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
                    s.page = page;
                    s.selected = None;
                }
            },
        );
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
                e.messages(id, &folder, "", None)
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
        self.folder = folder;
        self.search = TextEdit::default();
        self.query.clear();
        self.filters = Default::default();
        self.page = Page::default();
        self.selected = None;
        self.load_page(false);
    }
    pub fn open_mail_at(&mut self, key: mail_engine::threads::MessageKey, item: Summary) {
        if self.busy.is_some() {
            return;
        }
        if self
            .triage
            .as_ref()
            .is_some_and(|t| t.current().is_none_or(|(current, _)| current != &key))
        {
            self.stop_triage();
        }
        let id = key.account;
        if self.unified || self.collection.role.is_some() {
            self.focus_account(id);
        }
        self.more_mail_actions = false;
        self.message_details = false;
        self.show_folders = false;
        let folder = key.folder.clone();
        let mark_as_read = self.preferences.mark_read_on_open;
        self.run(
            Label::Working,
            move |e| {
                let snapshot = e.letter(id, &folder, &item.id)?;
                let letter = snapshot.value;
                let mut item = item;
                if item.snippet.is_empty() {
                    item.snippet = mail_core::message_snippet(&letter.body);
                }
                let mut warning = snapshot.warning;
                if mark_as_read && !item.read && warning.is_none() {
                    match e.change(id, &folder, &item.id, Change::Read(true)) {
                        Ok(()) => item.read = true,
                        Err(e) => warning = Some(e.to_string()),
                    }
                }
                let images = crate::ui::inline_media::ReaderImages::from_letter(&letter);
                Ok((item, letter, warning, images))
            },
            move |s, (item, letter, warning, images)| {
                if let Some(section) = s.sections.get_mut(&id)
                    && section.inbox == key.folder
                    && let Some(row) = section.page.messages.iter_mut().find(|r| r.id == item.id)
                {
                    section.loading = None;
                    row.snippet.clone_from(&item.snippet);
                    row.read = item.read;
                }
                if !s.unified
                    && s.active == Some(id)
                    && s.folder == key.folder
                    && let Some(row) = s.page.messages.iter_mut().find(|m| m.id == item.id)
                {
                    row.snippet.clone_from(&item.snippet);
                    row.read = item.read;
                }
                s.selected_key = Some(key);
                s.reader_images = images;
                s.selected = Some((item, letter));
                s.reload_book();
                s.notice = warning.unwrap_or_default();
            },
        );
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
        let request = key.clone();
        self.run(
            Label::Working,
            move |e| {
                let change = match &action {
                    Action::Read(v) => Change::Read(*v),
                    Action::Star(v) => Change::Star(*v),
                    Action::Move(f) => Change::Move(f),
                    Action::Trash => Change::Trash,
                    Action::Archive => Change::Archive,
                    Action::Permanent => Change::Permanent,
                };
                e.change(request.account, &request.folder, &request.id, change)?;
                Ok(action)
            },
            move |s, action| {
                s.apply_message_change(&key, &action);
                s.screen = Screen::Mail;
                s.reload_book();
            },
        );
    }

    pub(crate) fn apply_message_change(
        &mut self,
        key: &mail_engine::threads::MessageKey,
        action: &Action,
    ) {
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
            && let Some((selected, _)) = &mut self.selected
            && !action.update_row(selected)
        {
            self.selected = None;
            self.selected_key = None;
        }
        if matches!(
            action,
            Action::Move(_) | Action::Trash | Action::Archive | Action::Permanent
        ) {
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
        self.login = LoginForm::default();
        self.active = Some(id);
        self.all_inboxes();
        self.finish_account_setup();
    }
    pub fn remove(&mut self) {
        let Some(id) = self.managed_account else {
            return;
        };
        self.run(
            Label::Working,
            move |e| e.remove(id),
            move |s, ()| {
                s.accounts.retain(|a| a.id != id);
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
                    s.all_inboxes();
                    s.restore_settings_context();
                } else {
                    let handle = s.handle.clone();
                    *s = Self {
                        handle,
                        tray: s.tray.take(),
                        marks: s.marks.take(),
                        preferences: std::mem::take(&mut s.preferences),
                        appearance: std::mem::take(&mut s.appearance),
                        calendar: {
                            let mut calendar = crate::calendar::Calendar::default();
                            calendar.preferences = s.calendar.preferences.clone();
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
        self.choose_sender = false;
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
                s.choose_sender = false;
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
    pub fn save_attachment(&mut self, file: Attachment) {
        self.run(
            Label::Working,
            move |_| {
                if let Some(path) = rfd::FileDialog::new().set_file_name(&file.name).save_file() {
                    std::fs::write(path, file.bytes).map_err(service("Save attachment"))?;
                }
                Ok(())
            },
            |_, ()| {},
        );
    }
}
pub enum Action {
    Read(bool),
    Star(bool),
    Move(String),
    Archive,
    Trash,
    Permanent,
}

impl Action {
    fn update_row(&self, row: &mut Summary) -> bool {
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
