//! A Wayland activation request can just mark an existing window urgent.
//! On an explicit notification click, focus our mapped window on its workspace.
use serde::Deserialize;
use std::{process::Command, time::Duration};

#[derive(Deserialize)]
struct Client {
    pid: i64,
    address: String,
    mapped: bool,
}

fn address(clients: &[u8], pid: u32) -> Option<String> {
    let clients: Vec<Client> = serde_json::from_slice(clients).ok()?;
    clients
        .into_iter()
        .find(|c| {
            c.mapped
                && c.pid == i64::from(pid)
                && c.address.strip_prefix("0x").is_some_and(|hex| {
                    !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit())
                })
        })
        .map(|c| c.address)
}

pub(super) fn focus() {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    std::thread::spawn(|| {
        // Restoring from the tray creates a fresh surface asynchronously.
        for delay in [0, 60, 120, 240, 480] {
            std::thread::sleep(Duration::from_millis(delay));
            let Ok(clients) = Command::new("hyprctl").args(["-j", "clients"]).output() else {
                return;
            };
            if !clients.status.success() {
                return;
            }
            let Some(addr) = address(&clients.stdout, std::process::id()) else {
                continue;
            };
            let target = format!("address:{addr}");
            let dispatch = format!(r#"hl.dsp.focus({{ window = "{target}" }})"#);
            let result = Command::new("hyprctl")
                .args(["dispatch", &dispatch])
                .output();
            if result.is_ok_and(|r| !r.status.success()) {
                // Older Hyprland versions use the pre-Lua dispatcher.
                let _ = Command::new("hyprctl")
                    .args(["dispatch", "focuswindow", &target])
                    .output();
            }
            return;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mapped_window_from_this_process_should_be_activated() {
        let clients = br#"[
            {"pid":42,"address":"0xf00","mapped":false},
            {"pid":6,"address":"0xabc","mapped":true,"class":"com.bettermail.Desktop"},
            {"pid":42,"address":"0x1234","mapped":true,"workspace":{"id":7}}
        ]"#;
        assert_eq!(address(clients, 42).as_deref(), Some("0x1234"));
        assert_eq!(address(clients, 9), None);
    }

    #[test]
    fn only_hexadecimal_window_addresses_should_enter_a_dispatch_expression() {
        assert_eq!(
            address(br#"[{"pid":1,"address":"0x1()","mapped":true}]"#, 1),
            None
        );
    }
}
