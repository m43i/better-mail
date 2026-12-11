//! Cross-account Sent and Drafts keep their own cursors and never replace the inbox cache.
use crate::state::{Screen, State};
use mail_core::{Page, Result, SpecialFolder, Uuid};
use mail_engine::Engine;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Collection {
    pub role: Option<SpecialFolder>,
    pub accounts: HashMap<Uuid, CollectionPage>,
}
#[derive(Default)]
pub struct CollectionPage {
    pub folder: String,
    pub page: Page,
    pub drafts: Vec<(Uuid, String)>,
    pub loading: Option<Uuid>,
    paged: bool,
    pub warning: String,
}

impl State {
    pub fn open_collection(&mut self, role: SpecialFolder) {
        self.selection.clear();
        self.stop_triage();
        self.screen = Screen::Mail;
        self.unified = false;
        self.tags.mail = None;
        self.collection = Collection {
            role: Some(role),
            ..Default::default()
        };
        self.clear_reader();
        self.filters = Default::default();
        self.search = Default::default();
        self.query.clear();
        self.show_folders = false;
        self.load_collection(false, false);
    }

    pub fn load_collection(&mut self, more: bool, idle: bool) {
        let (Some(role), Some(handle)) = (self.collection.role, self.handle.clone()) else {
            return;
        };
        for account in &self.accounts {
            let id = account.id;
            let group = self.collection.accounts.entry(id).or_default();
            if idle && (group.loading.is_some() || group.paged) {
                continue;
            }
            let cursor = if more {
                if group.loading.is_some() || group.page.next.is_none() {
                    continue;
                }
                group.page.next.clone()
            } else {
                None
            };
            let downloads = self.downloads.clone();
            let request = Uuid::new_v4();
            group.loading = Some(request);
            let handle = handle.clone();
            let known = more.then(|| group.folder.clone());
            let show_saved = !more && group.page.messages.is_empty();
            let query = self.query.clone();
            std::thread::spawn(move || {
                let result = (|| -> Result<_> {
                    let mut e = Engine::open()?;
                    if role == SpecialFolder::Drafts && !more {
                        let drafts = e.search_drafts(id, &mail_core::MailSearch::parse(&query)?)?;
                        handle.update(move |s, _| {
                            if let Some(g) = s
                                .collection
                                .accounts
                                .get_mut(&id)
                                .filter(|g| g.loading == Some(request))
                            {
                                g.drafts = drafts;
                            }
                        });
                    }
                    // Saved mail shows at once; the provider refresh then replaces it.
                    if show_saved
                        && let Ok(Some(folder)) = e.saved_special_folder(id, role)
                        && let Ok(Some(mut page)) = e.saved_page(id, &folder, &query)
                    {
                        if role == SpecialFolder::Drafts {
                            let known = e.known_draft_messages(id, &folder)?;
                            page.messages.retain(|m| !known.contains(&m.id));
                        }
                        handle.update(move |s, _| {
                            if let Some(g) = s.collection.accounts.get_mut(&id).filter(|g| {
                                g.loading == Some(request) && g.page.messages.is_empty()
                            }) {
                                g.folder = folder;
                                g.page = page;
                                s.reload_book();
                            }
                        });
                    }
                    let folder = match known {
                        Some(folder) => folder,
                        None => e.special_folder(id, role)?,
                    };
                    let mut page =
                        downloads.page(&mut e, id, &folder, &query, cursor.as_deref())?;
                    if role == SpecialFolder::Drafts {
                        let known = e.known_draft_messages(id, &folder)?;
                        page.value.messages.retain(|m| !known.contains(&m.id));
                    }
                    Ok((folder, page))
                })();
                handle.update(move |s, _| {
                    let Some(g) = s
                        .collection
                        .accounts
                        .get_mut(&id)
                        .filter(|g| g.loading == Some(request))
                    else {
                        return;
                    };
                    g.loading = None;
                    match result {
                        Err(e) => g.warning = e.to_string(),
                        Ok((folder, snapshot)) => {
                            if snapshot.warning.is_none() && !more && query.is_empty() {
                                s.edits.refreshed(id, &folder);
                            }
                            g.warning = snapshot.warning.unwrap_or_default();
                            g.folder = folder;
                            g.paged = more;
                            if more {
                                let mut seen: HashSet<_> =
                                    g.page.messages.iter().map(|m| m.id.clone()).collect();
                                g.page.messages.extend(
                                    snapshot
                                        .value
                                        .messages
                                        .into_iter()
                                        .filter(|m| seen.insert(m.id.clone())),
                                );
                                g.page.next = snapshot.value.next;
                            } else {
                                g.page = snapshot.value;
                            }
                            s.reload_book();
                        }
                    }
                });
            });
        }
    }

    pub fn update_collection_draft(&mut self, account: Uuid, id: Uuid, subject: Option<String>) {
        if self.collection.role != Some(SpecialFolder::Drafts) {
            return;
        }
        for group in self.collection.accounts.values_mut() {
            group.drafts.retain(|(key, _)| *key != id);
        }
        if let Some(subject) = subject {
            self.collection
                .accounts
                .entry(account)
                .or_default()
                .drafts
                .insert(0, (id, subject));
        }
    }
}
