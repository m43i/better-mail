use super::*;
use rune::Mods;

fn key(account: Uuid, id: &str) -> MessageKey {
    MessageKey {
        account,
        folder: "Inbox".into(),
        id: id.into(),
    }
}

/// All inboxes from the mailbox scene, nothing open: rows 0, 3, 1, 4, 2 newest first;
/// 0, 1, 2 belong to the first account and 3, 4 to the second.
fn inbox() -> (State, Uuid, Uuid) {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    s.clear_reader();
    let (a, b) = (s.accounts[0].id, s.accounts[1].id);
    (s, a, b)
}

const CMD: Mods = Mods {
    cmd: true,
    shift: false,
    alt: false,
    ctrl: false,
    logo: false,
};
const SHIFT: Mods = Mods {
    shift: true,
    cmd: false,
    alt: false,
    ctrl: false,
    logo: false,
};

#[test]
fn a_primary_click_toggles_rows_and_a_plain_click_opens_instead() {
    let (mut s, a, b) = inbox();
    assert!(s.click_row(&key(a, "0"), CMD));
    assert!(s.click_row(&key(b, "3"), CMD));
    assert_eq!(s.selected_rows(), vec![key(a, "0"), key(b, "3")]);
    assert!(s.click_row(&key(a, "0"), CMD));
    assert_eq!(s.selected_rows(), vec![key(b, "3")]);
    assert!(!s.click_row(&key(a, "1"), Mods::default()));
    assert!(s.selection.is_empty(), "a plain click starts over");
}

#[test]
fn a_shift_click_selects_the_listed_range_from_the_anchor() {
    let (mut s, a, b) = inbox();
    s.click_row(&key(b, "3"), Mods::default());
    assert!(s.click_row(&key(b, "4"), SHIFT));
    assert_eq!(
        s.selected_rows(),
        vec![key(b, "3"), key(a, "1"), key(b, "4")]
    );
    // Shift again from the same anchor replaces the range rather than adding to it.
    s.click_row(&key(a, "0"), SHIFT);
    assert_eq!(s.selected_rows(), vec![key(a, "0"), key(b, "3")]);
}

#[test]
fn the_open_message_joins_the_first_primary_click() {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let (a, b) = (s.accounts[0].id, s.accounts[1].id);
    s.click_row(&key(b, "4"), CMD);
    assert_eq!(s.selected_rows(), vec![key(a, "0"), key(b, "4")]);
}

#[test]
fn keyboard_selection_extends_from_the_anchor_and_selects_everything() {
    let (mut s, a, b) = inbox();
    let press = |s: &mut State, key, mods| s.selection_key(&rune::KeyEvent { key, mods });
    assert!(press(&mut s, rune::Key::Down, SHIFT));
    assert_eq!(s.selected_rows(), vec![key(a, "0")]);
    press(&mut s, rune::Key::Down, SHIFT);
    press(&mut s, rune::Key::Down, SHIFT);
    assert_eq!(
        s.selected_rows(),
        vec![key(a, "0"), key(b, "3"), key(a, "1")]
    );
    press(&mut s, rune::Key::Up, SHIFT);
    assert_eq!(s.selected_rows(), vec![key(a, "0"), key(b, "3")]);
    assert!(press(&mut s, rune::Key::Command('a'), CMD));
    assert_eq!(s.selected_rows().len(), 5);
    assert!(press(&mut s, rune::Key::Escape, Mods::default()));
    assert!(!s.selecting());
}

#[test]
fn a_folder_takes_only_rows_from_its_own_account() {
    let (s, a, b) = inbox();
    let rows = vec![key(a, "0"), key(b, "3"), key(a, "1")];
    let plan = s.plan(
        &rows,
        &Filing::Folder {
            account: a,
            folder: "Archive".into(),
        },
    );
    assert_eq!(plan.eligible(), 2);
    assert_eq!(plan.skipped.other_account, 1);
    let plan = s.plan(
        &rows,
        &Filing::Folder {
            account: a,
            folder: "Inbox".into(),
        },
    );
    assert_eq!(plan.eligible(), 0, "rows are already in that folder");
}

#[test]
fn a_grouped_row_moves_every_message_of_its_conversation_in_that_folder() {
    let (mut s, a, _) = inbox();
    s.preferences.group_by_conversation = true;
    let plan = s.plan(&[key(a, "0")], &Filing::Archive);
    assert_eq!(plan.messages(), vec![key(a, "0"), key(a, "5")]);
    s.preferences.group_by_conversation = false;
    let plan = s.plan(&[key(a, "0")], &Filing::Archive);
    assert_eq!(plan.messages(), vec![key(a, "0")]);
}

#[test]
fn piles_and_tags_file_each_conversation_once_and_skip_those_already_there() {
    let (mut s, a, b) = inbox();
    let [editorial, ..] = crate::scenes::tags(&mut s);
    let rows = vec![key(a, "0"), key(b, "3")];
    let plan = s.plan(&rows, &Filing::Pile(Pile::ReplyLater));
    assert_eq!(plan.conversations().len(), 2);
    let plan = s.plan(&rows, &Filing::Pile(Pile::Inbox));
    assert_eq!((plan.eligible(), plan.skipped.already), (0, 2));
    let thread = s.thread_for(&key(a, "0")).unwrap().id;
    s.tags
        .book
        .set(&TagTarget::Conversation(thread), editorial, true);
    let plan = s.plan(&rows, &Filing::Tag(editorial));
    assert_eq!((plan.eligible(), plan.skipped.already), (1, 1));
}

#[test]
fn filing_to_a_pile_leaves_the_inbox_and_clears_the_selection() {
    let (mut s, a, b) = inbox();
    s.click_row(&key(a, "0"), CMD);
    s.click_row(&key(b, "3"), CMD);
    s.file_selection(Filing::Pile(Pile::SetAside));
    let listed: Vec<_> = s.list_rows().into_iter().map(|r| r.key).collect();
    assert_eq!(listed, vec![key(a, "1"), key(b, "4"), key(a, "2")]);
    assert!(s.selection.is_empty());
    assert!(s.notice.contains(Label::SetAside.get()), "{}", s.notice);
    s.show_pile(Pile::SetAside);
    assert_eq!(s.list_rows().len(), 2);
}

#[test]
fn moving_rows_removes_them_from_every_list_and_reports_other_accounts() {
    let (mut s, a, b) = inbox();
    s.file_rows(
        vec![key(a, "0"), key(b, "3")],
        Filing::Folder {
            account: a,
            folder: "Archive".into(),
        },
    );
    let listed: Vec<_> = s.list_rows().into_iter().map(|r| r.key).collect();
    assert!(!listed.contains(&key(a, "0")));
    assert!(
        listed.contains(&key(b, "3")),
        "the other account's row stays"
    );
    assert!(s.thread_for(&key(a, "0")).is_none());
    assert!(
        s.notice.contains(Label::OtherAccountStays.get()),
        "{}",
        s.notice
    );
}

#[test]
fn a_partial_failure_keeps_the_failed_rows_chosen_and_says_why() {
    let (mut s, a, b) = inbox();
    let rows = vec![key(a, "0"), key(b, "3"), key(a, "1")];
    for row in &rows {
        s.click_row(row, CMD);
    }
    let plan = s.plan(&rows, &Filing::Archive);
    let outcome = Outcome {
        messages: vec![
            (key(a, "0"), Ok(())),
            (key(a, "5"), Ok(())),
            (key(b, "3"), Err("Exchange refused the move".into())),
            (key(a, "1"), Ok(())),
        ],
        ..Default::default()
    };
    let staged = s.stage_filing(&plan);
    s.finish_filing(&plan, staged, outcome);
    assert_eq!(s.selected_rows(), vec![key(b, "3")]);
    let listed: Vec<_> = s.list_rows().into_iter().map(|r| r.key).collect();
    assert_eq!(listed, vec![key(b, "3"), key(b, "4"), key(a, "2")]);
    assert!(s.notice.contains("1 "), "{}", s.notice);
    assert!(
        s.notice.contains("Exchange refused the move"),
        "{}",
        s.notice
    );
}

#[test]
fn a_failed_conversation_keeps_its_row_chosen() {
    let (mut s, a, b) = inbox();
    let rows = vec![key(a, "0"), key(b, "3")];
    for row in &rows {
        s.click_row(row, CMD);
    }
    let plan = s.plan(&rows, &Filing::Pile(Pile::ReplyLater));
    let failed = s.thread_for(&key(b, "3")).unwrap().id;
    let done = s.thread_for(&key(a, "0")).unwrap().id;
    let staged = s.stage_filing(&plan);
    s.finish_filing(
        &plan,
        staged,
        Outcome {
            conversations: vec![(done, Ok(())), (failed, Err("stale".into()))],
            ..Default::default()
        },
    );
    assert_eq!(s.selected_rows(), vec![key(b, "3")]);
    assert!(s.notice.contains("stale"), "{}", s.notice);
}

#[test]
fn permanent_deletion_waits_for_confirmation() {
    let (mut s, a, _) = inbox();
    s.preferences.mailboxes.insert(
        a.to_string(),
        mail_engine::MailboxOptions {
            delete: DeleteBehavior::Permanent,
            ..Default::default()
        },
    );
    s.click_row(&key(a, "0"), CMD);
    s.file_selection(Filing::Trash);
    assert!(s.selection.confirm_permanent.is_some());
    assert!(s.list_rows().iter().any(|r| r.key == key(a, "0")));
    s.confirm_permanent_delete();
    assert!(!s.list_rows().iter().any(|r| r.key == key(a, "0")));
}

#[test]
fn read_and_star_keep_the_selection() {
    let (mut s, a, b) = inbox();
    s.click_row(&key(a, "1"), CMD);
    s.click_row(&key(b, "3"), CMD);
    s.file_selection(Filing::Read(true));
    assert_eq!(s.selected_rows().len(), 2);
    assert!(
        s.list_rows()
            .iter()
            .all(|r| !s.selection.contains(&r.key) || r.mail.read)
    );
}

#[test]
fn a_drag_rests_on_a_collapsed_account_before_it_opens() {
    let (mut s, a, _) = inbox();
    s.drag = Some(DragSession::new(vec![key(a, "0")]));
    let point = [40., 300.];
    assert!(s.drag_over(Place::Target(DropTarget::Account(a)), Some(point)));
    assert_eq!(s.poll_spring_load(1.0), (false, Some(SPRING_LOAD)));
    assert!(!s.poll_spring_load(1.3).0);
    assert!(s.poll_spring_load(1.0 + SPRING_LOAD).0);
    assert!(s.expanded_accounts.contains(&a));
    // Leaving before the delay cancels it.
    s.drag_over(Place::Target(DropTarget::Account(a)), Some(point));
    s.drag_over(Place::Target(DropTarget::Account(a)), None);
    assert_eq!(s.poll_spring_load(9.0), (false, None));
}

#[test]
fn the_preview_shrinks_over_the_sidebar_and_names_the_target() {
    let (mut s, a, _) = inbox();
    s.drag = Some(DragSession::new(vec![key(a, "0")]));
    let point = [500., 300.];
    s.drag_over(Place::Window, Some(point));
    assert!(!s.drag.as_ref().unwrap().in_sidebar);
    let target = DropTarget::Pile(Pile::ReplyLater);
    // Leaving the window area and entering a target arrive in that order.
    s.drag_over(Place::Target(target.clone()), Some(point));
    let drag = s.drag.as_ref().unwrap();
    assert!(drag.in_sidebar);
    assert_eq!(drag.target, Some(target.clone()));
    s.drag_over(Place::Target(target), None);
    s.drag_over(Place::Sidebar, Some(point));
    let drag = s.drag.as_ref().unwrap();
    assert!(drag.in_sidebar && drag.target.is_none());
}

#[test]
fn a_bulk_failure_should_leave_a_newer_selection_alone() {
    let (mut s, a, b) = inbox();
    s.preferences.group_by_conversation = false;
    let message = key(a, "1");
    s.click_row(&message, CMD);
    let plan = s.plan(std::slice::from_ref(&message), &Filing::Archive);
    let staged = s.stage_filing(&plan);
    let chosen = key(b, "3");
    s.click_row(&chosen, CMD);
    s.finish_filing(
        &plan,
        staged,
        Outcome {
            messages: vec![(message, Err("Offline".into()))],
            ..Default::default()
        },
    );
    assert_eq!(s.selected_rows(), vec![chosen]);
    assert!(s.notice.contains("Offline"));
}

/// The mailbox scene with Alex's older reply "5" listed in the first inbox beside "0", its
/// conversation, and "5" open.
fn older_reply_open(grouped: bool) -> (State, Uuid, Uuid) {
    let (mut s, a, b) = inbox();
    s.preferences.group_by_conversation = grouped;
    let reply = s
        .thread_for(&key(a, "0"))
        .and_then(|t| t.members.iter().find(|m| m.key.id == "5"))
        .map(|m| m.mail.clone())
        .expect("the scene's reply");
    s.sections
        .get_mut(&a)
        .expect("section")
        .page
        .messages
        .push(reply.clone());
    s.selected = crate::scenes::letter(&reply.from, &reply.subject, "Hi").map(|l| (reply, l));
    s.selected_key = Some(key(a, "5"));
    (s, a, b)
}

#[test]
fn a_primary_click_adds_the_exact_open_message_when_conversations_are_not_grouped() {
    let (mut s, a, _) = older_reply_open(false);
    s.click_row(&key(a, "1"), CMD);
    assert_eq!(s.selected_rows(), vec![key(a, "1"), key(a, "5")]);
}

#[test]
fn a_primary_click_adds_the_open_conversations_row_when_conversations_are_grouped() {
    let (mut s, a, _) = older_reply_open(true);
    s.click_row(&key(a, "1"), CMD);
    assert_eq!(s.selected_rows(), vec![key(a, "0"), key(a, "1")]);
}
