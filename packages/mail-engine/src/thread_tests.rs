use crate::{Engine, threads::*};
use mail_core::{Account, Provider, Summary, Uuid};
use rusqlite::params;
fn account(e: &Engine, email: &str) -> Account {
    let a = Account::new(email, Provider::Gmail).unwrap();
    e.db.execute(
        "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
        params![
            a.id.to_string(),
            a.email,
            serde_json::to_string(&a).unwrap()
        ],
    )
    .unwrap();
    a
}
fn item(id: &str, mid: &str, parent: Option<&str>) -> Summary {
    Summary {
        id: id.into(),
        internet_id: Some(mid.into()),
        subject: mid.into(),
        thread_keys: parent.map(|p| format!("mid:{p}")).into_iter().collect(),
        ..Default::default()
    }
}
#[test]
fn a_mailbox_snapshot_loads_the_whole_visible_thread_and_filed_mail_without_unrelated_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = account(&e, "demo@example.org").id;
    let key = |id: &str| MessageKey {
        account,
        folder: "Archive".into(),
        id: id.into(),
    };
    let items = [
        item("1", "root", None),
        item("2", "follow-up", Some("root")),
        item("3", "unrelated", None),
        item("4", "saved", None),
    ];
    e.index_messages(account, "Archive", &items, false).unwrap();
    let filed = e.conversations().unwrap().containing(&key("4")).unwrap().id;
    e.edit_conversation(filed, ThreadEdit::File(Pile::SetAside, None))
        .unwrap();
    let book = e
        .conversation_snapshot(&ConversationScope::Mailbox(vec![key("2")]))
        .unwrap();
    assert_eq!(book.conversations().count(), 2);
    assert_eq!(book.containing(&key("2")).unwrap().members.len(), 2);
    assert!(book.contains_thread(&filed));
    assert!(book.containing(&key("3")).is_none());
}
#[test]
fn a_mailbox_snapshot_includes_the_focus_mail_of_unloaded_pages() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = account(&e, "focus@example.org").id;
    let folders = serde_json::json!([{"id":"INBOX","name":"Inbox","inbox":true},{"id":"Archive","name":"Archive","inbox":false}]);
    e.db.execute(
        "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'folders','','',?)",
        params![account.to_string(), serde_json::to_vec(&folders).unwrap()],
    )
    .unwrap();
    let key = |folder: &str, id: &str| MessageKey {
        account,
        folder: folder.into(),
        id: id.into(),
    };
    let read = |s: Summary| Summary { read: true, ..s };
    e.index_messages(
        account,
        "INBOX",
        &[item("1", "unread", None), read(item("2", "read", None))],
        false,
    )
    .unwrap();
    e.index_messages(
        account,
        "Archive",
        &[
            Summary {
                starred: true,
                ..read(item("3", "starred", None))
            },
            item("4", "unread elsewhere", None),
        ],
        false,
    )
    .unwrap();
    let book = e
        .conversation_snapshot(&ConversationScope::Mailbox(vec![]))
        .unwrap();
    assert!(book.containing(&key("INBOX", "1")).is_some());
    assert!(book.containing(&key("Archive", "3")).is_some());
    assert!(book.containing(&key("INBOX", "2")).is_none());
    assert!(book.containing(&key("Archive", "4")).is_none());
}
/// Indexes one message filed in the inbox and under a label (the same Message-ID twice), in the
/// given order, and returns the member a mailbox snapshot lists for it.
fn kept_copy(inbox_first: bool, inbox: Summary, label: Summary) -> Member {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = account(&e, "labels@example.org").id;
    let folders = serde_json::json!([{"id":"INBOX","name":"Inbox","inbox":true},{"id":"Work","name":"Work","inbox":false}]);
    e.db.execute(
        "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'folders','','',?)",
        params![account.to_string(), serde_json::to_vec(&folders).unwrap()],
    )
    .unwrap();
    let mut copies = [("INBOX", inbox), ("Work", label)];
    if !inbox_first {
        copies.reverse();
    }
    for (folder, mail) in copies {
        e.index_messages(account, folder, &[mail], false).unwrap();
    }
    let book = e
        .conversation_snapshot(&ConversationScope::Mailbox(vec![]))
        .unwrap();
    let members: Vec<_> = book
        .conversations()
        .flat_map(|t| t.members.clone())
        .collect();
    assert_eq!(members.len(), 1, "one member per Message-ID");
    members.into_iter().next().unwrap()
}
/// The copy of a member filed in `folder`, with its own flags.
fn copy_in<'a>(member: &'a Member, folder: &str) -> &'a Summary {
    member
        .copies()
        .find(|(key, _)| key.folder == folder)
        .map(|(_, mail)| mail)
        .unwrap_or_else(|| panic!("no copy in {folder}"))
}
#[test]
fn a_message_under_another_label_keeps_its_unread_inbox_copy_in_either_order() {
    for inbox_first in [true, false] {
        let inbox = item("10", "labelled", None);
        let label = Summary {
            read: true,
            ..item("20", "labelled", None)
        };
        let kept = kept_copy(inbox_first, inbox, label);
        assert!(!copy_in(&kept, "INBOX").read, "inbox first: {inbox_first}");
        assert!(copy_in(&kept, "Work").read, "inbox first: {inbox_first}");
    }
}
#[test]
fn a_message_under_another_label_keeps_its_starred_copy_in_either_order() {
    for inbox_first in [true, false] {
        let inbox = Summary {
            read: true,
            ..item("10", "labelled", None)
        };
        let label = Summary {
            read: true,
            starred: true,
            ..item("20", "labelled", None)
        };
        let kept = kept_copy(inbox_first, inbox, label);
        assert!(copy_in(&kept, "Work").starred, "inbox first: {inbox_first}");
        assert!(
            !copy_in(&kept, "INBOX").starred,
            "inbox first: {inbox_first}"
        );
    }
}
/// An account of `provider` whose cached folder list has an inbox and one other folder.
fn two_folder_account(e: &Engine, provider: Provider, other: &str) -> Uuid {
    let a = Account::new("copies@example.org", provider).unwrap();
    e.db.execute(
        "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
        params![
            a.id.to_string(),
            a.email,
            serde_json::to_string(&a).unwrap()
        ],
    )
    .unwrap();
    let folders = serde_json::json!([{"id":"INBOX","name":"Inbox","inbox":true},{"id":other,"name":other,"inbox":false}]);
    e.db.execute(
        "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'folders','','',?)",
        params![a.id.to_string(), serde_json::to_vec(&folders).unwrap()],
    )
    .unwrap();
    a.id
}
#[test]
fn unstarring_a_gmail_message_under_one_label_unstars_it_under_every_label() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = two_folder_account(&e, Provider::Gmail, "All");
    // Gmail lists the same message, by its own ID, under each of its labels.
    let starred = Summary {
        read: true,
        starred: true,
        ..item("g1", "labelled", None)
    };
    for folder in ["INBOX", "All"] {
        e.index_messages(account, folder, std::slice::from_ref(&starred), false)
            .unwrap();
    }
    e.remember_change(account, "INBOX", "g1", mail_core::Change::Star(false))
        .unwrap();
    let book = e.conversation_snapshot(&ConversationScope::All).unwrap();
    let members: Vec<_> = book
        .conversations()
        .flat_map(|t| t.members.clone())
        .collect();
    assert_eq!(members.len(), 1);
    assert!(members[0].copies().count() == 2);
    assert!(members[0].copies().all(|(_, mail)| !mail.starred));
    let focus = e
        .conversation_snapshot(&ConversationScope::Mailbox(vec![]))
        .unwrap();
    assert_eq!(focus.conversations().count(), 0, "read and unstarred");
}
#[test]
fn imap_copies_of_a_message_in_two_folders_keep_their_own_flags() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = two_folder_account(&e, imap_provider(), "Archive");
    // Each folder holds its own copy under its own UID, with the same Message-ID.
    e.index_messages(account, "INBOX", &[item("7", "copied", None)], false)
        .unwrap();
    e.index_messages(account, "Archive", &[item("42", "copied", None)], false)
        .unwrap();
    e.remember_change(account, "Archive", "42", mail_core::Change::Read(true))
        .unwrap();
    let key = |folder: &str, id: &str| MessageKey {
        account,
        folder: folder.into(),
        id: id.into(),
    };
    let inbox = e.indexed_summary(&key("INBOX", "7")).unwrap().unwrap();
    let archive = e.indexed_summary(&key("Archive", "42")).unwrap().unwrap();
    assert!(!inbox.read, "the server changed only the Archive copy");
    assert!(archive.read);
}
#[test]
fn a_starred_message_in_archive_and_trash_keeps_both_copies_in_either_order() {
    for trash_last in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Engine::open_at(dir.path()).unwrap();
        let account = two_folder_account(&e, Provider::Gmail, "Archive");
        let folders = serde_json::json!([
            {"id":"INBOX","name":"Inbox","inbox":true},
            {"id":"Archive","name":"Archive","inbox":false},
            {"id":"Bin","name":"Bin","inbox":false,"role":"Trash"}
        ]);
        e.db.execute(
            "UPDATE cache SET data=? WHERE account=? AND kind='folders'",
            params![serde_json::to_vec(&folders).unwrap(), account.to_string()],
        )
        .unwrap();
        let starred = |id: &str| Summary {
            read: true,
            starred: true,
            ..item(id, "kept", None)
        };
        let mut copies = [("Archive", starred("a1")), ("Bin", starred("t1"))];
        if !trash_last {
            copies.reverse();
        }
        for (folder, mail) in copies {
            e.index_messages(account, folder, &[mail], false).unwrap();
        }
        let book = e
            .conversation_snapshot(&ConversationScope::Mailbox(vec![]))
            .unwrap();
        let members: Vec<_> = book
            .conversations()
            .flat_map(|t| t.members.clone())
            .collect();
        assert_eq!(members.len(), 1);
        assert!(
            copy_in(&members[0], "Archive").starred,
            "trash last: {trash_last}"
        );
        assert!(
            copy_in(&members[0], "Bin").starred,
            "trash last: {trash_last}"
        );
    }
}
#[test]
fn trashing_a_starred_gmail_message_removes_it_under_every_label() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = two_folder_account(&e, Provider::Gmail, "All");
    let starred = Summary {
        read: true,
        starred: true,
        ..item("g1", "binned", None)
    };
    for folder in ["INBOX", "All"] {
        e.index_messages(account, folder, std::slice::from_ref(&starred), false)
            .unwrap();
    }
    e.remember_change(account, "INBOX", "g1", mail_core::Change::Trash)
        .unwrap();
    let focus = e
        .conversation_snapshot(&ConversationScope::Mailbox(vec![]))
        .unwrap();
    assert_eq!(focus.conversations().count(), 0, "no starred copy is left");
}
#[test]
fn trashing_an_imap_copy_leaves_the_copy_in_another_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = two_folder_account(&e, imap_provider(), "Archive");
    // The same UID in both folders, as can happen, and the same Message-ID.
    e.index_messages(account, "INBOX", &[item("7", "copied", None)], false)
        .unwrap();
    e.index_messages(account, "Archive", &[item("7", "copied", None)], false)
        .unwrap();
    e.remember_change(account, "INBOX", "7", mail_core::Change::Trash)
        .unwrap();
    let archived = MessageKey {
        account,
        folder: "Archive".into(),
        id: "7".into(),
    };
    assert!(e.indexed_summary(&archived).unwrap().is_some());
}
#[test]
fn unrelated_mail_can_join_a_private_conversation_and_split_again_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let a = account(&e, "a@example.org");
    let b = account(&e, "b@example.org");
    let one = item("1", "root", None);
    let two = item("2", "follow-up", Some("root"));
    let three = item("1", "receipt", None);
    let key = |a: &Account, s: &Summary| MessageKey {
        account: a.id,
        folder: "INBOX".into(),
        id: s.id.clone(),
    };
    let a1 = key(&a, &one);
    let b1 = key(&b, &three);
    e.index_messages(a.id, "INBOX", &[two.clone(), one.clone()], false)
        .unwrap();
    e.index_messages(b.id, "INBOX", std::slice::from_ref(&three), false)
        .unwrap();
    let book = e.conversations().unwrap();
    let target = book.containing(&a1).unwrap().id;
    let other = book.containing(&b1).unwrap().id;
    assert_ne!(target, other);
    assert_eq!(book.containing(&a1).unwrap().members.len(), 2);
    e.edit_conversation(target, ThreadEdit::Rename("Coast trip".into()))
        .unwrap();
    e.edit_conversation(other, ThreadEdit::MoveMessage(b1.clone(), target))
        .unwrap();
    e.edit_conversation(target, ThreadEdit::File(Pile::ReplyLater, None))
        .unwrap();
    drop(e);
    let mut e = Engine::open_at(dir.path()).unwrap();
    e.index_messages(b.id, "INBOX", std::slice::from_ref(&three), false)
        .unwrap();
    let book = e.conversations().unwrap();
    assert_eq!(
        e.indexed_matches(
            b.id,
            "INBOX",
            &mail_core::MailSearch::parse("coast").unwrap(),
            true
        )
        .unwrap()[0]
            .subject,
        "receipt"
    );
    let t = book.containing(&b1).unwrap();
    assert_eq!(t.title(), "Coast trip");
    assert_eq!(t.members.len(), 3);
    assert_eq!(t.pile, Pile::ReplyLater);
    assert!(t.members.iter().any(|m| m.mail.subject == "receipt"));
    e.edit_conversation(target, ThreadEdit::Split(b1.clone()))
        .unwrap();
    let book = e.conversations().unwrap();
    let split = book.containing(&b1).unwrap();
    assert_ne!(split.id, target);
    assert_eq!(split.title(), "receipt");
    assert_eq!(split.pile, Pile::Inbox);
    e.edit_conversation(split.id, ThreadEdit::MergeInto(target))
        .unwrap();
    e.edit_conversation(target, ThreadEdit::File(Pile::SetAside, None))
        .unwrap();
    assert_eq!(
        e.conversations().unwrap().containing(&b1).unwrap().pile,
        Pile::SetAside
    );
    e.edit_conversation(target, ThreadEdit::File(Pile::Inbox, None))
        .unwrap();
    assert_eq!(
        e.conversations()
            .unwrap()
            .containing(&a1)
            .unwrap()
            .members
            .len(),
        3
    );
    e.index_messages(b.id, "INBOX", &[], true).unwrap();
    let remaining = e.conversations().unwrap();
    assert!(remaining.containing(&b1).is_none());
    assert_eq!(remaining.containing(&a1).unwrap().members.len(), 2);
}
#[test]
fn appointments_survive_restart_and_include_only_overlapping_dates() {
    use mail_core::calendar::*;
    let dir = tempfile::tempdir().unwrap();
    let e = Engine::open_at(dir.path()).unwrap();
    let event = Appointment {
        calendar_id: None,
        id: Uuid::new_v4().to_string(),
        title: "Deadline".into(),
        location: "Studio".into(),
        scheduling: Default::default(),
        meeting: None,
        when: When::from_provider("2026-03-28", "2026-03-31", true).unwrap(),
    };
    e.save_appointment(&event).unwrap();
    drop(e);
    let e = Engine::open_at(dir.path()).unwrap();
    let range = |a: &str, b: &str| DateRange {
        start: a.parse().unwrap(),
        end: b.parse().unwrap(),
    };
    assert_eq!(
        e.local_appointments(range("2026-03-29", "2026-03-30"))
            .unwrap(),
        vec![event.clone()]
    );
    assert!(
        e.local_appointments(range("2026-03-31", "2026-04-01"))
            .unwrap()
            .is_empty()
    );
    e.remove_appointment(&event.id).unwrap();
    assert!(
        e.local_appointments(range("2026-03-28", "2026-03-31"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn old_sender_and_discarded_drafts_ignore_delayed_autosaves() {
    let dir = tempfile::tempdir().unwrap();
    let engine = Engine::open_at(dir.path()).unwrap();
    let first = account(&engine, "first@example.org");
    let second = account(&engine, "second@example.org");
    let id = Uuid::new_v4();
    let original = mail_core::Draft {
        subject: "First version".into(),
        ..Default::default()
    };
    engine.save_draft(first.id, id, &original).unwrap();
    let revised = mail_core::Draft {
        subject: "Revised".into(),
        ..original.clone()
    };
    engine
        .change_draft_sender(first.id, second.id, id, &revised)
        .unwrap();
    engine.update_draft(first.id, id, &original).unwrap();
    assert!(engine.draft(first.id, id).unwrap().is_none());
    assert_eq!(
        engine.draft(second.id, id).unwrap().unwrap().subject,
        revised.subject
    );
    engine.clear_draft(second.id, id).unwrap();
    engine.update_draft(second.id, id, &original).unwrap();
    assert!(engine.draft(second.id, id).unwrap().is_none());
}

#[test]
fn adding_a_newer_message_preserves_the_destination_title_and_future_replies() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let a = account(&e, "alex@example.org");
    let mut original = item("1", "Coastal trip", None);
    original.received_at_ms = Some(100);
    let mut receipt = item("2", "Receipt", None);
    receipt.received_at_ms = Some(200);
    receipt.thread_keys = vec!["native:vendor".into()];
    e.index_messages(a.id, "inbox", &[original, receipt], true)
        .unwrap();
    let key = |id: &str| MessageKey {
        account: a.id,
        folder: "inbox".into(),
        id: id.into(),
    };
    let book = e.conversations().unwrap();
    let target = book.containing(&key("1")).unwrap().id;
    let source = book.containing(&key("2")).unwrap().id;
    e.edit_conversation(source, ThreadEdit::MoveMessage(key("2"), target))
        .unwrap();
    let mut reply = item("3", "Shipping notice", None);
    reply.thread_keys = vec!["native:vendor".into()];
    e.index_messages(a.id, "inbox", &[reply], false).unwrap();
    let book = e.conversations().unwrap();
    let thread = book.containing(&key("3")).unwrap();
    assert_eq!(thread.id, target);
    assert_eq!(thread.title(), "Coastal trip");
    assert_eq!(thread.members.len(), 3);
}

#[test]
fn unread_badge_counts_indexed_mail_in_provider_inboxes_and_excludes_filed_threads() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let a = account(&e, "foo@example.org");
    let b = account(&e, "bar@example.org");
    for (account, folder) in [(a.id, "inbox-provider-id"), (b.id, "INBOX")] {
        let folders = serde_json::json!([{"id":folder,"name":"Inbox","inbox":true},{"id":"Other","name":"Other","inbox":false}]);
        e.db.execute(
            "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'folders','','',?)",
            params![account.to_string(), serde_json::to_vec(&folders).unwrap()],
        )
        .unwrap();
        e.index_messages(
            account,
            folder,
            &[
                item("1", "unread", None),
                Summary {
                    read: true,
                    ..item("2", "read", None)
                },
            ],
            false,
        )
        .unwrap();
        e.index_messages(account, "Other", &[item("3", "not inbox", None)], false)
            .unwrap();
    }
    assert_eq!(e.unread_inbox_count().unwrap(), 2);
    let key = MessageKey {
        account: b.id,
        folder: "INBOX".into(),
        id: "1".into(),
    };
    assert_eq!(e.indexed_summary(&key).unwrap().unwrap().subject, "unread");
    let thread = e.conversations().unwrap().containing(&key).unwrap().id;
    e.edit_conversation(thread, ThreadEdit::File(Pile::SetAside, None))
        .unwrap();
    assert_eq!(e.unread_inbox_count().unwrap(), 1);
    e.db.execute_batch("DROP INDEX unread_by_mailbox; PRAGMA user_version=2;")
        .unwrap();
    drop(e);
    assert_eq!(
        Engine::open_at(dir.path())
            .unwrap()
            .unread_inbox_count()
            .unwrap(),
        1
    );
}

#[test]
fn discovery_counts_upgrade_an_active_queue_without_recounting_duplicate_messages() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::open_at(dir.path()).unwrap();
    let owner = account(&engine, "sync@example.org").id;
    let folder = mail_core::Folder {
        id: "INBOX".into(),
        name: "Inbox".into(),
        inbox: true,
        role: mail_core::FolderRole::Inbox,
    };
    engine
        .discover_history(owner, std::slice::from_ref(&folder))
        .unwrap();
    let messages = [
        item("1", "a@example.org", None),
        item("2", "b@example.org", None),
    ];
    engine
        .index_messages(owner, &folder.id, &messages, true)
        .unwrap();
    engine
        .catch_up_folder(owner, &folder.id, &messages)
        .unwrap();
    engine
        .db
        .execute_batch(
            "DROP TRIGGER history_body_queued; DROP TRIGGER history_body_removed;
        DROP TABLE history_progress; PRAGMA user_version=3;",
        )
        .unwrap();
    drop(engine);

    let mut engine = Engine::open_at(dir.path()).unwrap();
    let progress = engine.history_progress().unwrap();
    assert_eq!(
        (
            progress.saved,
            progress.pending,
            progress.folders_checked,
            progress.folders
        ),
        (0, 2, 0, 1)
    );
    assert!(
        !engine
            .catch_up_folder(owner, &folder.id, &messages)
            .unwrap()
    );
    assert!(engine.next_history_job().unwrap().unwrap().is_discovery());
    engine.discover_history(owner, &[]).unwrap();
    assert_eq!(engine.history_progress().unwrap().total(), 0);
}
#[test]
fn a_folder_shows_its_saved_messages_newest_first_before_the_provider_answers() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = account(&e, "demo@example.org").id;
    assert!(e.saved_page(account, "Archive", "").unwrap().is_none());
    // History downloads index folders the user never opened, without a saved provider listing.
    let dated = |id: &str, at: i64| Summary {
        received_at_ms: Some(at),
        ..item(id, id, None)
    };
    e.index_messages(
        account,
        "Archive",
        &[dated("old", 1), dated("new", 2)],
        false,
    )
    .unwrap();
    let page = e.saved_page(account, "Archive", "").unwrap().unwrap();
    let ids: Vec<_> = page.messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["new", "old"]);
    assert!(e.saved_page(account, "INBOX", "").unwrap().is_none());
}
#[test]
fn the_store_uses_write_ahead_logging_so_history_downloads_never_block_reads() {
    let dir = tempfile::tempdir().unwrap();
    Engine::open_at(dir.path()).unwrap();
    let e = Engine::open_at(dir.path()).unwrap();
    let mode: String =
        e.db.pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
    assert_eq!(mode, "wal");
}
fn imported_inbox(e: &mut Engine, account: Uuid, done: bool) {
    let folder = mail_core::Folder {
        id: "INBOX".into(),
        name: "Inbox".into(),
        inbox: true,
        role: mail_core::FolderRole::Inbox,
    };
    e.discover_history(account, &[folder]).unwrap();
    e.db.execute("UPDATE history_folders SET anchor='head',done=?", [done])
        .unwrap();
    let items: Vec<_> = (0..45)
        .map(|n| Summary {
            received_at_ms: Some(n),
            ..item(&n.to_string(), &n.to_string(), None)
        })
        .collect();
    e.index_messages(account, "INBOX", &items, false).unwrap();
}
#[test]
fn an_account_counts_as_indexed_once_every_folder_was_scanned_and_stays_so_while_rechecked() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let owner = account(&e, "demo@example.org").id;
    assert!(e.indexed_accounts().unwrap().is_empty());
    let folder = |id: &str| mail_core::Folder {
        id: id.into(),
        name: id.into(),
        inbox: id == "INBOX",
        role: Default::default(),
    };
    e.discover_history(owner, &[folder("INBOX"), folder("Empty")])
        .unwrap();
    let scan = |e: &Engine, next: Option<&str>, head: Option<&str>| {
        let job = e.next_history_job().unwrap().unwrap();
        e.finish_scan_page(&job, next, head).unwrap();
        e.indexed_accounts().unwrap().contains(&owner)
    };
    // The inbox takes two pages; the other folder is empty.
    assert!(!scan(&e, Some("page-2"), Some("head")));
    while !scan(&e, None, None) {
        assert!(e.next_history_job().unwrap().is_some());
    }
    assert!(e.next_history_job().unwrap().is_none());
    e.catch_up_on_open().unwrap();
    assert!(e.next_history_job().unwrap().is_some());
    assert!(e.indexed_accounts().unwrap().contains(&owner));
    e.discover_history(owner, &[folder("INBOX"), folder("Empty"), folder("New")])
        .unwrap();
    assert!(e.indexed_accounts().unwrap().is_empty());
}
#[test]
fn upgrading_should_keep_already_imported_accounts_indexed() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let imported = account(&e, "demo@example.org").id;
    imported_inbox(&mut e, imported, false);
    e.db.execute_batch("ALTER TABLE history_folders DROP COLUMN scanned; PRAGMA user_version=8;")
        .unwrap();
    let unfinished = account(&e, "new@example.org").id;
    e.db.execute(
        "INSERT INTO history_folders(account,folder,cursor) VALUES(?,'INBOX','page-2')",
        [unfinished.to_string()],
    )
    .unwrap();
    drop(e);
    let e = Engine::open_at(dir.path()).unwrap();
    assert_eq!(e.indexed_accounts().unwrap(), [imported].into());
}
#[test]
fn a_version_9_store_without_scan_records_should_be_repaired_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let imported = account(&e, "demo@example.org").id;
    imported_inbox(&mut e, imported, false);
    // Builds made while version 9 was still changing left stores like this.
    e.db.execute_batch(
        "ALTER TABLE history_folders DROP COLUMN scanned;
        DROP INDEX thread_messages_by_remote; PRAGMA user_version=9;",
    )
    .unwrap();
    drop(e);
    let e = Engine::open_at(dir.path()).unwrap();
    assert_eq!(e.indexed_accounts().unwrap(), [imported].into());
    let indexed: bool =
        e.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='thread_messages_by_remote')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(indexed);
}
#[test]
fn an_imported_folder_should_page_older_mail_from_its_local_index() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = account(&e, "demo@example.org").id;
    imported_inbox(&mut e, account, true);
    let page = e
        .messages(account, "INBOX", "", Some("offline-search:40"))
        .unwrap();
    let ids: Vec<_> = page.value.messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["4", "3", "2", "1", "0"]);
    assert_eq!(page.warning, None);
}
#[test]
fn a_folder_whose_scan_is_catching_up_should_mark_local_pages_as_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = account(&e, "demo@example.org").id;
    imported_inbox(&mut e, account, false);
    let page = e
        .messages(account, "INBOX", "", Some("offline-search:40"))
        .unwrap();
    assert!(page.warning.is_some());
}
#[test]
fn a_special_folder_resolved_once_should_be_known_without_the_provider() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = account(&e, "demo@example.org").id;
    let role = mail_core::SpecialFolder::Sent;
    assert_eq!(e.saved_special_folder(account, role).unwrap(), None);
    let key = crate::cache::Key {
        kind: "special",
        folder: "",
        resource: role.exchange_name(),
    };
    e.cache_store(&account.to_string(), &key, &"Sent Messages")
        .unwrap();
    assert_eq!(
        e.saved_special_folder(account, role).unwrap().as_deref(),
        Some("Sent Messages")
    );
}

#[test]
fn a_linked_message_should_follow_a_move_only_within_the_original_account() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let first = account(&e, "demo@example.org").id;
    let second = account(&e, "other@example.org").id;
    let link = MessageLink {
        key: MessageKey {
            account: first,
            folder: "Inbox".into(),
            id: "1".into(),
        },
        internet_id: Some("message@example.org".into()),
    };
    e.index_messages(first, "Inbox", &[item("1", "different", None)], false)
        .unwrap();
    e.index_messages(
        second,
        "Inbox",
        &[item("1", "message@example.org", None)],
        false,
    )
    .unwrap();
    assert!(e.linked_message(&link).unwrap().is_none());
    e.index_messages(
        first,
        "Archive",
        &[item("9", "message@example.org", None)],
        false,
    )
    .unwrap();
    let member = e.linked_message(&link).unwrap().unwrap();
    assert_eq!(member.key.account, first);
    assert_eq!(member.key.folder, "Archive");
    assert_eq!(member.key.id, "9");
}
fn imap_provider() -> Provider {
    let endpoint = mail_core::Endpoint {
        host: "imap.example.org".into(),
        port: 993,
        starttls: false,
        bridge_certificate: None,
    };
    Provider::Imap {
        incoming: endpoint.clone(),
        outgoing: endpoint,
        username: "copies".into(),
        smtp_username: "copies".into(),
    }
}
/// Finishes every queued folder scan, finding nothing new.
fn finish_scans(e: &Engine) {
    while let Some(job) = e.next_history_job().unwrap().filter(|j| j.is_discovery()) {
        e.finish_scan_page(&job, None, None).unwrap();
    }
}
fn scanned_folders(e: &mut Engine, account: Uuid, other: &str) {
    let folders = ["INBOX", other].map(|id| mail_core::Folder {
        id: id.into(),
        name: id.into(),
        inbox: id == "INBOX",
        role: Default::default(),
    });
    e.discover_history(account, &folders).unwrap();
    finish_scans(e);
}
#[test]
fn moving_a_message_focus_keeps_should_rescan_its_destination_before_the_account_is_indexed() {
    for (starred, aside, change) in [
        (true, false, mail_core::Change::Archive),
        (true, false, mail_core::Change::Move("Archive")),
        (false, true, mail_core::Change::Archive),
        (false, false, mail_core::Change::Archive),
        (true, false, mail_core::Change::Trash),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Engine::open_at(dir.path()).unwrap();
        let account = two_folder_account(&e, imap_provider(), "Archive");
        scanned_folders(&mut e, account, "Archive");
        let mail = Summary {
            starred,
            ..item("7", "kept", None)
        };
        e.index_messages(account, "INBOX", std::slice::from_ref(&mail), false)
            .unwrap();
        if aside {
            e.db.execute("UPDATE threads SET pile='aside'", []).unwrap();
        }
        let trash = matches!(change, mail_core::Change::Trash);
        e.remember_change(account, "INBOX", "7", change).unwrap();
        let rescans = (starred || aside) && !trash;
        assert_eq!(
            e.indexed_accounts().unwrap().contains(&account),
            !rescans,
            "starred {starred}, aside {aside}, trash {trash}"
        );
        let job = e.next_history_job().unwrap();
        assert_eq!(job.map(|j| j.folder), rescans.then(|| "Archive".into()));
        finish_scans(&e);
        assert!(e.indexed_accounts().unwrap().contains(&account));
    }
}
#[test]
fn a_move_during_a_scan_of_its_destination_should_scan_that_folder_once_more() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = two_folder_account(&e, imap_provider(), "Archive");
    scanned_folders(&mut e, account, "Archive");
    e.db.execute(
        "UPDATE history_folders SET done=0 WHERE folder='Archive'",
        [],
    )
    .unwrap();
    let underway = e.next_history_job().unwrap().unwrap();
    let mail = Summary {
        starred: true,
        ..item("7", "kept", None)
    };
    e.index_messages(account, "INBOX", &[mail], false).unwrap();
    e.remember_change(account, "INBOX", "7", mail_core::Change::Archive)
        .unwrap();
    // The page was read before the move.
    e.finish_scan_page(&underway, None, None).unwrap();
    assert!(!e.indexed_accounts().unwrap().contains(&account));
    finish_scans(&e);
    assert!(e.indexed_accounts().unwrap().contains(&account));
}
#[test]
fn archiving_a_starred_gmail_message_should_keep_it_indexed_under_all_mail_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = two_folder_account(&e, Provider::Gmail, "All mail");
    scanned_folders(&mut e, account, "All mail");
    let folders = [("INBOX", true), ("All mail", false)].map(|(id, inbox)| mail_core::Folder {
        id: id.into(),
        name: id.into(),
        inbox,
        role: mail_core::FolderRole::AllMail,
    });
    e.db.execute(
        "UPDATE cache SET data=? WHERE kind='folders'",
        [serde_json::to_vec(&folders).unwrap()],
    )
    .unwrap();
    let mail = Summary {
        read: true,
        starred: true,
        ..item("g1", "kept", None)
    };
    e.index_messages(account, "INBOX", &[mail], false).unwrap();
    e.remember_change(account, "INBOX", "g1", mail_core::Change::Archive)
        .unwrap();
    let book = e
        .conversation_snapshot(&ConversationScope::Mailbox(vec![]))
        .unwrap();
    let keys: Vec<_> = book
        .conversations()
        .flat_map(|t| &t.members)
        .flat_map(|m| m.copies())
        .map(|(key, _)| key.folder.clone())
        .collect();
    assert_eq!(keys, ["All mail"]);
    assert!(e.indexed_accounts().unwrap().contains(&account));
}
#[test]
fn moving_a_message_focus_keeps_into_a_folder_just_created_should_scan_that_folder() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = two_folder_account(&e, imap_provider(), "Archive");
    scanned_folders(&mut e, account, "Archive");
    let mail = Summary {
        starred: true,
        ..item("7", "kept", None)
    };
    e.index_messages(account, "INBOX", &[mail], false).unwrap();
    e.remember_change(account, "INBOX", "7", mail_core::Change::Move("Projects"))
        .unwrap();
    assert!(!e.indexed_accounts().unwrap().contains(&account));
    let job = e.next_history_job().unwrap().unwrap();
    assert_eq!(job.folder, "Projects");
    finish_scans(&e);
    assert!(e.indexed_accounts().unwrap().contains(&account));
}
#[test]
fn moving_unread_mail_into_an_inbox_should_keep_it_findable_however_old_it_is() {
    for (provider, read) in [
        (imap_provider(), false),
        (imap_provider(), true),
        (Provider::Gmail, false),
    ] {
        let gmail = matches!(provider, Provider::Gmail);
        let dir = tempfile::tempdir().unwrap();
        let mut e = Engine::open_at(dir.path()).unwrap();
        let account = two_folder_account(&e, provider, "Archive");
        scanned_folders(&mut e, account, "Archive");
        let mail = Summary {
            read,
            ..item("7", "old", None)
        };
        e.index_messages(account, "Archive", &[mail], false)
            .unwrap();
        e.remember_change(account, "Archive", "7", mail_core::Change::Move("INBOX"))
            .unwrap();
        if gmail {
            assert_eq!(e.unread_inbox_count().unwrap(), 1);
            assert!(e.next_history_job().unwrap().is_none());
        } else {
            assert_eq!(e.indexed_accounts().unwrap().contains(&account), read);
            let job = e.next_history_job().unwrap();
            assert_eq!(job.map(|j| j.folder), (!read).then(|| "INBOX".into()));
        }
    }
}
