//! Bridge holds bridge-v3.lock open for its lifetime, independently of its mail ports.
use crate::{
    i18n::Label,
    state::{Screen, State},
};
use directories::BaseDirs;
use std::{fs::File, io::Read, path::Path, time::Duration};

pub(crate) fn running() -> bool {
    let Some(base) = BaseDirs::new() else {
        return false;
    };
    let lock = Path::new("protonmail/bridge-v3/bridge-v3.lock");
    if held(&base.cache_dir().join(lock)) {
        return true;
    }
    #[cfg(target_os = "linux")]
    return held(
        &base
            .home_dir()
            .join(".var/app/ch.protonmail.protonmail-bridge/cache")
            .join(lock),
    );
    #[cfg(not(target_os = "linux"))]
    false
}

#[cfg(unix)]
fn held(path: &Path) -> bool {
    File::open(path)
        .is_ok_and(|f| matches!(f.try_lock_shared(), Err(std::fs::TryLockError::WouldBlock)))
}

#[cfg(windows)]
fn held(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    // Bridge holds a writable handle. Disallowing shared writes detects that handle;
    // an unlocked file left behind after exit opens successfully.
    File::options()
        .read(true)
        .share_mode(1 | 4)
        .open(path)
        .is_err_and(|e| e.raw_os_error() == Some(32))
}

impl State {
    pub fn poll_bridge(&mut self, now: f64, tx: &mut rune::Tx) -> bool {
        if self.screen != Screen::Accounts
            || !self.login.manual_open
            || (self.settings.origin.is_some() && !self.settings.connecting)
        {
            self.login.bridge_checked = None;
            self.login.bridge_seen = false;
            return false;
        }
        let interval = Duration::from_secs(2);
        tx.wake_after(interval);
        if self
            .login
            .bridge_checked
            .is_some_and(|last| now - last < interval.as_secs_f64())
        {
            return false;
        }
        self.login.bridge_checked = Some(now);
        let seen = running();
        std::mem::replace(&mut self.login.bridge_seen, seen) != seen
    }

    pub fn choose_bridge_certificate(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        let request = mail_core::Uuid::new_v4();
        self.login.certificate_request = Some(request);
        std::thread::spawn(move || {
            let Some(path) = rfd::FileDialog::new()
                .add_filter("PEM", &["pem", "crt"])
                .pick_file()
            else {
                return;
            };
            let result = read_certificate(&path);
            handle.update(move |s, _| {
                if !s.login.bridge_setup || s.login.certificate_request != Some(request) {
                    return;
                }
                match result {
                    Some(pem) => {
                        s.login.bridge_certificate = Some(pem);
                        s.notice.clear();
                    }
                    None => s.notice = Label::InvalidBridgeCert.get().into(),
                }
            });
        });
    }
}
fn read_certificate(path: &Path) -> Option<String> {
    let mut pem = String::new();
    File::open(path)
        .ok()?
        .take(32769)
        .read_to_string(&mut pem)
        .ok()?;
    let payload = pem
        .trim()
        .strip_prefix("-----BEGIN CERTIFICATE-----")?
        .strip_suffix("-----END CERTIFICATE-----")?;
    if pem.len() > 32768 || payload.contains("-----") {
        return None;
    }
    native_tls::Certificate::from_pem(pem.as_bytes()).ok()?;
    Some(pem)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[test]
    fn only_a_live_bridge_lock_enables_the_card() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bridge-v3.lock");
        assert!(!held(&path));
        let lock = File::create(&path).unwrap();
        assert!(!held(&path));
        lock.lock().unwrap();
        assert!(held(&path));
        drop(lock);
        assert!(!held(&path));
    }
}
