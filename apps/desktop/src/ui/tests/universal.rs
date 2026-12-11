use super::*;
use crate::universal::Section;
use rune::{Key, KeyEvent, Mods};

fn key(rt: &mut Runtime<State>, key: Key) {
    let mods = Mods {
        cmd: matches!(key, Key::Command(_)),
        ..Default::default()
    };
    rt.key(KeyEvent { key, mods });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
}

fn workspace(screen: Screen, width: f32) -> Runtime<State> {
    let mut s = State::default();
    crate::scenes::contacts(&mut s);
    crate::scenes::calendar(&mut s);
    s.screen = screen;
    let mut rt = runtime(s, width);
    rt.on_key = Some(crate::shortcut);
    rt
}

#[test]
fn the_shortcut_should_find_and_open_a_contact_from_mail() {
    let mut rt = workspace(Screen::Mail, 1180.);
    key(&mut rt, Key::Command('k'));
    assert!(rt.find("universal-panel").is_some());
    key(&mut rt, Key::Text("Lea Park".into()));
    assert_eq!(rt.state.search.text, "Lea Park");
    assert!(rt.find("found-contact-lea@example.org").is_some());
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    assert!(rt.state.screen == Screen::Contacts);
    assert_eq!(
        rt.state.contacts.selected_person().unwrap().name,
        "Lea Park"
    );
    assert!(rt.find("universal-panel").is_none());
}

#[test]
fn mail_should_open_a_matching_appointment_on_its_day() {
    let mut rt = workspace(Screen::Mail, 375.);
    press(&mut rt, "search");
    key(&mut rt, Key::Text("winter".into()));
    press(&mut rt, "scope-calendar");
    let session = rt.state.universal.session.as_ref().unwrap();
    assert!(
        session
            .rows()
            .iter()
            .all(|h| h.section() == Section::Calendar)
    );
    let event = session.rows()[0].key();
    press(&mut rt, &event);
    assert!(rt.state.screen == Screen::Calendar);
    let (_, event) = rt.state.calendar.detail.as_ref().unwrap();
    assert_eq!(event.when.days().0, rt.state.calendar.date);
    assert_eq!(event.title, "Winter issue proofs");
}

#[test]
fn search_should_group_sections_and_keep_literal_matches_ahead_of_typos() {
    let mut rt = workspace(Screen::Contacts, 1180.);
    rt.update(|s, _| {
        let mut people = s.contacts.people.to_vec();
        people[0].name = "Stuido Editor".into();
        s.contacts.people = people.into_iter().collect();
    });
    press(&mut rt, "search");
    key(&mut rt, Key::Text("studio".into()));
    let rows = rt.state.universal.session.as_ref().unwrap().rows();
    assert_eq!(rows[0].section(), Section::Contacts);
    assert!(rows.iter().any(|r| r.section() == Section::Mail));
    assert!(rows.iter().any(|r| r.section() == Section::Calendar));
    assert_eq!(rows.last().unwrap().title, "Stuido Editor");
    press(&mut rt, "scope-mail");
    assert!(rt.find("found-contact-hello@example.com").is_none());
    press(&mut rt, "scope-all");
    assert!(rt.find("found-contact-hello@example.com").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.state.screen == Screen::Contacts && rt.state.universal.session.is_none());
}

#[test]
fn a_mail_result_from_calendar_should_open_the_right_account_and_folder() {
    let mut rt = workspace(Screen::Calendar, 1180.);
    key(&mut rt, Key::Command('k'));
    key(&mut rt, Key::Text("transcrpit".into()));
    let account = rt.state.accounts[1].id;
    press(&mut rt, &format!("found-mail-{account}-Inbox-3"));
    assert!(rt.state.screen == Screen::Mail);
    assert_eq!(rt.state.active, Some(account));
    assert_eq!(rt.state.folder, "Inbox");
}

#[test]
fn detailed_filters_should_open_from_the_search_icon_without_moving_the_page() {
    let mut rt = workspace(Screen::Mail, 1180.);
    let before = rt.find("messages");
    press(&mut rt, "search");
    assert!(rt.find("mail-filter-panel").is_none());
    press(&mut rt, "toggle-mail-filters");
    assert!(rt.find("mail-filter-panel").is_some());
    assert!(rt.find("universal-panel").is_none());
    assert_eq!(rt.find("messages"), before);
    key(&mut rt, Key::Escape);
    assert!(!rt.state.filters.open);
}

#[test]
fn choosing_a_manual_provider_should_leave_the_email_field_in_place() {
    let mut rt = runtime(State::default(), 375.);
    let before = rt.find("setup-email");
    press(&mut rt, "manual-setup");
    assert_eq!(rt.find("setup-email"), before);
    key(&mut rt, Key::Escape);
    assert!(rt.find("manual-setup-list").is_none());
    assert_eq!(rt.find("setup-email"), before);
}

#[test]
fn the_shortcut_should_search_from_settings_and_escape_should_keep_settings_open() {
    let mut rt = workspace(Screen::Mail, 1180.);
    press(&mut rt, "open-settings");
    key(&mut rt, Key::Command('k'));
    key(&mut rt, Key::Text("studio".into()));
    assert!(rt.find("found-contact-hello@example.com").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.find("settings-dialog").is_some());
    assert!(rt.find("universal-panel").is_none());
}

#[test]
fn earlier_mail_filters_should_leave_cross_view_results_available() {
    let mut rt = workspace(Screen::Mail, 1180.);
    rt.update(|s, _| s.filters.applied.unread = true);
    key(&mut rt, Key::Command('k'));
    key(&mut rt, Key::Text("Studio".into()));
    assert!(rt.find("found-contact-hello@example.com").is_some());
    assert!(
        rt.state
            .universal
            .session
            .as_ref()
            .unwrap()
            .rows()
            .iter()
            .any(|r| r.section() == Section::Calendar)
    );
    key(&mut rt, Key::Escape);
    assert!(rt.state.filters.applied.unread);
}

#[test]
fn the_sidebar_should_offer_a_full_width_new_mail_button() {
    let mut rt = workspace(Screen::Mail, 1180.);
    let [_, _, width, height] = rt.presented("compose").unwrap().0;
    assert!(width > 200. && height >= 40.);
    press(&mut rt, "compose");
    assert!(rt.state.draft_window.is_some());
}

#[test]
fn the_shortcut_should_work_with_an_appointment_open() {
    let mut rt = workspace(Screen::Mail, 1180.);
    key(&mut rt, Key::Command('k'));
    key(&mut rt, Key::Text("Winter issue proofs".into()));
    press(&mut rt, "scope-calendar");
    key(&mut rt, Key::Enter);
    assert!(rt.find("event-details").is_some());
    key(&mut rt, Key::Command('k'));
    key(&mut rt, Key::Text("Lea Park".into()));
    press(&mut rt, "found-contact-lea@example.org");
    assert!(rt.state.screen == Screen::Contacts);
}

#[test]
fn the_shortcut_should_work_without_losing_a_draft_while_typing() {
    let mut rt = workspace(Screen::Mail, 1180.);
    press(&mut rt, "compose");
    press(&mut rt, "body");
    key(&mut rt, Key::Text("Unfinished".into()));
    key(&mut rt, Key::Command('k'));
    key(&mut rt, Key::Text("Lea Park".into()));
    assert!(rt.find("found-contact-lea@example.org").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.state.draft_window.is_some());
    assert!(rt.find("body").is_some());
}
