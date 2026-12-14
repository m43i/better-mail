use super::*;
use crate::triage::Triage;
use mail_engine::threads::Pile;
use rune::{Key, KeyEvent, Mods};

fn redraw(rt: &mut Runtime<State>) {
    rt.invalidate();
    for _ in 0..30 {
        rt.frame(1. / 60.);
    }
}

fn key(text: &str) -> KeyEvent {
    KeyEvent {
        key: Key::Text(text.into()),
        mods: Mods::default(),
    }
}

#[test]
fn screener_offers_every_destination_and_keeps_screened_out_mail_reviewable() {
    let mut s = State::default();
    crate::scenes::screener(&mut s);
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("screener").is_some());
    assert!(rt.find("screening-panel").is_some());
    for choice in ["screen-inbox", "screen-out"] {
        assert!(rt.find(choice).is_some(), "{choice}");
    }
    let buttons: Vec<_> = ["screen-inbox", "screen-out"]
        .map(|k| rt.presented(k).unwrap().0)
        .into();
    assert!(buttons.windows(2).all(|b| (b[0][1] - b[1][1]).abs() < 1.));
    let account = rt.state.accounts[0].id;
    assert!(rt.find(&format!("message-{account}-s1")).is_some());
    assert!(rt.find(&format!("message-{account}-s2")).is_none());

    press(&mut rt, "screened-out");
    assert_eq!(rt.state.pile, Pile::ScreenedOut);
    let out = format!("message-{account}-s2");
    assert!(rt.find(&out).is_some());
    // The Screener stays highlighted and the toggle returns to it.
    assert!(rt.find("screener").is_some());
    let (key, mail) = rt
        .state
        .pile_rows()
        .first()
        .map(|m| (m.key.clone(), m.mail.clone()))
        .unwrap();
    rt.state.selected = crate::scenes::letter(&mail.from, &mail.subject, "Sale").map(|l| (mail, l));
    rt.state.selected_key = Some(key);
    redraw(&mut rt);
    assert!(rt.find("screen-inbox").is_some());
    assert!(rt.find("screen-out").is_none());
    press(&mut rt, "screened-out");
    assert_eq!(rt.state.pile, Pile::Screener);

    assert!(rt.find("screen-feed").is_none() && rt.find("screen-paper").is_none());
    assert_eq!(
        rt.state
            .inbox_messages(false)
            .filter(|(_, m, ..)| !m.read)
            .count(),
        2
    );
}

#[test]
fn the_screener_stays_hidden_until_an_account_opts_in() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("screener").is_none());
    assert!(rt.find("feed").is_none() && rt.find("paper-trail").is_none());
    let id = rt.state.accounts[0].id;
    press(&mut rt, "open-settings");
    press(&mut rt, "settings-mail");
    assert!(rt.find(&format!("settings-screen-{id}")).is_some());
    rt.state.settings.origin = None;
    rt.state.screening.accounts.insert(id);
    redraw(&mut rt);
    assert!(rt.find("screener").is_some());
}

#[test]
fn sender_destination_menu_marks_the_remembered_choice() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.screening.routes.insert(
        "morgan@example.org".into(),
        mail_engine::screener::Screening::Out,
    );
    let mut rt = runtime(s, 1180.);
    let account = rt.state.accounts[0].id;
    let (x, y) = rt.find(&format!("message-{account}-1")).unwrap();
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    redraw(&mut rt);
    press(&mut rt, "context-route");
    for choice in ["route-inbox", "route-out"] {
        assert!(rt.find(choice).is_some(), "{choice}");
    }
    assert_eq!(
        rt.state.sender_route("Morgan Ellis <MORGAN@example.org>"),
        Some(mail_engine::screener::Screening::Out)
    );
    press(&mut rt, "context-back");
    assert!(rt.find("context-trash").is_some());
}

#[test]
fn power_through_new_visits_unread_inbox_mail_in_list_order() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let first = s.accounts[0].id;
    // A conversation filed elsewhere is not new inbox mail.
    let mut book: Vec<_> = s.book.conversations().cloned().collect();
    for t in &mut book {
        if t.members.iter().any(|m| m.key.id == "2") {
            t.pile = Pile::ReplyLater;
        }
    }
    s.book = book.into_iter().collect();
    let mut rt = runtime(s, 1180.);
    assert!(rt.find("power-through").is_some());
    press(&mut rt, "power-through");
    let triage = rt.state.triage.as_ref().expect("started");
    assert_eq!(triage.queue.len(), 1);
    assert_eq!(triage.queue[0].account, first);
    assert_eq!(triage.queue[0].id, "1");
    assert!(rt.find("triage-bar").is_some());
    assert!(rt.find("triage-next").is_some() && rt.find("triage-skip").is_some());
    assert!(rt.find("power-through").is_none());
    // Without an open reader nothing is marked; skipping moves on and the queue finishes.
    press(&mut rt, "triage-skip");
    assert!(rt.state.triage.as_ref().unwrap().finished());
    assert!(rt.find("triage-next").is_none());
    assert!(rt.find("triage-stop").is_some());
    assert!(rt.state.triage_key(&KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    }));
    assert!(rt.state.triage.is_none());
}

#[test]
fn triage_keys_act_only_during_a_session_and_never_while_drafting() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    assert!(!s.triage_key(&key("j")));
    let queue = s.power_through_queue();
    assert_eq!(queue.len(), 2);
    s.triage = Some(Triage::new(queue));
    assert!(!s.triage_key(&key("x")));
    s.draft_window = Some(crate::state::DraftWindow {
        account: s.accounts[0].id,
        id: mail_core::Uuid::nil(),
        size: crate::state::ComposeSize::Popover,
    });
    assert!(!s.triage_key(&key("j")));
    s.draft_window = None;
    // The open message is already read, so Next only moves on.
    let current = s.triage.as_ref().unwrap().queue[0].clone();
    let mut mail = indexed(&s, &current);
    mail.read = true;
    s.selected = crate::scenes::letter(&mail.from, &mail.subject, "Proofs").map(|l| (mail, l));
    s.selected_key = Some(current);
    assert!(s.triage_key(&key("J")));
    assert_eq!(s.triage.as_ref().unwrap().position, 1);
    assert!(s.triage_key(&key("s")));
    assert!(s.triage.as_ref().unwrap().finished());
}

#[test]
fn narrow_triage_keeps_its_finish_action_after_the_last_message() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let account = s.accounts[0].id;
    let older = s
        .book
        .conversations()
        .flat_map(|t| &t.members)
        .find(|m| m.key.id == "5")
        .unwrap()
        .mail
        .clone();
    s.sections
        .get_mut(&account)
        .unwrap()
        .page
        .messages
        .push(mail_core::Summary {
            read: false,
            ..older
        });
    let queue = s.power_through_queue();
    assert!(queue.iter().any(|key| key.id == "5"));
    s.selected = None;
    s.triage = Some(Triage {
        position: queue.len(),
        waiting: false,
        queue,
    });
    let mut rt = runtime(s, 375.);
    press(&mut rt, "triage-stop");
    assert!(rt.state.triage.is_none());
    assert!(rt.find("search").is_some());
}

#[test]
fn archiving_the_current_message_advances_triage_after_the_change_is_applied() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let queue = s.power_through_queue();
    let key = queue[0].clone();
    let mail = indexed(&s, &key);
    s.selected = crate::scenes::letter(&mail.from, &mail.subject, "Proof").map(|l| (mail, l));
    s.selected_key = Some(key.clone());
    s.triage = Some(Triage::new(queue));
    s.apply_message_change(&key, &crate::state::Action::Archive);
    assert_eq!(s.triage.as_ref().unwrap().position, 1);
    assert!(
        s.sections[&key.account]
            .page
            .messages
            .iter()
            .all(|m| m.id != key.id)
    );
}

/// A message of the mailbox scene as its inbox page lists it.
fn indexed(s: &State, key: &mail_engine::threads::MessageKey) -> mail_core::Summary {
    s.sections[&key.account]
        .page
        .messages
        .iter()
        .find(|m| m.id == key.id)
        .cloned()
        .expect("listed")
}
