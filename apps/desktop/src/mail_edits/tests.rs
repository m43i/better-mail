use super::*;

fn mailbox() -> (State, MessageKey) {
    let mut state = State::default();
    crate::scenes::mailbox(&mut state);
    let key = state.selected_key.clone().unwrap();
    (state, key)
}

#[test]
fn a_rejected_trash_move_should_restore_the_open_reader_and_its_inbox_row() {
    let (mut s, key) = mailbox();
    let ticket = s.stage_message(&key, &Action::Trash);
    assert!(s.reader_leaving());
    assert!(!s.list_rows().iter().any(|r| r.key == key));
    assert!(s.busy.is_none());
    s.finish_message(ticket, &key, &Action::Trash, false);
    assert!(!s.reader_leaving());
    assert_eq!(s.selected_key.as_ref(), Some(&key));
    assert!(s.list_rows().iter().any(|r| r.key == key));
}

#[test]
fn switching_folders_during_a_move_should_show_the_destination_and_rollback_only_that_row() {
    let (mut s, key) = mailbox();
    let ticket = s.stage_message(&key, &Action::Trash);
    s.unified = false;
    s.pick_folder("Trash".into());
    let mut other = s.sections[&key.account].page.messages[1].clone();
    other.id = key.id.clone(); // UIDs are folder-local.
    s.page.messages.push(other.clone());
    let rows = s.list_rows();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|r| s.edits.is_arrival(&r.key) && r.key.id != key.id)
    );
    s.finish_message(ticket, &key, &Action::Trash, false);
    assert_eq!(s.folder, "Trash");
    assert!(s.selected_key.is_none());
    assert_eq!(s.list_rows()[0].mail.subject, other.subject);
    assert_eq!(s.list_rows().len(), 1);
}

#[test]
fn a_confirmed_move_should_use_the_destination_uid_after_refresh() {
    let (mut s, key) = mailbox();
    let mut confirmed = s.known_mail(&key).unwrap().clone();
    let ticket = s.stage_message(&key, &Action::Trash);
    s.finish_message(ticket, &key, &Action::Trash, true);
    assert!(s.selected.is_none());
    s.unified = false;
    s.pick_folder("Trash".into());
    assert!(s.edits.is_arrival(&s.list_rows()[0].key));
    confirmed.id = "new-uid".into();
    s.page.messages.push(confirmed);
    s.edits.refreshed(key.account, "Trash");
    let rows = s.list_rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key.id, "new-uid");
    assert!(!s.edits.is_arrival(&rows[0].key));
}

#[test]
fn a_failed_earlier_flag_should_preserve_newer_toggles_and_independent_changes() {
    let (mut s, key) = mailbox();
    let star = s.stage_message(&key, &Action::Star(true));
    let read = s.stage_message(&key, &Action::Read(false));
    let unstar = s.stage_message(&key, &Action::Star(false));
    s.finish_message(star, &key, &Action::Star(true), false);
    s.finish_message(read, &key, &Action::Read(false), true);
    let row = s.list_rows().into_iter().find(|r| r.key == key).unwrap();
    assert!(!row.mail.starred && !row.mail.read);
    s.finish_message(unstar, &key, &Action::Star(false), false);
    assert!(!s.known_mail(&key).unwrap().read);
    assert!(!s.known_mail(&key).unwrap().starred);
}

#[test]
fn tag_and_pile_changes_should_be_visible_and_roll_back_independently() {
    let (mut s, key) = mailbox();
    let [tag, ..] = crate::scenes::tags(&mut s);
    let id = s.thread_for(&key).unwrap().id;
    let target = TagTarget::Conversation(id);
    let on = !s.has_tag(&target, tag);
    let t = s.stage_choice(Choice::Tag(target.clone(), tag, on));
    let p = s.stage_choice(Choice::Pile(id, Pile::ReplyLater, None));
    assert_eq!(s.has_tag(&target, tag), on);
    assert!(!s.list_rows().iter().any(|r| r.key == key));
    s.show_pile(Pile::ReplyLater);
    assert!(s.list_rows().iter().any(|r| r.key == key));
    s.finish_choice(t, true);
    s.finish_choice(p, false);
    assert!(s.list_rows().iter().all(|r| r.key != key));
    assert_eq!(s.has_tag(&target, tag), on);
}

#[test]
fn rejecting_an_old_rename_should_leave_the_latest_title_visible() {
    let (mut s, key) = mailbox();
    let id = s.thread_for(&key).unwrap().id;
    let first = s.stage_choice(Choice::Rename(id, "First title".into()));
    let second = s.stage_choice(Choice::Rename(id, "Final title".into()));
    s.finish_choice(first, false);
    assert_eq!(s.shown_title(s.thread_for(&key).unwrap()), "Final title");
    s.finish_choice(second, true);
    assert_eq!(s.thread_for(&key).unwrap().title(), "Final title");
}
