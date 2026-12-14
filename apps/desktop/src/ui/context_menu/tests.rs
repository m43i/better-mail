use super::*;
use rune::{Env, Key, KeyEvent, Mods, Runtime};

fn frame(rt: &mut Runtime<State>) {
    rt.frame(0.);
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
}

fn press(rt: &mut Runtime<State>, key: &str) {
    let (x, y) = rt.find(key).expect(key);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    frame(rt);
}

fn runtime(width: f32, height: f32, compact: bool) -> Runtime<State> {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    if compact {
        state.selected = None;
        state.selected_key = None;
    }
    let mut rt = Runtime::new(state, crate::ui::view, (width, height), Env::new(true, 1.));
    frame(&mut rt);
    rt
}

#[test]
fn secondary_click_and_keyboard_use_the_focused_message_across_accounts() {
    // Tall enough for the whole menu below the row, under the Power through bar.
    let mut rt = runtime(1180., 860., false);
    let account = rt.state.accounts[1].id;
    let other = MessageKey {
        account,
        folder: "Inbox".into(),
        id: "3".into(),
    };
    let selected = rt.state.selected_key.clone().unwrap();
    let row = format!("message-{account}-3");
    let (x, y) = rt.find(&row).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(&mut rt);
    assert_eq!(rt.state.message_menu.as_ref().unwrap().key, other);
    assert_eq!(rt.state.selected_key.as_ref(), Some(&selected));
    assert!(rt.find("context-trash").is_some());
    press(&mut rt, "context-move");
    assert!(rt.find("context-folder-Archive").is_some());
    press(&mut rt, "context-back");
    press(&mut rt, "context-organize");
    assert_eq!(rt.state.organize.message.as_ref(), Some(&other));
    assert_eq!(rt.state.selected_key.as_ref(), Some(&selected));
    rt.state.dismiss_organizer();
    frame(&mut rt);
    rt.update(|_, tx| tx.focus(&row, true));
    frame(&mut rt);
    rt.key(KeyEvent {
        key: Key::Function(10),
        mods: Mods {
            shift: true,
            ..Default::default()
        },
    });
    frame(&mut rt);
    assert_eq!(
        rt.state
            .message_menu
            .as_ref()
            .expect("Shift+F10 on focused row")
            .key,
        other
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    frame(&mut rt);
    assert!(rt.state.message_menu.is_none());
    rt.key(KeyEvent {
        key: Key::ContextMenu,
        mods: Mods::default(),
    });
    frame(&mut rt);
    assert_eq!(
        rt.state
            .message_menu
            .as_ref()
            .expect("menu key after focus restore")
            .key,
        other
    );
    for key in [Key::End, Key::Up, Key::Enter] {
        rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
        frame(&mut rt);
    }
    assert!(
        rt.state
            .message_menu
            .as_ref()
            .is_some_and(|menu| menu.choosing_folder)
    );
    rt.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    frame(&mut rt);
    // Complete a server-acknowledged trash, as change_at's worker callback does.
    rt.state.apply_message_change(&other, &Action::Trash);
    assert_eq!(rt.state.selected_key.as_ref(), Some(&selected));
    assert!(rt.state.selected.is_some());
    assert!(
        rt.state.sections[&account]
            .page
            .messages
            .iter()
            .all(|m| m.id != "3")
    );
}

#[test]
fn menu_stays_inside_small_window_and_an_outside_press_dismisses_it() {
    let (w, h) = (375., 400.);
    let mut rt = runtime(w, h, true);
    let row = format!("message-{}-3", rt.state.accounts[1].id);
    let (x, y) = rt.find(&row).unwrap();
    let r = rt.presented(&row).unwrap().0;
    rt.secondary_down((r[0] + r[2] - 5.).max(x), y);
    rt.secondary_up((r[0] + r[2] - 5.).max(x), y);
    frame(&mut rt);
    let [x, y, width, height] = rt.presented("message-menu").unwrap().0;
    assert!(
        x >= 0. && y >= 0. && x + width <= w + 1. && y + height <= h + 1.,
        "{x} {y} {width} {height}"
    );
    rt.pointer_down(3., 3.);
    rt.pointer_up(3., 3.);
    frame(&mut rt);
    assert!(rt.state.message_menu.is_none());
    assert!(rt.state.selected.is_none());
}

#[test]
fn secondary_click_on_a_real_message_link_offers_link_actions_and_sender_rule() {
    let mut rt = runtime(1180., 1100., false);
    let account = rt.state.selected_key.as_ref().unwrap().account;
    let url = "https://example.org/coast/proof";
    let (x, y) = rt.find(url).expect("fixture's page proofs link");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(&mut rt);
    assert_eq!(
        rt.state
            .message_menu
            .as_ref()
            .and_then(|m| m.link.as_deref()),
        Some(url)
    );
    assert!(rt.find("context-copy-link").is_some());
    assert!(rt.find("context-open-link").is_some());
    assert!(rt.find("context-contact").is_some());
    press(&mut rt, "context-rule");
    let editor = rt.state.rules.editor.as_ref().unwrap();
    assert_eq!(editor.rule.account, Some(account));
    assert_eq!(editor.groups[0][0].input.text, "avery@example.org");
}
