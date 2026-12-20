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

fn reader() -> Runtime<State> {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    runtime(s, 1180.)
}

fn command(key: char) -> rune::KeyEvent {
    rune::KeyEvent {
        key: rune::Key::Command(key),
        mods: rune::Mods {
            cmd: true,
            ..Default::default()
        },
    }
}

#[test]
fn app_shortcuts_should_wait_while_a_popover_is_open() {
    let mut rt = reader();
    press(&mut rt, "more-mail-actions");
    rt.update(|s, tx| assert!(!crate::shortcut(s, &command('n'), tx)));
    assert!(rt.state.draft_window.is_none());
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    assert!(!rt.state.more_mail_actions);
    rt.update(|s, tx| assert!(crate::shortcut(s, &command('n'), tx)));
    assert!(rt.state.draft_window.is_some());
}

#[test]
fn app_shortcuts_should_wait_while_a_message_menu_is_open() {
    let mut rt = reader();
    let account = rt.state.selected_key.as_ref().unwrap().account;
    let (x, y) = rt.find(&format!("message-{account}-0")).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    rt.frame(1. / 60.);
    assert!(rt.state.message_menu.is_some());
    rt.update(|s, tx| assert!(!crate::shortcut(s, &command('n'), tx)));
    assert!(rt.state.draft_window.is_none());
}

#[test]
fn more_actions_should_open_over_the_letter_and_close_once_one_is_chosen() {
    let mut rt = reader();
    let letter = rt.find("message-details");
    press(&mut rt, "more-mail-actions");
    assert!(rt.find("more-mail-actions-list").is_some());
    assert_eq!(rt.find("message-details"), letter);
    press(&mut rt, "read-flag");
    assert!(!rt.state.more_mail_actions);
    assert!(rt.find("more-mail-actions-list").is_none());
}

#[test]
fn the_compact_settings_navigation_should_open_a_page_from_the_keyboard() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 375.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-navigation");
    let mut press_key = |key| {
        rt.key(rune::KeyEvent {
            key,
            mods: Default::default(),
        });
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
    };
    press_key(rune::Key::Down);
    press_key(rune::Key::Down);
    press_key(rune::Key::Enter);
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
    assert!(rt.state.settings.tab == crate::settings::Tab::Sync);
    assert!(!rt.state.settings.navigation_open);
}

#[test]
fn a_conversations_letters_should_open_over_the_letter_and_close_once_one_is_picked() {
    let mut rt = reader();
    let letter = rt.find("message-details");
    press(&mut rt, "thread-members");
    assert!(rt.find("thread-members-list").is_some());
    assert_eq!(rt.find("message-details"), letter);
    let account = rt.state.accounts[0].id;
    press(&mut rt, &format!("member-{account}-Inbox-5"));
    assert!(rt.state.expanded_thread.is_none());
    assert!(rt.find("thread-members-list").is_none());
}

fn chooser(s: &State, _: &mut rune::Cx<State>) -> El {
    use crate::ui::select::{Choice, Select};
    let p = Palette::from_colors(&s.appearance.colors(true, None, false));
    let chosen = s.preferences.confirm_external_links;
    col()
        .child(
            Select::new("pick", "Calendar")
                .choices([
                    Choice::new("pick-default", "Default calendar", chosen, |_| {})
                        .under("alex@example.org"),
                ])
                .view(s, p),
        )
        .children(crate::ui::select::floating())
}

fn spoken(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .and_then(|e| e.label)
}

#[test]
fn a_select_should_name_its_choice_with_the_heading_it_sits_under() {
    let mut s = State::default();
    s.preferences.confirm_external_links = true;
    let mut rt = Runtime::new(s, chooser, (400., 300.), Env::new(true, 1.));
    rt.frame(0.);
    assert_eq!(
        spoken(&rt, "pick").as_deref(),
        Some("Calendar: Default calendar, alex@example.org")
    );
}

#[test]
fn a_select_whose_value_is_no_longer_offered_should_show_a_dash() {
    let mut s = State::default();
    s.preferences.confirm_external_links = false;
    let mut rt = Runtime::new(s, chooser, (400., 300.), Env::new(true, 1.));
    rt.frame(0.);
    assert_eq!(spoken(&rt, "pick").as_deref(), Some("Calendar: —"));
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("—")));
}

#[test]
fn the_compact_settings_navigation_should_keep_the_sidebar_colours() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let p = Palette::from_colors(&s.appearance.colors(true, None, false));
    assert_ne!(p.side, p.card, "the default theme tells the two apart");
    let mut rt = runtime(s, 375.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-navigation");
    let list = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("settings-navigation-list"))
        .expect("the navigation lists its pages");
    assert_eq!(list.fill, p.side);
}

#[test]
fn a_selects_chosen_option_should_read_in_the_selection_text_colour() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let p = Palette::from_colors(&s.appearance.colors(true, None, false));
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-sync-interval");
    let chosen = rt
        .elements()
        .into_iter()
        .filter(|e| e.path.contains("settings-sync-interval-list"))
        .filter(|e| e.text.is_some())
        .find(|e| e.text_color == Some(p.sidebar_selected_text));
    assert!(chosen.is_some(), "the chosen option reads on its selection");
}

#[test]
fn a_translucent_selection_should_show_as_it_does_on_the_sidebar() {
    let mut p = Palette::from_colors(&State::default().appearance.colors(false, None, false));
    p.side = rune::Color::BLACK;
    p.card = rune::Color::WHITE;
    p.selected = rune::Color::WHITE.alpha(0.4);
    let fill = p.selection();
    assert_eq!(fill.a, 1.);
    // Rune paints the sidebar's selection blended in sRGB: 40 % white over black is #666.
    let expected = rune::color::srgb_decode(0.4);
    assert!((fill.r - expected).abs() < 0.001, "{fill:?}");
}

#[test]
fn the_compact_settings_navigation_should_show_which_page_has_focus() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 375.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-navigation");
    // Rune reports a painted focus fill as the element's highlight.
    let highlight = |rt: &Runtime<State>| {
        rt.elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("settings-notifications"))
            .map_or(0., |e| e.hover)
    };
    assert_eq!(highlight(&rt), 0.);
    for _ in 0..2 {
        rt.key(rune::KeyEvent {
            key: rune::Key::Down,
            mods: Default::default(),
        });
        for _ in 0..20 {
            rt.frame(1. / 60.);
        }
    }
    assert_eq!(highlight(&rt), 1., "Notifications shows it has focus");
}

#[test]
fn a_resting_pointer_should_not_change_which_option_the_keyboard_picks() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.preferences.sync_interval = SyncInterval::OneMinute;
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-sync-interval");
    let (x, y) = rt.find("settings-sync-interval-4").expect("30 min");
    rt.pointer_move(x, y);
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    for key in [rune::Key::Down, rune::Key::Enter] {
        rt.key(rune::KeyEvent {
            key,
            mods: Default::default(),
        });
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
    }
    assert_eq!(
        rt.state.preferences.sync_interval,
        SyncInterval::FiveMinutes
    );
}

#[test]
fn a_popover_should_open_with_its_chosen_row_in_view() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 600.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-navigation");
    for key in [rune::Key::End, rune::Key::Enter] {
        rt.key(rune::KeyEvent {
            key,
            mods: Default::default(),
        });
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
    }
    assert!(rt.state.settings.tab == crate::settings::Tab::Info);
    press(&mut rt, "settings-navigation");
    let list = rt.presented("settings-navigation-list").expect("list").0;
    let info = rt.presented("settings-info").expect("Info").0;
    assert!(
        info[1] >= list[1] && info[1] + info[3] <= list[1] + list[3],
        "Info {info:?} lies outside the list {list:?}"
    );
}

#[test]
fn a_conversations_letters_should_show_which_one_has_focus() {
    let mut rt = reader();
    let Some(count) = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .find(|k| k.starts_with("thread-members"))
    else {
        panic!("a conversation with letters");
    };
    press(&mut rt, &count);
    rt.key(rune::KeyEvent {
        key: rune::Key::Down,
        mods: Default::default(),
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    let focused = rt
        .elements()
        .into_iter()
        .find(|e| e.focused)
        .expect("a letter has focus");
    assert_eq!(focused.hover, 1., "{:?} shows its focus", focused.key);
}

#[test]
fn a_conversations_letters_should_open_on_the_letter_being_read() {
    use mail_engine::threads::{Conversation, Member, MessageKey, Pile};
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let open = s.selected_key.clone().expect("a letter is open");
    let id = "<open@example.org>".to_owned();
    if let Some((mail, _)) = &mut s.selected {
        mail.internet_id = Some(id.clone());
    }
    // The conversation shows the letter's archived copy; the reader has its inbox copy.
    let shown = MessageKey {
        folder: "Archive".into(),
        ..open.clone()
    };
    let letter = |key: &MessageKey, n: u32| Member {
        key: key.clone(),
        mail: mail_core::Summary {
            id: key.id.clone(),
            from: format!("Sender {n}"),
            subject: "Plans".into(),
            date: format!("2026-12-{:02}T09:00:00Z", n + 1),
            internet_id: Some(format!("<{n}@example.org>")),
            ..Default::default()
        },
        other_copies: Vec::new(),
    };
    let mut members: Vec<_> = (0..14)
        .map(|n| {
            letter(
                &MessageKey {
                    id: format!("older-{n}"),
                    ..open.clone()
                },
                n,
            )
        })
        .collect();
    let mut last = letter(&shown, 20);
    last.mail.internet_id = Some(id);
    members.push(last);
    let thread = |members| Conversation {
        id: mail_core::Uuid::from_u128(99),
        name: String::new(),
        pile: Pile::Inbox,
        comeback: Default::default(),
        members,
    };
    // The first entry files the inbox copy under the conversation, as the engine does for
    // every copy; the second is the conversation as shown.
    s.book = [thread(vec![letter(&open, 0)]), thread(members)]
        .into_iter()
        .collect();
    let mut rt = runtime(s, 1180.);
    press(&mut rt, "thread-members");
    let list = rt.presented("thread-members-list").expect("list").0;
    let key = format!("member-{}-Archive-{}", shown.account, shown.id);
    let row = rt.presented(&key).expect("the open letter").0;
    assert!(
        row[1] >= list[1] && row[1] + row[3] <= list[1] + list[3],
        "the open letter {row:?} lies outside the list {list:?}"
    );
}

#[test]
fn a_menu_should_highlight_only_the_action_the_keyboard_moved_to() {
    let mut rt = reader();
    press(&mut rt, "more-mail-actions");
    let (x, y) = rt.find("remind-mail").expect("New reminder");
    rt.pointer_move(x, y);
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    rt.key(rune::KeyEvent {
        key: rune::Key::Up,
        mods: Default::default(),
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    let lit: Vec<_> = rt
        .elements()
        .into_iter()
        .filter(|e| e.hover > 0.5)
        .filter_map(|e| e.key)
        .filter(|k| ["remind-mail", "read-flag"].contains(&k.as_str()))
        .collect();
    assert_eq!(lit, ["read-flag"]);
}

#[test]
fn return_on_the_compact_settings_navigation_should_open_its_pages() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 600.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-add-account");
    press(&mut rt, "settings-navigation");
    for key in [rune::Key::Escape, rune::Key::Enter] {
        rt.key(rune::KeyEvent {
            key,
            mods: Default::default(),
        });
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
    }
    assert!(rt.state.settings.navigation_open);
    assert!(rt.state.notice.is_empty(), "{}", rt.state.notice);
}

#[test]
fn options_under_a_heading_should_name_it() {
    let mut s = State::default();
    s.preferences.confirm_external_links = true;
    let mut rt = Runtime::new(s, chooser, (400., 300.), Env::new(true, 1.));
    rt.frame(0.);
    press(&mut rt, "pick");
    assert_eq!(
        spoken(&rt, "pick-default").as_deref(),
        Some("Default calendar, alex@example.org")
    );
}

#[test]
fn widening_settings_should_close_the_compact_page_list() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 600.);
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-navigation");
    for width in [1100., 600.] {
        rt.set_viewport((width, 760.), 1.);
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
    }
    assert!(rt.find("settings-navigation-list").is_none());
}

#[test]
fn the_compact_settings_navigation_should_name_the_open_page() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 600.);
    press(&mut rt, "open-settings");
    rt.update(|s, _| s.settings_tab(crate::settings::Tab::Sync));
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
    let page = crate::i18n::Label::Notifications.get();
    let name = spoken(&rt, "settings-navigation").expect("a name");
    assert!(name.ends_with(page), "{name}");
}
