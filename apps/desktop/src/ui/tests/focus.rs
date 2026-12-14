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
