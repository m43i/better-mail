//! The window header: context tabs on the leading edge, universal search on the trailing edge.
use super::*;
use crate::i18n::Language;
use crate::ui::header::{CONTEXTS, LABELLED_TABS, SEARCH_ROOM};
use rune::{Key, KeyEvent, Mods};

const TABS: [&str; 4] = [
    "context-mail",
    "context-calendar",
    "context-reminders",
    "context-contacts",
];

fn mailbox(width: f32, language: Language) -> Runtime<State> {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.appearance.language = language;
    let mut rt = runtime(s, width);
    rt.on_key = Some(crate::shortcut);
    rt
}

fn rect(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    rt.presented(key).expect(key).0
}

fn command(rt: &mut Runtime<State>, c: char) {
    rt.key(KeyEvent {
        key: Key::Command(c),
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
    });
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
}

#[test]
fn pressing_each_context_tab_should_open_its_view() {
    for width in [375., 1180.] {
        let mut rt = mailbox(width, Language::English);
        for (key, screen) in TABS.into_iter().zip(CONTEXTS).rev() {
            press(&mut rt, key);
            assert!(rt.state.screen == screen, "{key} at {width}");
            assert!(rt.find(key).is_some(), "{key} left the header at {width}");
        }
    }
}

#[test]
fn a_context_tab_pressed_over_settings_should_close_them_and_open_its_view() {
    let mut rt = mailbox(1180., Language::English);
    press(&mut rt, "open-settings");
    assert!(rt.find("settings-dialog").is_some());
    press(&mut rt, "context-calendar");
    assert!(rt.state.settings.origin.is_none() && rt.find("settings-dialog").is_none());
    assert!(rt.state.screen == Screen::Calendar);
}

#[test]
fn the_context_tabs_should_sit_in_the_header_and_leave_the_full_width_to_the_view() {
    let rt = mailbox(1180., Language::English);
    assert!(rt.presented("context-rail").is_none());
    let [_, tabs_y, _, tabs_h] = rect(&rt, "context-tabs");
    assert!(tabs_y + tabs_h <= 48.);
    let [x, _, w, _] = rect(&rt, "mail-shell");
    assert!(
        x.abs() < 1. && (x + w - 1180.).abs() < 1.,
        "mail shell {x} {w}"
    );
    let [gear_x, gear_y, ..] = rect(&rt, "open-settings");
    let [search_x, ..] = rect(&rt, "mail-search-bar");
    assert!(gear_y < 48. && gear_x < search_x);
}

#[test]
fn the_context_tabs_should_show_labels_from_the_breakpoint_and_never_meet_the_search_field() {
    for language in [Language::English, Language::German, Language::French] {
        let rt = mailbox(LABELLED_TABS, language);
        let [search_x, _, search_w, _] = rect(&rt, "mail-search-bar");
        assert!(
            search_w >= SEARCH_ROOM - 1.,
            "{language:?}: search is {search_w} wide"
        );
        let [gear_x, _, gear_w, _] = rect(&rt, "open-settings");
        assert!(
            gear_x + gear_w + 16. <= search_x + 0.5,
            "{language:?}: tabs reach {} and search starts at {search_x}",
            gear_x + gear_w
        );
        for key in TABS {
            assert!(
                rect(&rt, key)[2] > 60.,
                "{language:?}: {key} lost its label"
            );
        }
    }
}

#[test]
fn the_context_tabs_should_collapse_to_icons_below_the_breakpoint() {
    for width in [375., LABELLED_TABS - 1.] {
        let rt = mailbox(width, Language::German);
        for key in TABS {
            let w = rect(&rt, key)[2];
            assert!(w <= 36.5, "{key} is {w} wide at {width}");
        }
        let [search_x, _, search_w, _] = rect(&rt, "mail-search-bar");
        assert!(search_x + search_w <= width && search_w > 160.);
    }
}

#[test]
fn ctrl_or_cmd_with_a_number_should_switch_context() {
    let mut rt = mailbox(1180., Language::English);
    for (i, screen) in CONTEXTS.into_iter().enumerate().rev() {
        let digit = char::from_digit(i as u32 + 1, 10).unwrap();
        command(&mut rt, digit);
        assert!(rt.state.screen == screen, "Ctrl+{digit}");
    }
    command(&mut rt, '5');
    assert!(rt.state.screen == Screen::Mail);
}

#[test]
fn reminders_due_today_should_mark_their_tab() {
    let mut s = State::default();
    crate::reminders::scene(&mut s);
    let rt = runtime(s, 1180.);
    let [dot_x, dot_y, ..] = rect(&rt, "reminders-due");
    let [x, y, w, h] = rect(&rt, "context-reminders");
    assert!(dot_x > x && dot_x < x + w && dot_y > y && dot_y < y + h);
}

#[test]
fn ctrl_k_should_open_search_with_results_under_the_field_and_inside_the_window() {
    for width in [375., 720., 1180.] {
        let mut rt = mailbox(width, Language::English);
        command(&mut rt, 'k');
        assert!(
            rt.state.universal.session.is_some(),
            "search closed at {width}"
        );
        let [bar_x, bar_y, bar_w, bar_h] = rect(&rt, "mail-search-bar");
        let [x, y, w, _] = rect(&rt, "universal-panel");
        assert!(y >= bar_y + bar_h, "results cover the field at {width}");
        assert!(
            x >= 0. && x + w <= width,
            "results leave the window at {width}"
        );
        if width >= 720. {
            assert!(
                (x + w - (bar_x + bar_w)).abs() < 1.,
                "results do not line up with the field's end at {width}"
            );
        }
    }
}
