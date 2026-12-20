//! Filing for later with a return time, dealing with mail in Power through, and what Focus shows
//! about conversations that return.
use super::*;
use crate::comeback::choices;
use mail_engine::{
    comeback::Comeback,
    threads::{MessageKey, Pile},
};

fn scene(build: fn(&mut State)) -> State {
    let mut s = State::default();
    build(&mut s);
    s
}

fn message(s: &State, id: &str) -> MessageKey {
    s.book
        .conversations()
        .flat_map(|t| &t.members)
        .find(|m| m.key.id == id)
        .map(|m| m.key.clone())
        .expect("in the book")
}

/// Shows a message in the reader as a finished open does, without the network.
fn show(s: &mut State, key: &MessageKey) {
    let mail = s.book.copy(key).expect("in the book").1.clone();
    s.selected = crate::scenes::letter(&mail.from, &mail.subject, "Hello").map(|l| (mail, l));
    s.selected_key = Some(key.clone());
}

/// Power through at its first message, read in a wide window.
fn stepping(build: fn(&mut State)) -> (Runtime<State>, MessageKey) {
    let mut s = scene(build);
    s.start_triage();
    let key = s.triage.as_ref().unwrap().queue[0].clone();
    show(&mut s, &key);
    (runtime(s, 1440.), key)
}

fn type_key(rt: &mut Runtime<State>, text: &str) {
    let event = rune::KeyEvent {
        key: rune::Key::Text(text.into()),
        mods: rune::Mods::default(),
    };
    rt.update(|s, tx| {
        crate::shortcut(s, &event, tx);
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
}

fn position(rt: &Runtime<State>) -> usize {
    rt.state.triage.as_ref().expect("a session").position
}

/// Whether the list no longer shows a message.
fn gone(rt: &Runtime<State>, key: &MessageKey) -> bool {
    !rt.state.list_rows().iter().any(|row| row.key == *key)
}

fn filed(s: &State, key: &MessageKey) -> (Pile, Option<i64>) {
    let thread = s.thread_for(key).expect("a conversation");
    (s.shown_pile(thread), s.returns_at(thread))
}

#[test]
fn power_through_offers_every_way_to_deal_with_a_message() {
    let (rt, _) = stepping(crate::scenes::focus);
    for key in ["archive", "trash", "move", "file-aside", "file-later"] {
        assert!(rt.find(key).is_some(), "{key}");
    }
}

#[test]
fn the_controls_of_power_through_fit_beside_the_others_in_every_language() {
    use crate::i18n::Language;
    for language in [Language::English, Language::German, Language::French] {
        for width in [871., 1048., 1180., 1448., 1800.] {
            let mut s = scene(crate::scenes::focus);
            s.appearance.language = language;
            s.start_triage();
            let key = s.triage.as_ref().unwrap().queue[0].clone();
            show(&mut s, &key);
            let rt = runtime(s, width);
            let later = rt.presented("file-later").expect("Reply later").0;
            let star = rt.presented("star-flag").expect("Star").0;
            let more = rt.presented("more-mail-actions").expect("More").0;
            assert!(
                later[0] + later[2] <= star[0],
                "{language:?} at {width}: {later:?} {star:?}"
            );
            assert!(more[0] + more[2] <= width, "{language:?} at {width}");
        }
    }
}

#[test]
fn a_narrow_window_keeps_every_way_to_deal_with_a_message_in_view() {
    let mut s = scene(crate::scenes::focus);
    s.start_triage();
    let key = s.triage.as_ref().unwrap().queue[0].clone();
    show(&mut s, &key);
    let rt = runtime(s, 375.);
    for key in [
        "archive",
        "trash",
        "move",
        "file-aside",
        "file-later",
        "more-mail-actions",
    ] {
        let (x, _) = rt.find(key).expect(key);
        assert!(x > 0. && x < 375., "{key} at {x}");
    }
}

#[test]
fn archiving_and_deleting_in_power_through_go_on_to_the_next_message() {
    for (control, shortcut) in [("archive", "e"), ("trash", "d"), ("trash", "#")] {
        let (mut rt, key) = stepping(crate::scenes::focus);
        press(&mut rt, control);
        assert_eq!(position(&rt), 1, "{control}");
        assert!(gone(&rt, &key), "{control}");
        let (mut rt, key) = stepping(crate::scenes::focus);
        type_key(&mut rt, shortcut);
        assert_eq!(position(&rt), 1, "{shortcut}");
        assert!(gone(&rt, &key), "{shortcut}");
    }
}

#[test]
fn moving_in_power_through_finds_the_folder_by_name_and_goes_on() {
    let (mut rt, key) = stepping(crate::scenes::focus);
    type_key(&mut rt, "m");
    assert!(rt.find("folder-filter").is_some());
    rt.update(|s, _| s.folder_filter = rune::TextEdit::new("arch"));
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    assert!(rt.find("move-Archive").is_some());
    press(&mut rt, "move-Archive");
    assert!(rt.state.screen == crate::state::Screen::Mail);
    assert_eq!(position(&rt), 1);
    assert!(gone(&rt, &key));
}

#[test]
fn setting_aside_asks_when_the_conversation_returns() {
    let (mut rt, key) = stepping(crate::scenes::focus);
    press(&mut rt, "file-aside");
    assert!(rt.find("return-menu").is_some());
    assert_eq!(position(&rt), 0, "nothing is filed before a choice");
    let expected = choices()[0].1;
    press(&mut rt, "return-0");
    assert!(rt.find("return-menu").is_none());
    assert_eq!(filed(&rt.state, &key), (Pile::SetAside, Some(expected)));
    assert_eq!(position(&rt), 1);
}

#[test]
fn a_number_picks_a_return_time() {
    let (mut rt, key) = stepping(crate::scenes::focus);
    type_key(&mut rt, "l");
    let expected = choices()[1].1;
    type_key(&mut rt, "2");
    assert_eq!(filed(&rt.state, &key), (Pile::ReplyLater, Some(expected)));
}

#[test]
fn the_same_key_twice_files_without_a_date() {
    let (mut rt, key) = stepping(crate::scenes::focus);
    type_key(&mut rt, "a");
    type_key(&mut rt, "a");
    assert_eq!(filed(&rt.state, &key), (Pile::SetAside, None));
    assert_eq!(position(&rt), 1);
}

#[test]
fn a_date_of_the_users_own_needs_to_be_to_come() {
    let (mut rt, key) = stepping(crate::scenes::focus);
    press(&mut rt, "file-later");
    press(&mut rt, "return-custom");
    rt.update(|s, _| s.return_time.date = rune::TextEdit::new("2020-01-01"));
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    rt.update(|s, _| s.file_until_custom_time());
    assert_eq!(position(&rt), 0, "a past date files nothing");
    rt.update(|s, _| s.return_time.date = rune::TextEdit::new("2099-01-01"));
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "return-set");
    let (pile, at) = filed(&rt.state, &key);
    assert_eq!(pile, Pile::ReplyLater);
    assert_eq!(
        at.map(crate::comeback::returns),
        Some("1 Jan 2099 08:00".into())
    );
}

#[test]
fn a_chosen_return_time_outside_power_through_files_the_open_message() {
    let mut s = scene(crate::scenes::focus);
    let key = message(&s, "2");
    show(&mut s, &key);
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "file-aside");
    press(&mut rt, "return-none");
    assert_eq!(filed(&rt.state, &key), (Pile::SetAside, None));
}

#[test]
fn focus_heads_its_sections_and_starts_with_what_returned() {
    let mut s = scene(crate::scenes::focus_returns);
    s.clear_reader();
    let rt = runtime(s, 1180.);
    let top = |key: &str| rt.find(key).expect(key).1;
    assert!(top("focus-back") < top("focus-new"));
    assert!(top("focus-new") < top("focus-aside"));
    assert!(top("focus-aside") < top("focus-starred"));
    assert!(rt.find("next-return").is_some());
    let listed: Vec<_> = rt.state.list_rows().into_iter().map(|r| r.key.id).collect();
    assert_eq!(
        listed,
        ["r0", "1", "2", "7", "8"],
        "waiting ones are left out"
    );
}

#[test]
fn the_next_return_opens_the_pile_it_waits_in() {
    let mut s = scene(crate::scenes::focus_returns);
    s.clear_reader();
    s.preferences.compact_list = true;
    s.preferences.show_snippets = false;
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "next-return");
    assert_eq!(rt.state.pile, Pile::SetAside);
}

#[test]
fn next_on_a_returned_conversation_is_done_with_it() {
    let (mut rt, key) = stepping(crate::scenes::focus_returns);
    assert_eq!(key.id, "r0", "returned conversations come first");
    type_key(&mut rt, "j");
    let thread = rt.state.thread_for(&key).unwrap();
    assert!(!rt.state.is_back(thread));
    assert_eq!(position(&rt), 1);
}

#[test]
fn skipping_a_returned_conversation_keeps_it_read_and_back() {
    let (mut rt, key) = stepping(crate::scenes::focus_returns);
    type_key(&mut rt, "s");
    let thread = rt.state.thread_for(&key).unwrap();
    assert!(rt.state.is_back(thread));
    assert!(rt.state.book.copy(&key).unwrap().1.read);
}

#[test]
fn inboxes_list_returned_conversations_first() {
    let mut s = scene(crate::scenes::focus_returns);
    s.all_inboxes();
    assert_eq!(s.list_rows()[0].key.id, "r0");
}

#[test]
fn the_reader_says_when_a_conversation_returns_and_can_bring_it_back() {
    let mut s = scene(crate::scenes::focus_returns);
    let key = message(&s, "r1");
    assert!(matches!(
        s.thread_for(&key).unwrap().comeback,
        Comeback::At(_)
    ));
    show(&mut s, &key);
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("return-note").is_some());
    press(&mut rt, "return-early");
    assert_eq!(filed(&rt.state, &key), (Pile::Inbox, None));
    assert!(rt.find("return-note").is_none());
}

/// Presses a key that types nothing.
fn press_key(rt: &mut Runtime<State>, key: rune::Key) {
    let event = rune::KeyEvent {
        key,
        mods: rune::Mods::default(),
    };
    rt.update(|s, tx| {
        crate::shortcut(s, &event, tx);
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
}

#[test]
fn the_reading_pane_shows_the_day_while_no_message_is_open() {
    let rt = runtime(scene(crate::calendar::overview::scene), 1440.);
    assert!(rt.find("day-overview").is_some());
    assert!(rt.find("overview-next").is_some());
    assert!(rt.find("overview-join").is_some(), "joins from here");
    for reminder in [81, 82] {
        let id = mail_core::Uuid::from_u128(reminder);
        assert!(rt.find(&format!("complete-{id}")).is_some());
    }
    assert!(rt.find("next-appointment").is_none(), "said once");
}

#[test]
fn escape_the_close_button_and_focus_each_lead_back_to_the_day() {
    for way in ["escape", "close-message", "focus"] {
        let mut s = scene(crate::calendar::overview::scene);
        let key = message(&s, "2");
        show(&mut s, &key);
        let mut rt = runtime(s, 1440.);
        assert!(rt.find("day-overview").is_none());
        assert!(
            rt.find("next-appointment-join").is_some(),
            "an appointment that is about to start stays in view"
        );
        if way == "escape" {
            press_key(&mut rt, rune::Key::Escape);
        } else {
            press(&mut rt, way);
        }
        assert!(rt.find("day-overview").is_some(), "{way}");
    }
}

#[test]
fn archiving_the_open_message_leads_back_to_the_day() {
    let mut s = scene(crate::calendar::overview::scene);
    let key = message(&s, "2");
    show(&mut s, &key);
    let mut rt = runtime(s, 1440.);
    press(&mut rt, "archive");
    assert!(rt.find("day-overview").is_some());
}

#[test]
fn the_day_follows_the_last_message_of_power_through() {
    let mut s = scene(crate::calendar::overview::scene);
    let queue = s.power_through_queue();
    s.triage = Some(crate::triage::Triage {
        position: queue.len(),
        waiting: false,
        queue,
    });
    let rt = runtime(s, 1440.);
    assert!(rt.find("triage-done").is_some());
    assert!(rt.find("day-overview").is_some());
}

#[test]
fn completing_a_reminder_in_the_day_takes_it_off() {
    let mut rt = runtime(scene(crate::calendar::overview::scene), 1440.);
    let done = format!("complete-{}", mail_core::Uuid::from_u128(81));
    press(&mut rt, &done);
    assert!(rt.find(&done).is_none());
}

#[test]
fn an_appointment_in_the_day_opens_in_the_calendar() {
    let mut rt = runtime(scene(crate::calendar::overview::scene), 1440.);
    press(&mut rt, "overview-next-open");
    assert!(rt.state.screen == crate::state::Screen::Calendar);
    assert_eq!(
        rt.state
            .calendar
            .detail
            .as_ref()
            .map(|(_, e)| e.id.as_str()),
        Some("next")
    );
}
