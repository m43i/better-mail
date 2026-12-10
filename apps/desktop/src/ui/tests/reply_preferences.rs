use super::*;
use rune::{Key, KeyEvent, Mods};

#[test]
fn reply_default_changes_the_primary_action_and_shortcut_but_keeps_both_recipient_choices() {
    fn reader() -> Runtime<State> {
        let mut state = State::default();
        crate::scenes::mailbox(&mut state);
        state.preferences.reply_all_by_default = true;
        state.preferences.quote_replies = false;
        let account = state.selected_key.as_ref().unwrap().account;
        state
            .preferences
            .signatures
            .insert(account.to_string(), "Alex".into());
        state.selected.as_mut().unwrap().1.cc = "Studio <studio@example.org>".into();
        runtime(state, 1180.)
    }

    let mut rt = reader();
    assert!(rt.find("reply-all").unwrap().0 < rt.find("reply").unwrap().0);
    press(&mut rt, "reply");
    assert!(rt.state.composer.cc.text.is_empty());
    assert_eq!(rt.state.composer.body.text, "\n\n-- \nAlex");

    let chord = KeyEvent {
        key: Key::Command('r'),
        mods: Mods {
            cmd: true,
            ..Default::default()
        },
    };
    let mut rt = reader();
    rt.update(move |state, tx| {
        assert!(crate::shortcut(state, &chord, tx));
    });
    assert!(rt.state.composer.cc.text.contains("studio@example.org"));
    assert_eq!(rt.state.composer.body.text, "\n\n-- \nAlex");
    let previous = rt.state.draft_window.unwrap().id;
    rt.update(|state, tx| {
        crate::shortcut(
            state,
            &KeyEvent {
                key: Key::Command('r'),
                mods: Mods::default(),
            },
            tx,
        );
    });
    assert_eq!(rt.state.draft_window.unwrap().id, previous);

    let mut rt = reader();
    let account = rt.state.selected_key.as_ref().unwrap().account;
    let (x, y) = rt.find(&format!("message-{account}-0")).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
    assert!(rt.find("context-reply-all").unwrap().1 < rt.find("context-reply").unwrap().1);
    press(&mut rt, "context-forward");
    assert!(rt.state.composer.body.text.contains("> "));
    assert_eq!(rt.state.draft_window.unwrap().account, account);
}
