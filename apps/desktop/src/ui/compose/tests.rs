use crate::{scenes, state::State, ui};
use rune::{Env, Key, KeyEvent, Runtime};

fn settle(rt: &mut Runtime<State>) {
    for _ in 0..5 {
        rt.frame(1. / 60.);
    }
}

fn press(rt: &mut Runtime<State>, id: &str) {
    let (x, y) = rt.find(id).expect(id);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(rt);
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Default::default(),
    });
    settle(rt);
}

#[test]
fn typing_and_clearing_the_subject_updates_the_visible_composer_title() {
    use crate::i18n::Label;
    let mut state = State::default();
    scenes::mailbox(&mut state);
    state.compose(mail_core::Draft::default());
    let mut rt = Runtime::new(state, ui::view, (1180., 760.), Env::new(true, 1.));
    settle(&mut rt);
    let has_title = |rt: &Runtime<State>, title: &str| {
        let label = format!("{} · {title}", Label::Minimize.get());
        rt.accessibility_tree()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some(label.as_str()))
    };
    assert!(has_title(&rt, Label::NewMessage.get()));
    press(&mut rt, "subject");
    key(&mut rt, Key::Text("A".into()));
    assert!(has_title(&rt, "A"));
    key(&mut rt, Key::Text("B".into()));
    assert!(has_title(&rt, "AB"));
    press(&mut rt, "compose-resize");
    assert!(has_title(&rt, "AB"));
    press(&mut rt, "subject");
    key(&mut rt, Key::End);
    key(&mut rt, Key::Backspace);
    key(&mut rt, Key::Backspace);
    assert!(has_title(&rt, Label::NewMessage.get()));
}

#[test]
fn copied_recipient_fields_take_focus_and_stay_aligned_in_a_small_composer() {
    let mut state = State::default();
    scenes::compose(&mut state);
    let mut rt = Runtime::new(state, ui::view, (375., 500.), Env::new(true, 1.));
    settle(&mut rt);
    press(&mut rt, "show-cc");
    key(&mut rt, Key::Text("cc@example.org".into()));
    assert_eq!(rt.state.composer.cc.text, "cc@example.org");
    press(&mut rt, "show-bcc");
    key(&mut rt, Key::Text("private@example.org".into()));
    assert_eq!(rt.state.composer.bcc.text, "private@example.org");
    let left = rt.presented("to").unwrap().0[0];
    for key in ["cc", "bcc", "subject"] {
        assert!((rt.presented(key).unwrap().0[0] - left).abs() < 1.);
    }
    press(&mut rt, "subject");
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Text("Body text".into()));
    assert_eq!(rt.state.composer.body.text, "Body text");
    assert!(rt.state.dirty);
    assert!(rt.find("send").is_some());
}

#[test]
fn recipient_completion_replaces_one_mailbox_and_respects_the_keyboard_selection() {
    use mail_engine::contacts::Contact;
    let mut state = State::default();
    scenes::compose(&mut state);
    let prefix = "\"Taylor, Anaïs 🌿\" <ana@example.org>, ";
    state.composer.to = rune::TextEdit::new(prefix);
    state.contacts.people = [
        ("Avery Chen", "avery@example.org"),
        ("Avery, Lou", "lou@example.org"),
    ]
    .into_iter()
    .map(|(name, email)| Contact {
        id: None,
        name: name.into(),
        email: email.into(),
        ..Default::default()
    })
    .collect();
    let mut rt = Runtime::new(state, ui::view, (518., 650.), Env::new(true, 1.));
    settle(&mut rt);
    press(&mut rt, "to");
    key(&mut rt, Key::End);
    let subject = rt.find("subject");
    key(&mut rt, Key::Text("Ave".into()));
    assert!(rt.find("recipient-choice-1").is_some());
    assert_eq!(
        rt.find("subject"),
        subject,
        "suggestions float over the fields below"
    );
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Enter);
    let picked = rt.state.contacts.people[1].recipient();
    assert_eq!(rt.state.composer.to.text, format!("{prefix}{picked}"));
    assert!(rt.find("recipient-choice-0").is_none());
    press(&mut rt, "show-cc");
    key(&mut rt, Key::Text("Ave".into()));
    assert!(
        rt.find("recipient-choice-1").is_none(),
        "To recipients must be excluded from Cc"
    );
    press(&mut rt, "recipient-choice-0");
    assert_eq!(
        rt.state.composer.cc.text,
        rt.state.contacts.people[0].recipient()
    );
}

#[test]
fn default_sender_and_signatures_follow_new_and_resumed_drafts_without_overwriting_authored_text() {
    use crate::forms::Composer;
    use mail_core::{Draft, InlineStyle};
    use rune::Mark;
    let mut s = State::default();
    scenes::mailbox(&mut s);
    let primary = s.accounts[0].id;
    let studio = s.accounts[1].id;
    s.preferences.default_sender = Some(studio.to_string());
    s.preferences
        .signatures
        .insert(studio.to_string(), "Publishing studio".into());
    s.preferences
        .signatures
        .insert(primary.to_string(), "Alex".into());

    s.compose(Draft::default());
    assert_eq!(s.draft_window.unwrap().account, studio);
    assert_eq!(s.composer.body.range(), (0, 0));
    s.composer.body.toggle_mark(Mark::Bold);
    s.composer.body.insert("Héllo");
    s.composer.body.toggle_mark(Mark::Bold);
    let caret = s.composer.body.focus;
    s.composer = Composer::from(s.composer.draft());
    s.select_sender(primary);
    assert_eq!(s.composer.body.text, "Héllo\n\n-- \nAlex");
    assert_eq!(s.composer.body.focus, caret);
    let edited = s.composer.draft();
    assert_eq!(edited.formatting[0].range, 0.."Héllo".len());
    assert_eq!(edited.formatting[0].style, InlineStyle::Bold);
    assert_eq!(s.draft_window.unwrap().account, primary);

    s.draft_window = None;
    s.compose_from(primary, Draft::default());
    assert_eq!(s.draft_window.unwrap().account, primary);
    assert_eq!(s.composer.body.text, "\n\n-- \nAlex");
    s.preferences.default_sender = Some(mail_core::Uuid::new_v4().to_string());
    assert_eq!(s.new_draft_sender(), s.active);
}

#[test]
fn closing_from_each_compose_size_keeps_the_draft_until_a_choice_succeeds() {
    use crate::{i18n::Label, state::ComposeSize};
    for size in [
        ComposeSize::Popover,
        ComposeSize::Minimized,
        ComposeSize::Maximized,
    ] {
        let mut s = State::default();
        scenes::compose(&mut s);
        s.size_composer(size);
        s.composer.body.insert("Keep this thought");
        let draft_id = s.draft_window.unwrap().id;
        let mut rt = Runtime::new(s, ui::view, (1180., 760.), Env::new(true, 1.));
        settle(&mut rt);
        assert!(rt.find("save-draft").is_none() && rt.find("discard").is_none());
        if size != ComposeSize::Minimized {
            let format = rt.find("formatting").unwrap().0;
            let attach = rt.find("attach").unwrap().0;
            let send = rt.find("send").unwrap().0;
            assert!(format < attach && attach + 100. < send);
        }
        press(&mut rt, "compose-close");
        assert!(rt.find("save-draft").is_some() && rt.find("discard").is_some());
        // A pending operation keeps the dialog in place. A failed operation
        // leaves both choices available and the original editor intact.
        rt.on_key = Some(crate::shortcut);
        rt.state.busy = Some(Label::Working);
        key(&mut rt, Key::Escape);
        assert!(rt.state.composer.confirm_close);
        rt.state.busy = None;
        rt.state.notice = "Storage is full".into();
        settle(&mut rt);
        assert!(rt.find("save-draft").is_some());
        assert!(rt.find("close-draft-notice").is_some());
        key(&mut rt, Key::Command('n'));
        rt.key(KeyEvent {
            key: Key::Enter,
            mods: rune::Mods {
                cmd: true,
                ..Default::default()
            },
        });
        settle(&mut rt);
        assert!(rt.state.composer.confirm_close);
        assert_eq!(rt.state.notice, "Storage is full");
        key(&mut rt, Key::Escape);
        assert!(rt.find("close-draft-confirmation").is_none());
        assert_eq!(rt.state.draft_window.unwrap().size, size);
        assert_eq!(rt.state.draft_window.unwrap().id, draft_id);
        assert_eq!(rt.state.composer.body.text, "Keep this thought");
        key(&mut rt, Key::Text(" ".into()));
        assert!(
            rt.state.composer.confirm_close,
            "Closing the dialog returns focus to the original close button"
        );
        press(&mut rt, "cancel-close-draft");
        assert!(!rt.state.composer.confirm_close);
    }
}

#[test]
fn settings_gear_is_clickable_beside_wide_and_minimized_composers() {
    use crate::state::ComposeSize;
    for (width, size) in [
        (1180., ComposeSize::Popover),
        (375., ComposeSize::Minimized),
    ] {
        let mut s = State::default();
        scenes::compose(&mut s);
        s.size_composer(size);
        let mut rt = Runtime::new(s, ui::view, (width, 540.), Env::new(true, 1.));
        settle(&mut rt);
        let [left, _, w, _] = rt.presented("compose-window").unwrap().0;
        let [gear_x, gear_y, ..] = rt.presented("open-settings").unwrap().0;
        assert!(left + w <= width && gear_y < 48. && gear_x >= 0.);
        press(&mut rt, "open-settings");
        assert!(rt.state.settings.origin.is_some());
        assert_eq!(rt.state.draft_window.unwrap().size, size);
    }
}

#[test]
fn parallel_drafts_restore_their_own_editor_from_adjacent_tabs() {
    use crate::state::ComposeSize;
    let mut s = State::default();
    scenes::compose(&mut s);
    let first = s.draft_window.unwrap();
    let original = s.composer.draft();
    let second = s.accounts[1].id;
    let mut rt = Runtime::new(s, ui::view, (1180., 760.), Env::default());
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "compose-minimize");
    press(&mut rt, "compose");
    rt.state.select_sender(second);
    rt.state.composer.subject = rune::TextEdit::new("A separate message");
    let other = rt.state.draft_window.unwrap();
    assert_ne!(other.id, first.id);
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "compose-minimize");
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    let restore = format!("restore-draft-{}", first.id);
    let a = rt.presented(&restore).unwrap().0;
    let b = rt.presented("compose-window").unwrap().0;
    assert!(
        a[0] + a[2] <= b[0] + 1. && (a[1] - b[1]).abs() < 4.,
        "{a:?} {b:?} {:?}",
        rt.state.draft_window.unwrap().size
    );
    press(&mut rt, &restore);
    assert_eq!(rt.state.draft_window.unwrap().id, first.id);
    assert_eq!(rt.state.draft_window.unwrap().size, ComposeSize::Popover);
    assert_eq!(
        serde_json::to_value(rt.state.composer.draft()).unwrap(),
        serde_json::to_value(original).unwrap()
    );
    press(&mut rt, &format!("restore-draft-{}", other.id));
    assert_eq!(rt.state.draft_window.unwrap().account, second);
    assert_eq!(rt.state.composer.subject.text, "A separate message");
    assert_eq!(rt.state.parked_drafts.len(), 1);
}
