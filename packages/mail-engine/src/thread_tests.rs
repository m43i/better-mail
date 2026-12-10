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
    e.edit_conversation(target, ThreadEdit::File(Pile::ReplyLater))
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
    e.edit_conversation(target, ThreadEdit::File(Pile::SetAside))
        .unwrap();
    assert_eq!(
        e.conversations().unwrap().containing(&b1).unwrap().pile,
        Pile::SetAside
    );
    e.edit_conversation(target, ThreadEdit::File(Pile::Inbox))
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
        id: Uuid::new_v4().to_string(),
        title: "Deadline".into(),
        location: "Studio".into(),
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
