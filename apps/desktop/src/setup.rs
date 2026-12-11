use crate::{
    i18n::Label,
    state::{Screen, State},
};
use mail_core::Uuid;
use mail_engine::{
    Cloud,
    discovery::{Address, Preset, Settings},
};
use rune::TextEdit;

impl State {
    fn reset_login(&mut self) {
        self.login = crate::forms::LoginForm {
            email: std::mem::take(&mut self.login.email),
            manual_open: self.login.manual_open,
            ..Default::default()
        };
        self.notice.clear();
    }
    pub fn back_to_email(&mut self) {
        self.reset_login();
        self.screen = Screen::Accounts;
    }
    pub fn toggle_manual_setup(&mut self) {
        self.login.manual_open = !self.login.manual_open;
        if self.login.manual_open {
            self.login.discovery_request = None;
        }
    }
    pub fn choose_another_provider(&mut self) {
        self.back_to_email();
        self.login.manual_open = true;
    }
    fn setup_address(&self) -> Result<Address, Label> {
        let address = Address::parse(&self.login.email.text).ok_or(Label::InvalidEmail)?;
        if self
            .accounts
            .iter()
            .any(|a| a.email.eq_ignore_ascii_case(address.email()))
        {
            return Err(Label::AlreadyAdded);
        }
        Ok(address)
    }
    pub fn select_provider(&mut self, screen: Screen) {
        if !self.login.email.text.trim().is_empty() {
            match self.setup_address() {
                Ok(address) => self.login.email = TextEdit::new(address.email()),
                Err(label) => {
                    self.login.manual_open = false;
                    self.notice = label.get().into();
                    return;
                }
            }
        }
        self.reset_login();
        self.login.manual_open = true;
        self.screen = screen;
        if let Screen::Preset(preset) = screen
            && !self.login.email.text.trim().is_empty()
        {
            self.start_preset(preset);
        }
    }
    pub fn start_preset(&mut self, preset: Preset) {
        let address = match self.setup_address() {
            Ok(address) => address,
            Err(label) => {
                self.notice = label.get().into();
                return;
            }
        };
        self.login.email = TextEdit::new(address.email());
        self.login.bridge_setup = preset == Preset::ProtonBridge;
        self.notice.clear();
        self.apply_settings(preset.settings(&address));
    }
    pub fn discover(&mut self) {
        if self.busy.is_some() {
            return;
        }
        let address = match self.setup_address() {
            Ok(address) => address,
            Err(label) => {
                self.notice = label.get().into();
                return;
            }
        };
        if self
            .login
            .discovery_request
            .as_ref()
            .is_some_and(|(_, email)| email == address.email())
        {
            return;
        }
        self.reset_login();
        self.login.email = TextEdit::new(address.email());
        if address.proton_domain() {
            if crate::setup_bridge::running() {
                self.start_preset(Preset::ProtonBridge);
            } else {
                self.apply_settings(Settings::Manual);
            }
        } else if let Some(settings) = address.known() {
            self.apply_settings(settings);
        } else if let Some(handle) = self.handle.clone() {
            let request = Uuid::new_v4();
            self.login.discovery_request = Some((request, address.email().to_owned()));
            std::thread::spawn(move || {
                let settings = address.discover();
                handle.update(move |s, _| s.finish_discovery(request, settings));
            });
        }
    }
    fn finish_discovery(&mut self, request: Uuid, settings: Settings) {
        let Some((current, email)) = &self.login.discovery_request else {
            return;
        };
        if *current != request {
            return;
        }
        let still_here = self.screen == Screen::Accounts && self.login.email.text.trim() == email;
        self.login.discovery_request = None;
        if still_here {
            self.apply_settings(settings);
        }
    }
    fn apply_settings(&mut self, settings: Settings) {
        match settings {
            Settings::Google => self.add_cloud(Cloud::Google),
            Settings::Microsoft => self.add_cloud(Cloud::Microsoft),
            Settings::Manual => {
                self.login.undiscovered_email = Some(self.login.email.text.clone());
                self.login.manual_open = true;
            }
            Settings::Imap {
                name,
                incoming,
                outgoing,
                apple,
            } => {
                let f = &mut self.login;
                f.incoming = TextEdit::new(incoming.endpoint.host);
                f.outgoing = TextEdit::new(outgoing.endpoint.host);
                f.imap_port = TextEdit::new(incoming.endpoint.port.to_string());
                f.smtp_port = TextEdit::new(outgoing.endpoint.port.to_string());
                f.imap_starttls = incoming.endpoint.starttls;
                f.smtp_starttls = outgoing.endpoint.starttls;
                f.username = TextEdit::new(incoming.username);
                f.smtp_user = TextEdit::new(outgoing.username);
                f.provider_name = name;
                f.apple = apple;
                self.screen = Screen::Password;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_provider_opens_manual_setup_only_for_the_current_address() {
        let mut s = State::default();
        s.login.email = TextEdit::new("person@intranet");
        let address = Address::parse(&s.login.email.text).unwrap();
        let request = Uuid::new_v4();
        s.login.discovery_request = Some((request, address.email().into()));
        s.finish_discovery(Uuid::new_v4(), Settings::Google);
        assert!(s.screen == Screen::Accounts);
        assert!(!s.login.manual_open);
        s.finish_discovery(request, address.discover());
        assert!(s.screen == Screen::Accounts);
        assert!(s.login.manual_open);
        assert_eq!(
            s.login.undiscovered_email.as_deref(),
            Some("person@intranet")
        );
        assert_eq!(s.login.email.text, "person@intranet");
        let retry = Uuid::new_v4();
        s.login.discovery_request = Some((retry, address.email().into()));
        s.select_provider(Screen::Ews);
        s.finish_discovery(retry, Settings::Google);
        assert!(s.screen == Screen::Ews);
        assert_eq!(s.login.email.text, address.email());
    }
}
