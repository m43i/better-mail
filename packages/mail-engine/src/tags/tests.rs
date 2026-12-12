use super::*;
use crate::threads::{MessageKey, ThreadEdit};
use mail_core::{
    Account, Provider, Summary,
    calendar::{Appointment, When},
};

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

fn mail(id: &str, mid: &str) -> Summary {
    Summary {
        id: id.into(),
        internet_id: Some(mid.into()),
        subject: mid.into(),
        ..Default::default()
    }
}

#[test]
fn tags_persist_with_names_colors_and_assignments_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let a = account(&e, "a@example.org");
    e.index_messages(a.id, "INBOX", &[mail("1", "root")], false)
        .unwrap();
    let key = MessageKey {
        account: a.id,
        folder: "INBOX".into(),
        id: "1".into(),
    };
    let thread = e.conversations().unwrap().containing(&key).unwrap().id;
    let work = e
        .save_tag(None, "  Client   work ", TagColor::Purple)
        .unwrap();
    assert_eq!(work.name, "Client work");
    let travel = e.save_tag(None, "Travel", TagColor::Orange).unwrap();
    let conversation = TagTarget::Conversation(thread);
    let meeting = TagTarget::appointment(Some(a.id), "provider-event");
    e.set_tag(&conversation, work.id, true).unwrap();
    e.set_tag(&conversation, travel.id, true).unwrap();
    e.set_tag(&conversation, travel.id, true).unwrap();
    e.set_tag(&meeting, work.id, true).unwrap();
    e.set_tag(&conversation, travel.id, false).unwrap();
    drop(e);

    let mut e = Engine::open_at(dir.path()).unwrap();
    let book = e.tag_book().unwrap();
    assert_eq!(
        book.tags()
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["Client work", "Travel"]
    );
    assert_eq!(book.get(travel.id).unwrap().color, TagColor::Orange);
    assert_eq!(book.on(&conversation), [&work]);
    assert!(book.has(&meeting, work.id));
    assert_eq!(book.conversations(work.id).collect::<Vec<_>>(), [thread]);
    assert_eq!(book.count(work.id), 2);

    let renamed = e
        .save_tag(Some(work.id), "Clients", TagColor::Teal)
        .unwrap();
    assert_eq!(renamed.id, work.id);
    e.delete_tag(travel.id).unwrap();
    let book = e.tag_book().unwrap();
    assert_eq!(book.tags(), std::slice::from_ref(&renamed));
    assert!(book.has(&conversation, work.id));
    // A removed account takes its appointment tags with it.
    e.db.execute("DELETE FROM accounts WHERE id=?", [a.id.to_string()])
        .unwrap();
    assert!(!e.tag_book().unwrap().has(&meeting, work.id));
}

#[test]
fn tag_names_are_required_short_and_unique_ignoring_case() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let personal = e.save_tag(None, "Personal", TagColor::Green).unwrap();
    assert!(e.save_tag(None, "   ", TagColor::Red).is_err());
    assert!(e.save_tag(None, "personal", TagColor::Red).is_err());
    assert!(
        e.save_tag(None, &"x".repeat(NAME_LIMIT + 1), TagColor::Red)
            .is_err()
    );
    assert!(
        e.save_tag(Some(personal.id), "PERSONAL", TagColor::Red)
            .is_ok()
    );
    assert!(
        e.save_tag(Some(Uuid::new_v4()), "Ghost", TagColor::Red)
            .is_err()
    );
    assert!(
        e.set_tag(&TagTarget::appointment(None, "x"), Uuid::new_v4(), true)
            .is_err()
    );
    assert!(
        e.set_tag(&TagTarget::Conversation(Uuid::new_v4()), personal.id, true)
            .is_err()
    );
    assert_eq!(TagColor::from_key("ultraviolet"), TagColor::Gray);
    for color in TagColor::ALL {
        assert_eq!(TagColor::from_key(color.key()), color);
    }
}

#[test]
fn local_series_share_tags_and_deleting_the_appointment_clears_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let tag = e.save_tag(None, "Focus", TagColor::Blue).unwrap();
    let id = Uuid::new_v4().to_string();
    let start = chrono::Utc::now();
    e.save_appointment(&Appointment {
        calendar_id: None,
        id: id.clone(),
        title: "Deep work".into(),
        location: String::new(),
        scheduling: Default::default(),
        meeting: None,
        when: When::Timed {
            start,
            end: start + chrono::Duration::hours(1),
        },
    })
    .unwrap();
    e.set_tag(
        &TagTarget::appointment(None, &format!("{id}/2026-12-10")),
        tag.id,
        true,
    )
    .unwrap();
    let book = e.tag_book().unwrap();
    assert!(book.has(&TagTarget::appointment(None, &id), tag.id));
    assert!(book.has(
        &TagTarget::Appointment {
            source: None,
            id: format!("{id}/2026-12-17")
        },
        tag.id
    ));
    e.remove_appointment(&id).unwrap();
    assert_eq!(e.tag_book().unwrap().count(tag.id), 0);
}

#[test]
fn merging_conversations_keeps_the_tags_of_both() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let a = account(&e, "a@example.org");
    e.index_messages(a.id, "INBOX", &[mail("1", "one"), mail("2", "two")], false)
        .unwrap();
    let key = |id: &str| MessageKey {
        account: a.id,
        folder: "INBOX".into(),
        id: id.into(),
    };
    let book = e.conversations().unwrap();
    let (one, two) = (
        book.containing(&key("1")).unwrap().id,
        book.containing(&key("2")).unwrap().id,
    );
    let red = e.save_tag(None, "Urgent", TagColor::Red).unwrap();
    let blue = e.save_tag(None, "Later", TagColor::Blue).unwrap();
    e.set_tag(&TagTarget::Conversation(one), red.id, true)
        .unwrap();
    e.set_tag(&TagTarget::Conversation(two), blue.id, true)
        .unwrap();
    e.edit_conversation(two, ThreadEdit::MergeInto(one))
        .unwrap();
    let tags = e.tag_book().unwrap();
    assert_eq!(tags.on(&TagTarget::Conversation(one)), [&blue, &red]);
    assert!(tags.on(&TagTarget::Conversation(two)).is_empty());

    // Moving the only message of a conversation carries its tags as well.
    e.index_messages(a.id, "INBOX", &[mail("3", "three")], false)
        .unwrap();
    let three = e.conversations().unwrap().containing(&key("3")).unwrap().id;
    let green = e.save_tag(None, "Receipts", TagColor::Green).unwrap();
    e.set_tag(&TagTarget::Conversation(three), green.id, true)
        .unwrap();
    e.edit_conversation(three, ThreadEdit::MoveMessage(key("3"), one))
        .unwrap();
    assert!(
        e.tag_book()
            .unwrap()
            .has(&TagTarget::Conversation(one), green.id)
    );
}
