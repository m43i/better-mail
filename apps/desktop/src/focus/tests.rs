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
    s.book.set_pile(later, Pile::ReplyLater, None);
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
    assert_eq!(listed(&s), ["2", "7", "1", "8"], "now among the starred");
    s.change_at(key(b, "Archive", "8"), Action::Star(false));
    assert_eq!(listed(&s), ["2", "7", "1"]);
}

#[test]
fn taking_a_conversation_out_of_set_aside_takes_it_out_of_focus() {
    let (mut s, a, _) = focus();
    let aside = s
        .thread_for(&key(a, "Archive", "7"))
        .map(|t| t.id)
        .expect("thread");
    s.save_choice(Choice::Pile(aside, Pile::Inbox, None));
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
    assert_eq!(
        s.power_through_queue(),
        [key(a, "Inbox", "1"), key(a, "Inbox", "2")]
    );
    assert_eq!(s.power_through_count(), 2);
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

/// Opens a message in the reader the way a click does, without the network.
fn open(s: &mut State, key: &MessageKey) {
    let mail = s
        .thread_for(key)
        .and_then(|t| t.members.iter().find(|m| m.key == *key))
        .map(|m| m.mail.clone())
        .expect("in the book");
    s.selected = crate::scenes::letter(&mail.from, &mail.subject, "Hello").map(|l| (mail, l));
    s.selected_key = Some(key.clone());
}

#[test]
fn power_through_started_while_busy_closes_the_open_message_and_steps_only_once_its_first_opens() {
    let (mut s, _, b) = focus();
    open(&mut s, &key(b, "Archive", "8"));
    s.busy = Some(crate::i18n::Label::Working);
    s.start_triage();
    assert!(s.selected.is_none(), "the earlier message no longer shows");
    assert!(s.triage.as_ref().is_some_and(|t| t.waiting));
    s.busy = None;
    // A step before the first message opens does nothing.
    s.triage(crate::triage::Step::Next);
    assert_eq!(s.triage.as_ref().map(|t| t.position), Some(0));
    assert_eq!(s.focus_unread(), 2);
    // The busy work ends with no message open: the first queued message opens.
    s.resume_triage();
    assert!(s.triage.as_ref().is_some_and(|t| !t.waiting));
    s.triage(crate::triage::Step::Skip);
    assert_eq!(s.triage.as_ref().map(|t| t.position), Some(1));
}

#[test]
fn power_through_passes_over_a_queued_message_read_since_it_started_even_if_it_stays_in_focus() {
    let (mut s, a, _) = focus();
    s.start_triage();
    // Starred, it stays listed in Focus, but it is no longer unread.
    s.change_at(key(a, "Inbox", "2"), Action::Star(true));
    s.change_at(key(a, "Inbox", "2"), Action::Read(true));
    s.triage(crate::triage::Step::Skip);
    assert!(
        s.triage
            .as_ref()
            .is_some_and(crate::triage::Triage::finished)
    );
}

#[test]
fn power_through_passes_over_a_queued_message_that_left_the_book() {
    let (mut s, a, _) = focus();
    s.start_triage();
    let gone = key(a, "Inbox", "2");
    s.book = s
        .book
        .conversations()
        .filter(|t| t.members.iter().all(|m| m.key != gone))
        .cloned()
        .collect();
    s.triage(crate::triage::Step::Skip);
    assert!(
        s.triage
            .as_ref()
            .is_some_and(crate::triage::Triage::finished)
    );
}

#[test]
fn focus_is_projected_once_until_what_it_lists_from_changes() {
    let (mut s, a, _) = focus();
    let first = s.focus();
    assert!(std::rc::Rc::ptr_eq(&first, &s.focus()), "a frame reuses it");
    s.change_at(key(a, "Inbox", "2"), Action::Read(true));
    let read = s.focus();
    assert!(
        !std::rc::Rc::ptr_eq(&first, &read),
        "a pending edit renews it"
    );
    assert_eq!(read.badge, 1);
    s.book = s.book.conversations().cloned().collect();
    assert!(
        !std::rc::Rc::ptr_eq(&read, &s.focus()),
        "a new book renews it"
    );
    s.filters.applied.subject = "proofs".into();
    assert_eq!(s.focus().rows.len(), 1, "a search renews it");
}

#[test]
fn a_search_during_power_through_ends_it_and_marks_nothing_read() {
    let (mut s, a, _) = focus();
    s.start_triage();
    open(&mut s, &key(a, "Inbox", "1"));
    s.submit_query(mail_core::MailSearch {
        text: "proofs".into(),
        ..Default::default()
    });
    assert!(s.triage.is_none());
    s.triage(crate::triage::Step::Next);
    assert_eq!(s.focus_unread(), 2, "nothing was marked read");
}

#[test]
fn a_failed_read_during_power_through_marks_and_files_nothing() {
    let (mut s, a, _) = focus();
    s.start_triage();
    // The reader asked for the message and the request failed: nothing is shown.
    let current = key(a, "Inbox", "1");
    s.selected_key = Some(current.clone());
    s.selected = None;
    s.triage(crate::triage::Step::Next);
    s.triage(crate::triage::Step::File(Pile::SetAside, None));
    assert_eq!(s.focus_unread(), 2, "nothing was marked read");
    let thread = s.thread_for(&current).expect("in the book");
    assert_eq!(s.shown_pile(thread), Pile::Inbox, "nothing was filed");
    assert_eq!(s.triage.as_ref().map(|t| t.position), Some(0));
}

#[test]
fn choosing_a_row_during_power_through_ends_it_so_its_keys_mark_nothing_read() {
    let (mut s, a, _) = focus();
    s.start_triage();
    open(&mut s, &key(a, "Inbox", "1"));
    let primary = rune::Mods {
        cmd: true,
        ctrl: true,
        ..Default::default()
    };
    s.click_row(&key(a, "Inbox", "2"), primary);
    assert!(s.triage.is_none());
    s.triage_key(&rune::KeyEvent {
        key: rune::Key::Text("j".into()),
        mods: rune::Mods::default(),
    });
    assert_eq!(s.focus_unread(), 2, "nothing was marked read");
}

#[test]
fn power_through_changes_nothing_while_a_selection_summary_replaces_the_reader() {
    let (mut s, a, _) = focus();
    // However a session and a selection come to coexist, the summary hides the reader.
    s.toggle_row(&key(a, "Inbox", "2"));
    s.triage = Some(crate::triage::Triage::new(s.power_through_queue()));
    open(&mut s, &key(a, "Inbox", "1"));
    s.triage(crate::triage::Step::Next);
    assert_eq!(s.focus_unread(), 2, "nothing was marked read");
}

#[test]
fn ctrl_or_cmd_a_during_power_through_ends_it_and_chooses_every_row() {
    let (mut s, _, _) = focus();
    s.start_triage();
    assert!(s.selection_key(&rune::KeyEvent {
        key: rune::Key::Command('a'),
        mods: rune::Mods {
            cmd: true,
            ctrl: true,
            ..Default::default()
        },
    }));
    assert!(s.triage.is_none());
    assert_eq!(s.selected_rows().len(), s.list_rows().len());
}

#[test]
fn a_message_still_opening_when_rows_are_chosen_is_neither_shown_nor_marked_read() {
    let (mut s, a, _) = focus();
    s.preferences.mark_read_on_open = true;
    s.start_triage();
    // The reader asked for the first queued message; its body has not arrived yet.
    let opening = key(a, "Inbox", "1");
    let mail = s
        .thread_for(&opening)
        .and_then(|t| t.members.iter().find(|m| m.key == opening))
        .map(|m| m.mail.clone())
        .expect("in the book");
    let token = std::sync::Arc::new(());
    let request = std::sync::Arc::downgrade(&token);
    s.selected_key = Some(opening.clone());
    s.reader.pending = Some(token);
    s.reader.opening = Some(mail.clone());
    s.select_all();
    let letter = crate::scenes::letter(&mail.from, &mail.subject, "Proofs").expect("letter");
    let snapshot = mail_engine::Snapshot {
        value: letter,
        warning: None,
    };
    s.letter_opened(
        &request,
        opening,
        mail,
        Ok(Some((snapshot, Default::default(), None, None))),
    );
    assert!(s.selected.is_none(), "the letter is not shown");
    assert_eq!(s.focus_unread(), 2, "nothing was marked read");
}

/// Adds a one-message conversation whose message is indexed once per copy, the first leading.
fn add_copies(s: &mut State, pile: Pile, copies: &[(MessageKey, bool, bool)]) {
    use mail_engine::threads::{Conversation, Member};
    let mut copies = copies.iter().map(|(key, read, starred)| {
        let mail = mail_core::Summary {
            id: key.id.clone(),
            internet_id: Some("<copied@example.org>".into()),
            from: "Rowan Hale <rowan@example.org>".into(),
            subject: "Copied around".into(),
            date: "2026-12-02T10:00:00Z".into(),
            read: *read,
            starred: *starred,
            ..Default::default()
        };
        (key.clone(), mail)
    });
    let (key, mail) = copies.next().expect("a copy");
    let mut member = Member::new(key, mail);
    member.other_copies = copies.collect();
    s.book = s
        .book
        .conversations()
        .cloned()
        .chain([Conversation {
            id: Uuid::from_u128(300),
            name: String::new(),
            pile,
            comeback: Default::default(),
            members: vec![member],
        }])
        .collect();
}

fn listed_keys(s: &State) -> Vec<MessageKey> {
    s.list_rows().into_iter().map(|r| r.key).collect()
}

#[test]
fn a_starred_copy_keeps_a_reply_later_message_in_focus_beside_its_unread_inbox_copy() {
    let (mut s, _, b) = focus();
    // Unread and unstarred in the inbox, read and starred in Archive; filed in Reply later.
    add_copies(
        &mut s,
        Pile::ReplyLater,
        &[
            (key(b, "Inbox", "9"), false, false),
            (key(b, "Archive", "19"), true, true),
        ],
    );
    assert!(listed_keys(&s).contains(&key(b, "Archive", "19")));
}

#[test]
fn a_starred_message_in_archive_and_trash_shows_its_archive_copy_in_either_order() {
    for trash_first in [true, false] {
        let (mut s, _, b) = focus();
        let mut copies = [
            (key(b, "Trash", "t1"), true, true),
            (key(b, "Archive", "a1"), true, true),
        ];
        if !trash_first {
            copies.reverse();
        }
        add_copies(&mut s, Pile::Inbox, &copies);
        let listed = listed_keys(&s);
        assert!(
            listed.contains(&key(b, "Archive", "a1")),
            "trash first: {trash_first}"
        );
        assert!(
            !listed.contains(&key(b, "Trash", "t1")),
            "trash first: {trash_first}"
        );
    }
}

#[test]
fn unstarring_a_gmail_message_under_one_label_takes_it_out_of_focus_at_once() {
    let (mut s, a, _) = focus();
    let labels = [key(a, "Archive", "g1"), key(a, "Starred", "g1")];
    add_copies(
        &mut s,
        Pile::Inbox,
        &[
            (labels[0].clone(), true, true),
            (labels[1].clone(), true, true),
        ],
    );
    assert!(listed_keys(&s).iter().any(|k| k.id == "g1"));
    s.change_at(labels[1].clone(), Action::Star(false));
    assert!(
        !listed_keys(&s).iter().any(|k| k.id == "g1"),
        "while it is pending"
    );
}

#[test]
fn a_confirmed_gmail_change_reaches_every_label_in_the_open_book() {
    for action in [Action::Star(false), Action::Trash] {
        let (mut s, a, _) = focus();
        let labels = [key(a, "Archive", "g1"), key(a, "Starred", "g1")];
        add_copies(
            &mut s,
            Pile::Inbox,
            &[
                (labels[0].clone(), true, true),
                (labels[1].clone(), true, true),
            ],
        );
        s.apply_message_change(&labels[0], &action);
        assert!(
            !listed_keys(&s).iter().any(|k| k.id == "g1"),
            "{action:?} through one label"
        );
    }
}

#[test]
fn an_exchange_copy_in_another_folder_keeps_its_own_star() {
    let (mut s, _, b) = focus();
    // Exchange keeps a separate copy per folder, here under the same ID by coincidence.
    let copies = [key(b, "Archive", "x1"), key(b, "Starred", "x1")];
    add_copies(
        &mut s,
        Pile::Inbox,
        &[
            (copies[0].clone(), true, true),
            (copies[1].clone(), true, true),
        ],
    );
    s.apply_message_change(&copies[0], &Action::Star(false));
    assert!(listed_keys(&s).contains(&copies[1]));
}

#[test]
fn a_search_lists_the_copy_it_accepts_and_leaves_the_count_alone() {
    let (mut s, _, b) = focus();
    // Unread and unstarred in the inbox, read and starred in Archive.
    add_copies(
        &mut s,
        Pile::Inbox,
        &[
            (key(b, "Inbox", "9"), false, false),
            (key(b, "Archive", "19"), true, true),
        ],
    );
    let count = s.focus_unread();
    s.filters.applied = mail_core::MailSearch::parse("is:starred").expect("a search");
    assert!(listed_keys(&s).contains(&key(b, "Archive", "19")));
    assert_eq!(s.focus_unread(), count);
}

#[test]
fn archiving_a_starred_gmail_message_keeps_it_in_focus_under_its_other_label() {
    let (mut s, a, _) = focus();
    let (inbox, label) = (key(a, "Inbox", "g1"), key(a, "Starred", "g1"));
    add_copies(
        &mut s,
        Pile::Inbox,
        &[(inbox.clone(), true, true), (label.clone(), true, true)],
    );
    let ticket = s.stage_message(&inbox, &Action::Archive);
    assert_eq!(
        listed_keys(&s).into_iter().find(|k| k.id == "g1"),
        Some(label.clone()),
        "while pending"
    );
    s.finish_message(ticket, &inbox, &Action::Archive, true);
    assert_eq!(
        listed_keys(&s).into_iter().find(|k| k.id == "g1"),
        Some(label.clone()),
        "once archived"
    );
}

/// Shows any copy of a message in the reader, as a finished open does.
fn open_copy(s: &mut State, key: &MessageKey) {
    let (_, mail) = s.book.copy(key).expect("in the book");
    let mail = mail.clone();
    s.selected = crate::scenes::letter(&mail.from, &mail.subject, "Hello").map(|l| (mail, l));
    s.selected_key = Some(key.clone());
}

#[test]
fn power_through_offers_nothing_once_the_open_message_no_longer_qualifies() {
    let (mut s, a, b) = focus();
    for id in ["1", "2"] {
        s.change_at(key(a, "Inbox", id), Action::Read(true));
    }
    let archived = key(b, "Archive", "u1");
    add_copies(&mut s, Pile::Inbox, &[(archived.clone(), false, true)]);
    open_copy(&mut s, &archived);
    assert_eq!(s.power_through_count(), 1);
    s.change_at(archived.clone(), Action::Star(false));
    assert!(
        listed_keys(&s).contains(&archived),
        "the open message stays listed"
    );
    assert_eq!(s.focus_unread(), 0);
    assert_eq!(s.power_through_count(), 0);
    assert!(s.power_through_queue().is_empty());
}

#[test]
fn power_through_queues_a_qualifying_unread_copy_while_a_read_copy_is_open() {
    let (mut s, _, b) = focus();
    let (inbox, archive) = (key(b, "Inbox", "9"), key(b, "Archive", "19"));
    add_copies(
        &mut s,
        Pile::Inbox,
        &[(inbox.clone(), false, false), (archive.clone(), true, true)],
    );
    open_copy(&mut s, &archive);
    assert!(
        listed_keys(&s).contains(&archive),
        "the row shows the open copy"
    );
    assert!(s.power_through_queue().contains(&inbox));
}

#[test]
fn a_pending_gmail_unstar_reaches_a_label_copy_that_arrives_with_a_new_book() {
    for success in [false, true] {
        let (mut s, a, _) = focus();
        let (inbox, label) = (key(a, "Inbox", "g1"), key(a, "Starred", "g1"));
        add_copies(&mut s, Pile::Inbox, &[(inbox.clone(), true, true)]);
        let ticket = s.stage_message(&inbox, &Action::Star(false));
        // A conversation snapshot arrives that also holds the message under another label.
        add_copies(
            &mut s,
            Pile::Inbox,
            &[(inbox.clone(), true, true), (label.clone(), true, true)],
        );
        assert!(
            !listed_keys(&s).iter().any(|k| k.id == "g1"),
            "while pending"
        );
        s.finish_message(ticket, &inbox, &Action::Star(false), success);
        assert_eq!(
            listed_keys(&s).iter().any(|k| k.id == "g1"),
            !success,
            "succeeded: {success}"
        );
    }
}

/// An unread, starred Gmail message filed in the inbox.
fn unread_gmail_message(s: &mut State, a: Uuid) -> MessageKey {
    let inbox = key(a, "Inbox", "g1");
    add_copies(s, Pile::Inbox, &[(inbox.clone(), false, true)]);
    inbox
}
/// The snapshot after a background import indexed that message under a newer label, which
/// now leads its copies.
fn newer_label(s: &mut State, a: Uuid) {
    add_copies(
        s,
        Pile::Inbox,
        &[
            (key(a, "Starred", "g1"), false, true),
            (key(a, "Inbox", "g1"), false, true),
        ],
    );
}

#[test]
fn power_through_still_opens_a_message_whose_newer_gmail_label_arrived_mid_session() {
    let (mut s, a, _) = focus();
    s.change_at(key(a, "Inbox", "1"), Action::Read(true));
    let queued = unread_gmail_message(&mut s, a);
    s.start_triage();
    assert_eq!(
        s.triage.as_ref().map(|t| t.queue.clone()),
        Some(vec![key(a, "Inbox", "2"), queued])
    );
    newer_label(&mut s, a);
    s.triage(crate::triage::Step::Skip);
    let current = s.triage.as_ref().and_then(|t| t.current()).cloned();
    assert_eq!(current.map(|k| k.id), Some("g1".to_owned()));
}

#[test]
fn a_one_message_session_started_while_busy_opens_it_after_a_newer_gmail_label_arrives() {
    let (mut s, a, _) = focus();
    for id in ["1", "2"] {
        s.change_at(key(a, "Inbox", id), Action::Read(true));
    }
    unread_gmail_message(&mut s, a);
    s.busy = Some(crate::i18n::Label::Working);
    s.start_triage();
    newer_label(&mut s, a);
    s.busy = None;
    s.resume_triage();
    let triage = s.triage.as_ref().expect("the session goes on");
    assert!(!triage.finished(), "it opens rather than completing");
    assert_eq!(triage.current().map(|k| k.id.as_str()), Some("g1"));
    assert_eq!(s.focus_unread(), 1);
}

#[test]
fn power_through_opens_another_gmail_label_when_the_queued_one_left_the_book() {
    let (mut s, a, _) = focus();
    for id in ["1", "2"] {
        s.change_at(key(a, "Inbox", id), Action::Read(true));
    }
    unread_gmail_message(&mut s, a);
    s.busy = Some(crate::i18n::Label::Working);
    s.start_triage();
    // The message left the inbox elsewhere; it is still unread and starred under a label.
    let label = key(a, "Starred", "g1");
    add_copies(&mut s, Pile::Inbox, &[(label.clone(), false, true)]);
    s.busy = None;
    s.resume_triage();
    let triage = s.triage.as_ref().expect("the session goes on");
    assert_eq!(
        triage.current(),
        Some(&label),
        "the queue now names the label it opens"
    );
}

#[test]
fn archiving_a_queued_gmail_message_still_unread_under_another_label_keeps_it_in_the_session() {
    for archive_first in [true, false] {
        let (mut s, a, _) = focus();
        s.change_at(key(a, "Inbox", "1"), Action::Read(true));
        let (inbox, label) = (key(a, "Inbox", "g1"), key(a, "Starred", "g1"));
        add_copies(
            &mut s,
            Pile::Inbox,
            &[(inbox.clone(), false, true), (label.clone(), false, true)],
        );
        s.start_triage();
        let first = key(a, "Inbox", "2");
        assert_eq!(
            s.triage.as_ref().map(|t| t.queue.clone()),
            Some(vec![first.clone(), inbox.clone()]),
            "the session queues the message under its inbox label"
        );
        open(&mut s, &first);
        // The second queued message is archived from its context menu meanwhile.
        let ticket = s.stage_message(&inbox, &Action::Archive);
        if archive_first {
            s.finish_message(ticket, &inbox, &Action::Archive, true);
        }
        s.triage(crate::triage::Step::Next);
        if !archive_first {
            s.finish_message(ticket, &inbox, &Action::Archive, true);
        }
        let triage = s.triage.as_ref().expect("the session goes on");
        assert!(!triage.finished(), "archive first: {archive_first}");
        assert_eq!(
            triage.current(),
            Some(&label),
            "archive first: {archive_first}"
        );
    }
}
