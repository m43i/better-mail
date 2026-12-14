use super::*;
use crate::{mail_edits::Choice, state::Action};
use mail_core::Uuid;

/// The Focus scene with nothing open. Inbox: 0 (read), 1 (unread, starred), 2 (unread) for
/// the first account and 3, 4 (read) for the second. Archive: 7 (read, Set aside) and
/// 8 (read, starred).
fn focus() -> (State, Uuid, Uuid) {
    let mut s = State::default();
    crate::scenes::focus(&mut s);
    s.clear_reader();
    let (a, b) = (s.accounts[0].id, s.accounts[1].id);
    (s, a, b)
}

fn key(account: Uuid, folder: &str, id: &str) -> MessageKey {
    MessageKey {
        account,
        folder: folder.into(),
        id: id.into(),
    }
}

fn listed(s: &State) -> Vec<String> {
    s.list_rows().into_iter().map(|r| r.key.id).collect()
}

#[test]
fn focus_lists_unread_inbox_mail_set_aside_conversations_and_starred_mail() {
    let (s, _, _) = focus();
    assert!(s.in_focus());
    assert_eq!(listed(&s), ["1", "2", "7", "8"]);
}

#[test]
fn focus_leaves_out_read_unstarred_mail_and_conversations_filed_elsewhere() {
    let (mut s, a, _) = focus();
    let listed_now = listed(&s);
    for read in ["0", "3", "4", "5"] {
        assert!(
            !listed_now.contains(&read.to_owned()),
            "{read} is read and unstarred"
        );
    }
    let later = s
        .thread_for(&key(a, "Inbox", "2"))
        .map(|t| t.id)
        .expect("thread");
    s.book.set_pile(later, Pile::ReplyLater);
    assert_eq!(listed(&s), ["1", "7", "8"]);
}

#[test]
fn reading_a_message_takes_it_out_of_focus() {
    let (mut s, a, _) = focus();
    s.change_at(key(a, "Inbox", "2"), Action::Read(true));
    assert_eq!(listed(&s), ["1", "7", "8"]);
}

#[test]
fn a_starred_message_stays_in_focus_once_read_and_leaves_when_unstarred() {
    let (mut s, a, b) = focus();
    s.change_at(key(a, "Inbox", "1"), Action::Read(true));
    assert_eq!(listed(&s), ["1", "2", "7", "8"]);
    s.change_at(key(b, "Archive", "8"), Action::Star(false));
    assert_eq!(listed(&s), ["1", "2", "7"]);
}

#[test]
fn taking_a_conversation_out_of_set_aside_takes_it_out_of_focus() {
    let (mut s, a, _) = focus();
    let aside = s
        .thread_for(&key(a, "Archive", "7"))
        .map(|t| t.id)
        .expect("thread");
    s.save_choice(Choice::Pile(aside, Pile::Inbox));
    assert_eq!(listed(&s), ["1", "2", "8"]);
}

#[test]
fn the_open_message_stays_listed_until_another_one_opens() {
    let (mut s, a, _) = focus();
    let open = key(a, "Inbox", "2");
    let row = s.list_rows()[1].mail.clone();
    s.selected_key = Some(open.clone());
    s.selected = crate::scenes::letter(&row.from, &row.subject, "Friday?").map(|l| (row, l));
    s.change_at(open, Action::Read(true));
    assert_eq!(listed(&s), ["1", "2", "7", "8"]);
    s.clear_reader();
    assert_eq!(listed(&s), ["1", "7", "8"]);
}

#[test]
fn focus_counts_its_unread_mail_for_the_sidebar() {
    let (mut s, a, _) = focus();
    assert_eq!(s.focus_unread(), 2);
    s.change_at(key(a, "Inbox", "1"), Action::Read(true));
    assert_eq!(s.focus_unread(), 1);
}

#[test]
fn focus_is_what_the_app_opens_on() {
    assert_eq!(State::default().inbox_view, InboxView::Focus);
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.show_pile(Pile::SetAside);
    s.open_accounts();
    assert!(s.in_focus());
}

#[test]
fn inboxes_is_a_separate_view_from_focus() {
    let (mut s, _, _) = focus();
    s.all_inboxes();
    assert!(!s.in_focus());
    assert_eq!(listed(&s), ["0", "3", "1", "4", "2"]);
}

#[test]
fn power_through_from_focus_steps_through_its_unread_messages() {
    let (s, a, _) = focus();
    let queue: Vec<_> = s
        .power_through_queue()
        .into_iter()
        .map(|(k, _)| k)
        .collect();
    assert_eq!(queue, [key(a, "Inbox", "1"), key(a, "Inbox", "2")]);
}

#[test]
fn power_through_has_nothing_to_do_without_unread_mail_and_outside_focus_and_inboxes() {
    let (mut s, a, _) = focus();
    s.change_at(key(a, "Inbox", "1"), Action::Read(true));
    s.change_at(key(a, "Inbox", "2"), Action::Read(true));
    assert!(s.power_through_queue().is_empty());
    s.start_triage();
    assert!(s.triage.is_none());
    let (mut s, _, _) = focus();
    s.show_pile(Pile::SetAside);
    assert!(s.power_through_queue().is_empty());
}

#[test]
fn power_through_starts_while_other_work_runs() {
    let (mut s, _, _) = focus();
    s.busy = Some(crate::i18n::Label::Working);
    s.start_triage();
    assert_eq!(s.triage.as_ref().map(|t| t.queue.len()), Some(2));
}
