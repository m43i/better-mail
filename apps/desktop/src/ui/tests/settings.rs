use super::*;
use rune::{Key, KeyEvent};

#[test]
fn rail_settings_opens_at_ninety_percent_and_returns_to_each_context() {
    for width in [375., 1180.] {
        let mut state = State::default();
        crate::scenes::mailbox(&mut state);
        let mut rt = runtime(state, width);
        for (key, screen) in [
            ("context-mail", Screen::Mail),
            ("context-contacts", Screen::Contacts),
            ("context-calendar", Screen::Calendar),
        ] {
            press(&mut rt, key);
            let ([x, y, w, h], _) = rt.presented("open-settings").unwrap();
            assert!(width - (x + w) <= 16. && 760. - (y + h) <= 16.);
            press(&mut rt, "open-settings");
            let ([x, y, w, h], _) = rt.presented("settings-dialog").unwrap();
            for (actual, expected) in [
                (x, width * 0.05),
                (y, 48. + (760. - 48.) * 0.05),
                (w, width * 0.9),
                (h, (760. - 48.) * 0.9),
            ] {
                assert!(
                    (actual - expected).abs() < 2.,
                    "{actual} expected {expected}"
                );
            }
            rt.update(|_, tx| tx.scroll_into_view("settings-add-account"));
            for _ in 0..45 {
                rt.frame(1. / 60.);
            }
            press(&mut rt, "settings-add-account");
            press(&mut rt, "setup-email");
            rt.key(KeyEvent {
                key: Key::Text("new@icloud.com".into()),
                mods: Default::default(),
            });
            press(&mut rt, "continue");
            assert!(rt.find("account-password").is_some());
            press(&mut rt, "settings-close");
            assert!(rt.find("settings-dialog").is_none() && rt.state.screen == screen);
        }
    }
}

#[test]
fn signature_picker_keeps_edits_separate_and_mail_defaults_survive_close() {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    let account = state.accounts[0].id;
    let other = state.accounts[1].id;
    let mut rt = runtime(state, 1180.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-signatures");
    press(&mut rt, "settings-signature");
    rt.key(KeyEvent {
        key: Key::Text("Studio North".into()),
        mods: Default::default(),
    });
    press(&mut rt, "settings-account-picker");
    press(&mut rt, &format!("settings-select-{other}"));
    assert_eq!(rt.state.settings.signature_edits[&other].text, "");
    press(&mut rt, "settings-mail");
    press(&mut rt, "settings-mark-read");
    press(&mut rt, "settings-compose");
    press(&mut rt, "settings-account-picker");
    press(&mut rt, &format!("settings-select-{other}"));
    press(&mut rt, "settings-close");
    assert!(!rt.state.preferences.mark_read_on_open);
    assert_eq!(rt.state.preferences.default_sender, Some(other.to_string()));
    assert_eq!(
        rt.state.preferences.signatures[&account.to_string()],
        "Studio North"
    );
}

#[test]
fn refresh_cadence_uses_the_selected_interval_and_respects_manual_mode() {
    use mail_engine::SyncInterval;
    use std::time::{Duration, Instant};
    let mut state = State::default();
    let start = Instant::now();
    for minute in [0, 1, 2, 3] {
        state.preferences.sync_interval = SyncInterval::Manual;
        assert!(!state.auto_sync_due(start + Duration::from_secs(minute * 60)));
    }
    state.preferences.sync_interval = SyncInterval::FiveMinutes;
    assert!(!state.auto_sync_due(start + Duration::from_secs(8 * 60 - 1)));
    assert!(state.auto_sync_due(start + Duration::from_secs(8 * 60)));
    assert!(!state.auto_sync_due(start + Duration::from_secs(8 * 60 + 3)));
}

#[test]
fn compact_settings_navigation_and_preferences_are_editable() {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    let mut rt = runtime(state, 375.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-navigation");
    let index = rt.find("settings-appearance").unwrap();
    assert!(index.0 > 0.);
    press(&mut rt, "settings-appearance");
    assert!(!rt.state.settings.navigation_open);
    assert!(rt.find("appearance-system").is_some());
}

#[test]
fn preferences_controls_save_the_values_their_features_consume() {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    let mut rt = runtime(state, 1180.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-sync-interval");
    press(&mut rt, "settings-sync-interval-2");
    assert_eq!(
        rt.state.preferences.sync_interval,
        mail_engine::SyncInterval::FiveMinutes
    );
    press(&mut rt, "settings-mail");
    for key in ["settings-group", "settings-snippets", "settings-density"] {
        press(&mut rt, key);
    }
    press(&mut rt, "settings-compose");
    for key in [
        "settings-reply-all",
        "settings-quote",
        "settings-bcc",
        "settings-undo-delay",
        "settings-undo-delay-2",
    ] {
        press(&mut rt, key);
    }
    press(&mut rt, "settings-notifications");
    assert!(rt.find("settings-notify-preview").is_some());
    press(&mut rt, "settings-notify-in-app");
    assert!(rt.find("settings-notify-attention").is_none());
    press(&mut rt, "settings-notify-badge");
    press(&mut rt, "settings-notify");
    press(&mut rt, "settings-notify-preview");
    press(&mut rt, "settings-notify-attention");
    press(&mut rt, "settings-privacy");
    press(&mut rt, "settings-confirm-links");
    press(&mut rt, "settings-close");
    let prefs = &rt.state.preferences;
    assert!(prefs.compact_list && prefs.reply_all_by_default && prefs.bcc_self);
    assert!(prefs.notify_new_mail && prefs.notify_preview && !prefs.notify_in_app);
    assert!(!prefs.notify_badge && !prefs.notify_attention);
    assert!(
        !prefs.group_by_conversation
            && !prefs.show_snippets
            && !prefs.quote_replies
            && !prefs.confirm_external_links
    );
    assert_eq!(prefs.undo_send_seconds, 10);
}

#[test]
fn mailbox_behavior_is_per_account_and_permanent_delete_requires_a_second_action() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let account = s.accounts[0].id;
    let other = s.accounts[1].id;
    let source = s.selected_key.clone().unwrap();
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-accounts");
    press(&mut rt, &format!("mailbox-options-{account}"));
    press(&mut rt, "delete-behavior");
    press(&mut rt, "delete-behavior-2");
    press(&mut rt, "draft-location");
    press(&mut rt, "draft-location-1");
    assert_eq!(
        rt.state.preferences.mailboxes[&account.to_string()].drafts,
        mail_engine::DraftDestination::Account
    );
    assert_eq!(
        rt.state.delete_behavior(account),
        mail_engine::DeleteBehavior::Permanent
    );
    assert_eq!(
        rt.state.delete_behavior(other),
        mail_engine::DeleteBehavior::Trash
    );
    press(&mut rt, "settings-close");
    press(&mut rt, "more-mail-actions");
    press(&mut rt, "trash");
    assert_eq!(rt.state.delete_prompt, Some(source));
    press(&mut rt, "cancel-delete");
    assert!(rt.state.delete_prompt.is_none());
}
