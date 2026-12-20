//! Screens and settings pages switch at once: nothing fades, slides or morphs between them.
use super::*;

/// Presses `trigger`, then checks that one frame later every element in `keys` already shows
/// where and how it rests, and those in `gone` have left.
fn switches_at_once(rt: &mut Runtime<State>, trigger: &str, keys: &[&str], gone: &[&str]) {
    let (x, y) = rt.find(trigger).expect(trigger);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    for key in gone {
        assert!(
            rt.presented(key).is_none(),
            "{key} still shows after {trigger}"
        );
    }
    let first: Vec<_> = keys.iter().map(|k| rt.presented(k)).collect();
    for _ in 0..60 {
        rt.frame(1. / 60.);
    }
    for (key, first) in keys.iter().zip(first) {
        let rest = rt.presented(key);
        assert!(rest.is_some(), "{key} is not shown after {trigger}");
        assert_eq!(first, rest, "{key} was still moving after {trigger}");
    }
}

#[test]
fn switching_between_mail_calendar_and_contacts_should_not_animate() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    switches_at_once(
        &mut rt,
        "context-calendar",
        &["calendar-view", "context-tabs"],
        &[],
    );
    switches_at_once(
        &mut rt,
        "context-contacts",
        &["contacts-view", "context-tabs"],
        &[],
    );
    switches_at_once(&mut rt, "context-mail", &["context-tabs"], &[]);
}

#[test]
fn opening_settings_and_changing_pages_should_not_animate() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    switches_at_once(
        &mut rt,
        "open-settings",
        &["settings-dialog", "settings-scroll"],
        &[],
    );
    switches_at_once(
        &mut rt,
        "settings-appearance",
        &["settings-dialog", "settings-scroll"],
        &[],
    );
    switches_at_once(
        &mut rt,
        "settings-accounts",
        &["settings-dialog", "settings-scroll"],
        &[],
    );
}

#[test]
fn account_setup_steps_should_switch_without_morphing() {
    let mut rt = runtime(State::default(), 1180.);
    press(&mut rt, "manual-setup");
    switches_at_once(
        &mut rt,
        "icloud",
        &["account-card"],
        &["google", "exchange"],
    );
}

#[test]
fn a_narrow_window_should_switch_from_the_letter_to_the_list_at_once() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 540.);
    switches_at_once(&mut rt, "back-list", &["mail-panes"], &["reader"]);
}

#[test]
fn opening_a_theme_editor_should_replace_its_page_at_once() {
    let mut s = State::default();
    crate::scenes::settings(&mut s, crate::settings::Tab::Appearance);
    let mut rt = runtime(s, 1180.);
    switches_at_once(
        &mut rt,
        "theme-claude-duplicate",
        &["theme-editor"],
        &["theme-claude-duplicate"],
    );
}

#[test]
fn a_menu_choice_that_switches_screens_should_leave_no_menu_behind() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "more-mail-actions");
    switches_at_once(&mut rt, "remind-mail", &[], &["more-mail-actions-list"]);
}

#[test]
fn a_menu_choice_that_opens_a_dialog_should_leave_no_menu_behind() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    let account = rt.state.selected_key.as_ref().unwrap().account;
    let (x, y) = rt.find(&format!("message-{account}-0")).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
    switches_at_once(
        &mut rt,
        "context-organize",
        &["thread-organizer"],
        &["message-menu"],
    );
}

#[test]
fn showing_every_license_should_replace_the_info_page_at_once() {
    let mut s = State::default();
    crate::scenes::settings(&mut s, crate::settings::Tab::Info);
    let mut rt = runtime(s, 1180.);
    switches_at_once(
        &mut rt,
        "info-licenses",
        &["settings-scroll"],
        &["info-licenses"],
    );
}

#[test]
fn a_narrow_window_should_switch_from_a_contact_to_the_directory_at_once() {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    let mut rt = runtime(s, 540.);
    switches_at_once(
        &mut rt,
        "contact-back",
        &["contacts-view"],
        &["contact-back"],
    );
}

#[test]
fn an_open_composer_should_leave_with_the_mail_screen_at_once() {
    let mut s = State::default();
    crate::scenes::compose(&mut s);
    let mut rt = runtime(s, 1180.);
    switches_at_once(
        &mut rt,
        "context-calendar",
        &["calendar-view"],
        &["compose-window", "draft-dock"],
    );
}

#[test]
fn a_dialog_should_close_with_its_backdrop_at_once() {
    let mut s = State::default();
    crate::scenes::calendar(&mut s);
    s.calendar.period = crate::calendar::Period::Week;
    s.new_tag(None, "calendar-new-tag");
    let mut rt = runtime(s, 1180.);
    switches_at_once(
        &mut rt,
        "cancel-tag",
        &["calendar-view"],
        &["tag-dialog", "tag-dialog-backdrop"],
    );
}

#[test]
fn switching_from_week_to_day_should_keep_the_hours_in_view() {
    let mut s = State::default();
    // In the current week the live time marker replaces the 14:00 label near that hour.
    s.calendar.date += chrono::Duration::weeks(1);
    crate::scenes::calendar(&mut s);
    s.calendar.period = crate::calendar::Period::Week;
    let mut rt = runtime(s, 1180.);
    rt.update(|_, tx| tx.scroll_to_instant("calendar-time-scroll", 0., 600.));
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    let before = rt.find("calendar-hour-14").expect("14:00 shows");
    press(&mut rt, "view-day");
    assert_eq!(rt.find("calendar-hour-14"), Some(before));
}

#[test]
fn cancelling_a_new_theme_should_return_to_the_same_place_in_appearance() {
    let mut s = State::default();
    crate::scenes::settings(&mut s, crate::settings::Tab::Appearance);
    let mut rt = Runtime::new(s, view, (1180., 440.), Env::new(true, 1.));
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    rt.update(|_, tx| tx.scroll_to_instant("settings-scroll", 0., 10_000.));
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    let before = rt.find("theme-create").expect("the create tile shows");
    press(&mut rt, "theme-create");
    press(&mut rt, "theme-cancel");
    assert_eq!(rt.find("theme-create"), Some(before));
}

#[test]
fn an_open_composer_should_return_with_the_mail_screen_at_once() {
    let mut s = State::default();
    crate::scenes::compose(&mut s);
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "context-calendar");
    switches_at_once(&mut rt, "context-mail", &["compose-window"], &[]);
}

#[test]
fn recipient_suggestions_should_leave_with_the_mail_screen_at_once() {
    let mut s = State::default();
    crate::scenes::compose(&mut s);
    s.composer.to = rune::TextEdit::default();
    s.contacts.people = [mail_engine::contacts::Contact {
        name: "Avery Chen".into(),
        email: "avery@example.org".into(),
        ..Default::default()
    }]
    .into_iter()
    .collect();
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "to");
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Ave".into()),
        mods: Default::default(),
    });
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert!(rt.find("recipient-choices").is_some());
    switches_at_once(
        &mut rt,
        "context-calendar",
        &["calendar-view"],
        &["recipient-choices"],
    );
}

#[test]
fn asking_to_close_a_draft_should_show_the_question_whole_at_once() {
    let mut s = State::default();
    crate::scenes::compose(&mut s);
    let mut rt = runtime(s, 1180.);
    switches_at_once(&mut rt, "compose-close", &["close-draft-confirmation"], &[]);
}
