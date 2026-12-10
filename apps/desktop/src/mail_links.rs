use crate::{i18n::Label, state::State};
use mail_core::Draft;
use std::ffi::OsString;

pub struct PendingLink {
    draft: Draft,
    closing_settings: bool,
}

impl State {
    pub fn receive_mail_links(&mut self, args: impl IntoIterator<Item = OsString>) {
        for arg in args {
            if let Some(uri) = arg.to_str() {
                self.receive_mail_link(uri);
            }
        }
    }

    pub fn receive_mail_link(&mut self, uri: &str) {
        if !uri
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("mailto"))
        {
            return;
        }
        if let Some(draft) = Draft::from_mailto(uri) {
            self.mail_links.push_back(PendingLink {
                draft,
                closing_settings: false,
            });
            self.open_pending_mail_link();
        } else {
            self.notice = Label::InvalidMailLink.get().into();
        }
    }

    pub fn open_pending_mail_link(&mut self) -> bool {
        if self.mail_links.is_empty()
            || self.accounts.is_empty()
            || self.busy.is_some()
            || self.pending_send.is_some()
        {
            return false;
        }
        if self.settings.origin.is_some() {
            let Some(link) = self.mail_links.front_mut() else {
                return false;
            };
            if link.closing_settings {
                return false;
            }
            link.closing_settings = true;
            self.close_settings();
            if self.busy.is_some() {
                return true;
            }
        }
        if let Some(link) = self.mail_links.pop_front() {
            self.compose(link.draft);
        }
        true
    }

    pub fn select_default_mail_app(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        #[cfg(target_os = "macos")]
        let request = handle.register_url_scheme("mailto");
        std::thread::spawn(move || {
            #[cfg(target_os = "macos")]
            let result = pollster::block_on(request).map_err(|e| e.to_string());
            #[cfg(not(target_os = "macos"))]
            let result = registration::choose().map_err(|e| e.to_string());
            handle.update(move |s, _| {
                s.notice = match result {
                    Ok(()) if cfg!(target_os = "windows") => Label::DefaultMailChooser.get().into(),
                    Ok(()) => Label::DefaultMailSelected.get().into(),
                    Err(error) => error,
                }
            });
        });
    }
}

#[cfg(not(target_os = "macos"))]
mod registration;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incoming_links_wait_for_setup_and_preserve_open_drafts() {
        let mut s = State::default();
        s.receive_mail_link("mailto:first@example.org?subject=Before%20setup");
        assert_eq!(s.mail_links.len(), 1);
        crate::scenes::mailbox(&mut s);
        assert!(s.open_pending_mail_link());
        assert_eq!(s.composer.subject.text, "Before setup");
        s.receive_mail_link("mailto:second@example.org?subject=Another");
        assert_eq!(s.composer.subject.text, "Another");
        assert_eq!(s.parked_drafts.len(), 1);
        assert_eq!(s.parked_drafts[0].1.subject.text, "Before setup");
    }
}
