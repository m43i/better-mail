//! Focus in the sidebar and the list, and Power through as a labelled bar above the list.
use super::*;

fn focus() -> State {
    let mut s = State::default();
    crate::scenes::focus(&mut s);
    s.clear_reader();
    s
}

#[test]
fn focus_comes_first_in_the_sidebar_and_counts_its_unread_mail() {
    let rt = runtime(focus(), 1180.);
    let (_, focus_y) = rt.find("focus").expect("focus");
    let (_, inboxes_y) = rt.find("all-inboxes").expect("inboxes");
    assert!(focus_y < inboxes_y);
    let badge = crate::i18n::Label::Focus.get();
    assert!(
        rt.accessibility_tree()
            .nodes
            .iter()
            .any(|(_, n)| n.label() == Some(badge))
    );
    assert_eq!(rt.state.focus_unread(), 2);
}

#[test]
fn the_sidebar_switches_between_focus_and_inboxes() {
    let mut rt = runtime(focus(), 1180.);
    press(&mut rt, "all-inboxes");
    assert!(!rt.state.in_focus());
    assert_eq!(rt.state.list_rows().len(), 5);
    press(&mut rt, "focus");
    assert!(rt.state.in_focus());
    assert_eq!(rt.state.list_rows().len(), 4);
}

#[test]
fn an_empty_focus_says_the_user_is_caught_up() {
    let mut s = focus();
    s.book = Default::default();
    let rt = runtime(s, 1180.);
    assert!(rt.find("focus-empty").is_some());
    assert!(
        rt.find("power-through").is_none(),
        "nothing to power through"
    );
}

#[test]
fn power_through_is_a_labelled_bar_with_its_count_that_starts_the_session() {
    let mut rt = runtime(focus(), 1180.);
    let (x, _) = rt
        .find("power-through")
        .expect("shown while mail is unread");
    let bar = rt.presented("power-through").expect("bar").0;
    assert!(
        bar[2] > 200. && bar[3] >= 40.,
        "a wide, tall target: {bar:?}"
    );
    assert!(x > bar[0]);
    assert!(rt.find("power-through-count").is_some());
    press(&mut rt, "power-through");
    assert_eq!(rt.state.triage.as_ref().map(|t| t.queue.len()), Some(2));
    assert!(
        rt.find("triage-bar").is_some(),
        "the reader shows the session"
    );
    assert!(rt.find("power-through").is_none());
}

#[test]
fn power_through_hides_when_nothing_is_unread() {
    let mut s = focus();
    for t in s.book.conversations().cloned().collect::<Vec<_>>() {
        for m in &t.members {
            s.book.update_member(&m.key, |row| {
                row.read = true;
                true
            });
        }
    }
    let rt = runtime(s, 1180.);
    assert!(rt.state.power_through_queue().is_empty());
    assert!(rt.find("power-through").is_none());
}

#[test]
fn a_search_that_finds_nothing_in_focus_says_no_messages_rather_than_caught_up() {
    let mut s = focus();
    s.filters.applied.subject = "no such subject".into();
    let rt = runtime(s, 1180.);
    assert!(rt.find("focus-empty").is_none());
    assert!(rt.find("no-messages").is_some());
}

#[test]
fn focus_does_not_claim_inbox_zero_before_its_conversations_load() {
    let mut s = focus();
    s.book = Default::default();
    s.book_loading = true;
    s.book_ready = false;
    let rt = runtime(s, 1180.);
    assert!(rt.find("focus-empty").is_none());
    assert!(rt.find("no-messages").is_none());
}

#[test]
fn focus_does_not_claim_inbox_zero_after_its_conversation_snapshot_failed() {
    let mut s = focus();
    s.book = Default::default();
    let request = s.book_request;
    s.book_arrived(
        request,
        Err(mail_core::MailError::Invalid(
            "The mail store is locked.".into(),
        )),
    );
    let rt = runtime(s, 1180.);
    assert!(rt.find("focus-empty").is_none());
}

#[test]
fn focus_does_not_claim_inbox_zero_while_an_accounts_older_mail_is_still_being_found() {
    let mut s = focus();
    let snapshot = |indexed| {
        Ok(crate::organize::BookSnapshot {
            indexed,
            book: Default::default(),
            unread: 0,
        })
    };
    let accounts: std::collections::HashSet<_> = s.accounts.iter().map(|a| a.id).collect();
    for section in s.sections.values_mut() {
        section.page.messages.iter_mut().for_each(|m| m.read = true);
    }
    let mut first = accounts.clone();
    first.remove(&s.accounts[1].id);
    s.book_arrived(s.book_request, snapshot(first));
    let rt = runtime(s, 1180.);
    assert!(rt.state.focus().rows.is_empty());
    assert!(rt.find("focus-empty").is_none());
    let mut s = rt.state;
    s.book_arrived(s.book_request, snapshot(accounts));
    let rt = runtime(s, 1180.);
    assert!(rt.find("focus-empty").is_some());
}

#[test]
fn focus_does_not_claim_inbox_zero_while_its_last_starred_message_is_being_archived() {
    let mut s = focus();
    let starred = message(s.accounts[0].id, &s.folder.clone(), "starred");
    let mail = mail_core::Summary {
        id: "starred".into(),
        read: true,
        starred: true,
        ..Default::default()
    };
    s.book = [mail_engine::threads::Conversation {
        id: mail_core::Uuid::from_u128(1),
        name: String::new(),
        pile: mail_engine::threads::Pile::Inbox,
        comeback: Default::default(),
        members: vec![mail_engine::threads::Member::new(starred.clone(), mail)],
    }]
    .into_iter()
    .collect();
    let action = crate::state::Action::Move("Projects".into());
    let ticket = s.stage_message(&starred, &action);
    let rt = runtime(s, 1180.);
    assert!(rt.state.focus().rows.is_empty());
    assert!(rt.find("focus-empty").is_none());
    let mut s = rt.state;
    s.finish_message(ticket, &starred, &action, true);
    assert!(runtime(s, 1180.).find("focus-empty").is_some());
}

fn message(account: mail_core::Uuid, folder: &str, id: &str) -> mail_engine::threads::MessageKey {
    mail_engine::threads::MessageKey {
        account,
        folder: folder.into(),
        id: id.into(),
    }
}

/// Shows a message in the reader as a finished open does, without the network.
fn show(s: &mut State, key: &mail_engine::threads::MessageKey) {
    let mail = s
        .thread_for(key)
        .and_then(|t| t.members.iter().find(|m| m.key == *key))
        .map(|m| m.mail.clone())
        .expect("in the book");
    s.selected = crate::scenes::letter(&mail.from, &mail.subject, "Hello").map(|l| (mail, l));
    s.selected_key = Some(key.clone());
}

/// Sends a key through the app's own shortcut handler, as the window delivers it.
fn shortcut(rt: &mut Runtime<State>, key: rune::Key, mods: rune::Mods) {
    let event = rune::KeyEvent { key, mods };
    rt.update(|s, tx| {
        crate::shortcut(s, &event, tx);
    });
    for _ in 0..10 {
        rt.frame(1. / 60.);
    }
}

const PRIMARY: rune::Mods = rune::Mods {
    cmd: true,
    ctrl: true,
    shift: false,
    alt: false,
    logo: false,
};

#[test]
fn ctrl_or_cmd_a_during_power_through_in_a_narrow_window_shows_the_list_with_its_selection() {
    let mut s = focus();
    let first = s.accounts[0].id;
    s.start_triage();
    show(&mut s, &message(first, "Inbox", "1"));
    let mut rt = runtime(s, 650.);
    assert!(rt.find("reader").is_some() && rt.find("messages").is_none());
    shortcut(&mut rt, rune::Key::Command('a'), PRIMARY);
    assert!(rt.state.triage.is_none());
    assert!(
        rt.find("selection-header").is_some(),
        "the selection is in view"
    );
    assert!(rt.find("reader").is_none());
    assert_eq!(rt.state.selected_rows().len(), rt.state.list_rows().len());
}

#[test]
fn delete_leaves_chosen_rows_alone_while_a_narrow_window_shows_the_reader() {
    let mut s = focus();
    let (first, second) = (s.accounts[0].id, s.accounts[1].id);
    let chosen = [message(first, "Inbox", "1"), message(first, "Inbox", "2")];
    for key in &chosen {
        s.toggle_row(key);
    }
    // Something put a letter in the reader while rows were chosen, hiding the list.
    show(&mut s, &message(second, "Archive", "8"));
    let mut rt = runtime(s, 650.);
    assert!(rt.find("messages").is_none());
    shortcut(&mut rt, rune::Key::Delete, rune::Mods::default());
    assert!(rt.state.selection.confirm_permanent.is_none());
    let listed = rt.state.focus();
    for key in &chosen {
        assert!(listed.section(key).is_some(), "{} was not trashed", key.id);
    }
}

#[test]
fn opening_a_message_from_elsewhere_lets_go_of_the_chosen_rows() {
    let mut s = focus();
    let (first, second) = (s.accounts[0].id, s.accounts[1].id);
    s.toggle_row(&message(first, "Inbox", "1"));
    s.toggle_row(&message(first, "Inbox", "2"));
    let open = message(second, "Archive", "8");
    let mail = s
        .thread_for(&open)
        .and_then(|t| t.members.iter().find(|m| m.key == open))
        .map(|m| m.mail.clone())
        .expect("in the book");
    // A notification or a mail link opens a message while rows are chosen.
    s.open_mail_at(open, mail);
    assert!(!s.selecting());
}

const SHIFT: rune::Mods = rune::Mods {
    shift: true,
    cmd: false,
    ctrl: false,
    alt: false,
    logo: false,
};

/// A narrow window reading unread message 2, clicked open and marked read on opening: it stays
/// listed only while it is open.
fn reading_unread_in_a_narrow_window() -> (Runtime<State>, mail_core::Uuid) {
    let mut s = focus();
    let first = s.accounts[0].id;
    let unread = message(first, "Inbox", "2");
    // A plain click makes the row the anchor, then opens it.
    s.click_row(&unread, rune::Mods::default());
    show(&mut s, &unread);
    s.change_at(unread, crate::state::Action::Read(true));
    let rt = runtime(s, 650.);
    assert!(rt.find("reader").is_some() && rt.find("messages").is_none());
    (rt, first)
}

#[test]
fn shift_down_in_a_narrow_window_chooses_the_row_after_a_message_read_on_opening() {
    let (mut rt, first) = reading_unread_in_a_narrow_window();
    shortcut(&mut rt, rune::Key::Down, SHIFT);
    assert!(rt.find("reader").is_none());
    assert_eq!(rt.state.selected_rows(), [message(first, "Archive", "7")]);
    assert!(rt.find("selection-header").is_some());
}

#[test]
fn shift_clicking_a_row_after_going_back_from_a_message_read_on_opening_chooses_that_row() {
    let (mut rt, _) = reading_unread_in_a_narrow_window();
    let second = rt.state.accounts[1].id;
    press(&mut rt, "back-list");
    assert!(rt.find("messages").is_some());
    let target = message(second, "Archive", "8");
    rt.physical_input(rune::PhysicalInput::Modifiers(SHIFT));
    let row = format!("filed-message-{second}-7-Archive-8");
    let (x, y) = rt.find(&row).expect("row 8");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1. / 60.);
    rt.physical_input(rune::PhysicalInput::Modifiers(rune::Mods::default()));
    assert_eq!(rt.state.selected_rows(), [target]);
}
