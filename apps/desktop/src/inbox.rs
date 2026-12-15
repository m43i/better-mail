use crate::{
    notifications::{InboxCheck, InboxChecks},
    state::{Screen, State},
};
use mail_core::{Folder, Page, Result, Uuid};
use mail_engine::Engine;
use rune::TextEdit;

#[derive(Default)]
pub struct Section {
    pub folders: Vec<Folder>,
    pub inbox: String,
    pub page: Page,
    pub warning: String,
    pub loading: Option<Uuid>,
    pub paged: bool,
}
impl State {
    pub fn create_folder(&mut self) {
        let Screen::NewFolder(account) = self.screen else {
            return;
        };
        if !Folder::valid_name(&self.folder_name.text) {
            return;
        }
        let name = self.folder_name.text.clone();
        self.run(
            crate::i18n::Label::Working,
            move |e| e.create_folder(account, &name),
            move |s, created| {
                s.folder_created(account, created.value);
                s.notice = created.warning.unwrap_or_default();
            },
        );
    }

    pub(crate) fn folder_created(&mut self, account: Uuid, folder: Folder) {
        self.screen = Screen::Mail;
        self.folder_name = TextEdit::default();
        let section = self.sections.entry(account).or_default();
        let refresh = section.loading.is_some() || section.folders.is_empty();
        let mut folders = section.folders.clone();
        if !folders.iter().any(|f| f.id == folder.id) {
            folders.push(folder);
        }
        self.apply_folder_list(account, folders);
        // Supersede any discovery kicked off before the provider accepted the new folder.
        if refresh {
            self.load_inbox(account, false);
        }
    }

    pub fn apply_folder_list(&mut self, account: Uuid, mut folders: Vec<Folder>) {
        if !self.accounts.iter().any(|a| a.id == account) {
            return;
        }
        let Some(inbox) = folders.iter().find(|f| f.inbox).map(|f| f.id.clone()) else {
            return;
        };
        folders.sort_by_cached_key(|f| (!f.inbox, f.name.to_lowercase()));
        if self.active == Some(account) {
            self.folders = folders.clone();
        }
        let section = self.sections.entry(account).or_default();
        section.folders = folders;
        section.inbox = inbox;
    }
    /// Connected accounts whose inbox is loading right now.
    pub fn syncing_accounts(&self) -> usize {
        self.accounts
            .iter()
            .filter(|a| {
                self.sections
                    .get(&a.id)
                    .is_some_and(|g| g.loading.is_some())
            })
            .count()
    }
    /// Opens Inboxes: every inbox message from every account, newest first.
    pub fn all_inboxes(&mut self) {
        self.open_inbox_view(crate::focus::InboxView::Inboxes);
    }
    pub(crate) fn open_inbox_view(&mut self, view: crate::focus::InboxView) {
        self.inbox_view = view;
        self.selection.clear();
        self.collection = Default::default();
        self.stop_triage();
        self.pile = Default::default();
        self.tags.mail = None;
        self.screen = Screen::Mail;
        self.unified = true;
        self.timeline_limit = mail_core::PAGE_SIZE;
        self.clear_reader();
        self.show_folders = false;
        self.query.clear();
        self.filters = Default::default();
        self.search = TextEdit::default();
        self.notice.clear();
        if self.active.is_none() {
            self.active = self.accounts.first().map(|a| a.id);
        }
        self.refresh_inboxes(false);
    }
    pub fn refresh_inboxes(&mut self, idle: bool) {
        self.refresh_inboxes_with(idle, &mut InboxChecks::new());
    }
    pub fn refresh_inboxes_with(&mut self, idle: bool, checks: &mut InboxChecks) {
        let ids: Vec<_> = self
            .accounts
            .iter()
            .filter(|a| self.filters.applied.accepts_account(&a.email))
            .map(|a| a.id)
            .collect();
        for id in ids {
            let group = self.sections.entry(id).or_default();
            if idle && (group.loading.is_some() || group.paged) {
                continue;
            }
            self.load_inbox_with(id, false, checks.remove(&id));
        }
    }
    pub fn more_inboxes(&mut self) {
        self.timeline_limit = self.timeline_limit.saturating_add(mail_core::PAGE_SIZE);
        let accounts: Vec<_> = self
            .accounts
            .iter()
            .filter(|a| {
                self.sections.get(&a.id).is_some_and(|g| {
                    g.loading.is_none()
                        && g.page.next.is_some()
                        && g.page.messages.len() < self.timeline_limit
                })
            })
            .map(|a| a.id)
            .collect();
        for account in accounts {
            self.load_inbox(account, true);
        }
    }
    pub fn load_inbox(&mut self, id: Uuid, more: bool) {
        self.load_inbox_with(id, more, None);
    }
    fn load_inbox_with(&mut self, id: Uuid, more: bool, check: Option<InboxCheck>) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let group = self.sections.entry(id).or_default();
        let cursor = if more {
            let Some(cursor) = &group.page.next else {
                return;
            };
            Some(cursor.clone())
        } else {
            None
        };
        let downloads = self.downloads.clone();
        let request = Uuid::new_v4();
        let joins_batch = group.loading.replace(request).is_none();
        if joins_batch {
            if self.syncing_accounts() == 1 {
                self.sync_batch = 0;
            }
            self.sync_batch += 1;
        }
        let group = self.sections.entry(id).or_default();
        let show_saved = !more && group.page.messages.is_empty();
        let query = self.query.clone();
        let seed =
            self.preferences.watches_new_mail() && check.is_none() && !more && query.is_empty();
        let started = chrono::Utc::now().timestamp_millis();
        let known = if more {
            Some((group.folders.clone(), group.inbox.clone()))
        } else {
            None
        };
        std::thread::spawn(move || {
            let result = (|| -> Result<_> {
                let mut e = Engine::open()?;
                if show_saved && let Ok(Some((folders, inbox, page))) = e.saved_inbox(id, &query) {
                    handle.update(move |s, _| {
                        if s.sections
                            .get(&id)
                            .is_some_and(|g| g.loading == Some(request))
                        {
                            s.apply_folder_list(id, folders);
                            if let Some(g) = s.sections.get_mut(&id) {
                                g.inbox = inbox;
                                g.page = page;
                            }
                            s.reload_book();
                        }
                    });
                }
                let (folders, inbox) = if let Some(known) = known {
                    known
                } else {
                    let discovered = e.folders(id)?;
                    if discovered.warning.is_none() {
                        downloads.discover(&mut e, id, &discovered.value, handle.clone())?;
                    }
                    let mut folders = discovered.value;
                    folders.sort_by_cached_key(|f| (!f.inbox, f.name.to_lowercase()));
                    let inbox = folders
                        .iter()
                        .find(|f| f.inbox)
                        .ok_or_else(|| {
                            mail_core::MailError::Invalid(
                                "This account has no selectable inbox.".into(),
                            )
                        })?
                        .id
                        .clone();
                    (folders, inbox)
                };
                let page = downloads.page(&mut e, id, &inbox, &query, cursor.as_deref())?;
                Ok((folders, inbox, page))
            })();
            if let Some(check) = check
                && let Ok((_, inbox, page)) = &result
            {
                check.observe(inbox, page);
            }
            handle.update(move |s, _| {
                let Some(group) = s.sections.get_mut(&id) else {
                    return;
                };
                if group.loading != Some(request) {
                    return;
                }
                group.loading = None;
                match result {
                    Ok((folders, inbox, snapshot)) => {
                        if seed && s.preferences.watches_new_mail() && snapshot.warning.is_none() {
                            s.notifications.seed(id, &inbox, started, &snapshot.value);
                        }
                        group.folders = folders;
                        if snapshot.warning.is_none() && !more && s.query.is_empty() {
                            s.edits.refreshed(id, &inbox);
                        }
                        group.inbox = inbox;
                        if snapshot.warning.is_none() {
                            s.last_synced = Some(chrono::Local::now());
                        }
                        group.warning = snapshot.warning.unwrap_or_default();
                        group.paged = more;
                        if more {
                            let mut seen: std::collections::HashSet<_> =
                                group.page.messages.iter().map(|m| m.id.clone()).collect();
                            group.page.messages.extend(
                                snapshot
                                    .value
                                    .messages
                                    .into_iter()
                                    .filter(|m| seen.insert(m.id.clone())),
                            );
                            group.page.next = snapshot.value.next;
                        } else {
                            group.page = snapshot.value;
                        }
                        if s.active == Some(id)
                            && s.unified
                            && s.selected.is_none()
                            && s.busy.is_none()
                        {
                            s.folders = group.folders.clone();
                            s.folder = group.inbox.clone();
                        }
                    }
                    Err(e) => group.warning = e.to_string(),
                }
                s.reload_book();
            });
        });
    }
    pub fn focus_account(&mut self, id: Uuid) {
        if self.active != Some(id) {
            self.clear_reader();
        }
        self.active = Some(id);
        if let Some(group) = self.sections.get(&id) {
            self.folders = group.folders.clone();
            self.folder = group.inbox.clone();
        }
    }
    pub fn account_folder(&mut self, account: Uuid, folder: String) {
        self.collection = Default::default();
        self.stop_triage();
        self.focus_account(account);
        self.unified = false;
        self.tags.mail = None;
        self.show_folders = false;
        self.pick_folder(folder);
    }
}
