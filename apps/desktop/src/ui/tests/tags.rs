use super::*;
use mail_engine::tags::TagTarget;

#[test]
fn conversations_are_tagged_from_the_message_menu_and_listed_by_tag() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let [editorial, ..] = crate::scenes::tags(&mut s);
    let account = s.accounts[1].id;
    let key = mail_engine::threads::MessageKey {
        account,
        folder: "Inbox".into(),
        id: "3".into(),
    };
    let thread = s.thread_for(&key).unwrap().id;
    let mut rt = runtime(s, 1180.);
    let row = format!("message-{account}-3");
    let (x, y) = rt.find(&row).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, "context-tags");
    press(&mut rt, &format!("context-tag-{editorial}"));
    let target = TagTarget::Conversation(thread);
    assert!(rt.state.tags.book.has(&target, editorial));
    assert!(
        rt.find(&format!("context-tag-{editorial}")).is_some(),
        "the menu stays open"
    );
    rt.key(rune::KeyEvent {
        key: rune::Key::Escape,
        mods: Default::default(),
    });
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
    assert!(rt.state.message_menu.is_none());
    let tag_link = format!("mail-tag-{editorial}");
    let (x, y) = rt.find(&tag_link).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    for _ in 0..45 {
        rt.frame(1. / 60.);
    }
    assert_eq!(rt.state.tags.mail, Some(editorial));
    assert!(rt.find(&row).is_some());
    let untagged = format!("message-{}-1", rt.state.accounts[0].id);
    assert!(
        rt.find(&untagged).is_none(),
        "untagged conversations are not listed"
    );
    // The reader offers the same tags for the open conversation.
    let mail = rt.state.thread_for(&key).unwrap().members[0].mail.clone();
    let open = key.clone();
    rt.update(move |s, _| {
        s.selected = crate::scenes::letter(&mail.from, &mail.subject, "Notes").map(|l| (mail, l));
        s.selected_key = Some(open);
    });
    for _ in 0..15 {
        rt.frame(1. / 60.);
    }
    press(&mut rt, &format!("reader-remove-tag-{editorial}"));
    assert!(!rt.state.tags.book.has(&target, editorial));
    press(&mut rt, "reader-tags");
    press(&mut rt, "reader-new-tag");
    rt.update(|s, _| s.tags.editor.as_mut().unwrap().name = rune::TextEdit::new("editorial"));
    press(&mut rt, "save-tag");
    assert!(
        rt.state
            .tags
            .editor
            .as_ref()
            .is_some_and(|e| !e.error.is_empty()),
        "names are unique ignoring case"
    );
    press(&mut rt, "cancel-tag");
    press(&mut rt, "all-inboxes");
    assert_eq!(rt.state.tags.mail, None);
}
