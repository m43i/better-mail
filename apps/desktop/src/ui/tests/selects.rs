//! Selects and popovers open over the window, so nothing around them moves.
use super::*;
use mail_engine::SyncInterval;

#[test]
fn a_select_should_open_over_the_page_and_close_once_a_choice_is_picked() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "open-settings");
    let below = rt.find("settings-manage-accounts");
    press(&mut rt, "settings-sync-interval");
    assert!(rt.find("settings-sync-interval-list").is_some());
    assert_eq!(rt.find("settings-manage-accounts"), below);
    press(&mut rt, "settings-sync-interval-2");
    assert_eq!(
        rt.state.preferences.sync_interval,
        SyncInterval::FiveMinutes
    );
    assert!(rt.find("settings-sync-interval-list").is_none());
}

#[test]
fn the_compact_settings_navigation_should_list_its_pages_over_the_page() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 375.);
    press(&mut rt, "open-settings");
    let page = rt.find("settings-scroll");
    press(&mut rt, "settings-navigation");
    assert!(rt.find("settings-navigation-list").is_some());
    assert_eq!(rt.find("settings-scroll"), page);
}
