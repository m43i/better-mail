use crate::{
    i18n::Label,
    state::{Screen, State},
};
use mail_core::Uuid;
use mail_engine::MailPreferences;
use rune::TextEdit;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    General,
    Accounts,
    Info,
    Mail,
    Composing,
    Sync,
    Privacy,
    Rules,
    Signatures,
    Appearance,
}

#[derive(Default)]
pub struct Settings {
    pub origin: Option<Screen>,
    pub tab: Tab,
    pub connecting: bool,
    pub mailbox_account: Option<Uuid>,
    pub remove_confirmation: Option<Uuid>,
    pub signature_account: Option<Uuid>,
    pub signature_edits: BTreeMap<Uuid, TextEdit>,
    pub navigation_open: bool,
    pub show_licenses: bool,
    pub selected_license: Option<usize>,
    pub license_search: TextEdit,
    pub license_limit: usize,
    /// How far the open settings page is scrolled.
    pub scrolled: std::rc::Rc<std::cell::Cell<f32>>,
    /// Where Appearance was scrolled when the theme editor opened, to return there.
    pub library_offset: f32,
}

impl State {
    pub fn auto_sync_due(&mut self, now: std::time::Instant) -> bool {
        let last = *self.last_auto_sync.get_or_insert(now);
        let Some(minutes) = self.preferences.sync_interval.minutes() else {
            self.last_auto_sync = Some(now);
            return false;
        };
        if now.duration_since(last).as_secs() < u64::from(minutes) * 60 {
            return false;
        }
        self.last_auto_sync = Some(now);
        true
    }

    pub fn open_settings(&mut self) {
        if self.settings.origin.is_some() {
            return;
        }
        self.message_menu = None;
        self.notice.clear();
        self.settings = Settings {
            origin: Some(self.screen),
            license_limit: 60,
            signature_account: self.active.or_else(|| self.accounts.first().map(|a| a.id)),
            signature_edits: self
                .accounts
                .iter()
                .map(|a| {
                    let value = self
                        .preferences
                        .signatures
                        .get(&a.id.to_string())
                        .map_or("", String::as_str);
                    (a.id, TextEdit::new(value))
                })
                .collect(),
            ..Default::default()
        };
    }

    pub fn settings_tab(&mut self, tab: Tab) {
        self.cancel_settings_setup();
        self.settings.tab = tab;
        self.settings.library_offset = 0.;
        if tab == Tab::Rules {
            self.load_rules();
        }
        self.settings.show_licenses = false;
        self.settings.selected_license = None;
        self.settings.license_search = TextEdit::default();
        self.settings.license_limit = 60;
        self.settings.navigation_open = false;
        self.open_select = None;
        self.settings.remove_confirmation = None;
        self.theme_editor = None;
        self.notice.clear();
    }

    pub fn settings_add_account(&mut self) {
        self.login = Default::default();
        self.notice.clear();
        self.settings.remove_confirmation = None;
        self.settings.connecting = true;
        self.settings.tab = Tab::Accounts;
        self.screen = Screen::Accounts;
    }

    pub fn restore_settings_context(&mut self) {
        if let Some(origin) = self.settings.origin {
            self.screen = origin;
        }
    }

    pub fn cancel_settings_setup(&mut self) {
        if self.settings.connecting {
            self.login = Default::default();
            self.settings.connecting = false;
            self.restore_settings_context();
        }
    }

    pub fn finish_account_setup(&mut self) {
        if self.settings.connecting {
            if self.settings.origin == Some(Screen::Accounts) {
                self.settings.origin = Some(Screen::Mail);
            }
            if let Some(id) = self.active {
                self.settings.signature_edits.entry(id).or_default();
                self.settings.signature_account = Some(id);
            }
            self.cancel_settings_setup();
            match self.screen {
                Screen::Calendar => self.reload_calendar(),
                Screen::Contacts => self.reload_contacts(),
                _ => {}
            }
        }
    }

    fn edited_preferences(&self) -> MailPreferences {
        let mut prefs = self.preferences.clone();
        for (account, edit) in &self.settings.signature_edits {
            let id = account.to_string();
            if edit.text.trim().is_empty() {
                prefs.signatures.remove(&id);
            } else {
                prefs.signatures.insert(id, edit.text.clone());
            }
        }
        prefs
    }

    pub fn save_signature(&mut self) {
        self.persist_mail_settings(self.edited_preferences(), false, |_| {});
    }

    pub fn set_default_sender(&mut self, sender: Option<Uuid>) {
        self.open_select = None;
        let mut preferences = self.edited_preferences();
        preferences.default_sender = sender.map(|id| id.to_string());
        self.persist_mail_settings(preferences, false, |_| {});
    }

    pub fn change_mail_preferences(&mut self, update: impl FnOnce(&mut MailPreferences)) {
        let mut prefs = self.edited_preferences();
        update(&mut prefs);
        self.open_select = None;
        self.persist_mail_settings(prefs, false, |_| {});
    }

    pub fn close_settings(&mut self) {
        if self.busy.is_some() {
            return;
        }
        self.after_settings(|_| {});
    }

    pub fn after_settings(&mut self, next: impl FnOnce(&mut State) + Send + 'static) {
        if self.settings.origin.is_none() {
            next(self);
        } else {
            self.persist_mail_settings(self.edited_preferences(), true, next);
        }
    }

    fn persist_mail_settings(
        &mut self,
        preferences: MailPreferences,
        close: bool,
        next: impl FnOnce(&mut State) + Send + 'static,
    ) {
        let done = move |s: &mut Self, saved: MailPreferences| {
            if s.preferences.watches_new_mail() != saved.watches_new_mail() {
                s.notifications.reset();
            }
            if !saved.notify_in_app || saved.notify_preview != s.preferences.notify_preview {
                s.notifications.dismiss_banner();
            }
            if saved.notify_new_mail && !s.preferences.notify_new_mail && s.handle.is_some() {
                crate::notifications::request_permission();
            }
            let previously_allowed = s.sender_images_allowed();
            s.preferences = saved;
            s.refresh_unread_indicator();
            match (previously_allowed, s.sender_images_allowed()) {
                (false, true) => s.load_mail_images(),
                (true, false) => s.cancel_image_load(),
                _ => {}
            }
            if close {
                s.cancel_settings_setup();
                s.settings = Settings::default();
                s.theme_editor = None;
                s.notice.clear();
            }
            next(s);
        };
        if self.handle.is_none() || preferences == self.preferences {
            done(self, preferences);
        } else {
            self.run(
                Label::Working,
                move |engine| {
                    engine.save_mail_preferences(&preferences)?;
                    Ok(preferences)
                },
                done,
            );
        }
    }
}
