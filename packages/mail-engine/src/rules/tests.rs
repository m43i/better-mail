use super::*;
use crate::threads::{MessageKey, Pile, ThreadEdit};
use mail_core::Summary;
use mail_core::{Account, Provider};
fn add(e: &Engine, address: &str) -> Account {
    let a = Account::new(address, Provider::Gmail).unwrap();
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
fn mail(id: &str, from: &str, subject: &str) -> Summary {
    Summary {
        id: id.into(),
        internet_id: Some(format!("{id}@example")),
        from: from.into(),
        subject: subject.into(),
        ..Default::default()
    }
}
fn key(account: Uuid, folder: &str, id: &str) -> MessageKey {
    MessageKey {
        account,
        folder: folder.into(),
        id: id.into(),
    }
}
#[test]
fn rules_scope_and_precedence_survive_restart_and_respect_manual_filing() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let team = add(&e, "team@example.org").id;
    let personal = add(&e, "personal@example.org").id;
    let first = FilingRule {
        sender: "@STUDIO.EXAMPLE".into(),
        subject: "proof".into(),
        account: Some(team),
        destination: Destination::ReplyLater,
        ..Default::default()
    };
    let second = FilingRule {
        sender: "ed@studio.example".into(),
        ..Default::default()
    };
    e.save_filing_rule(&first).unwrap();
    e.save_filing_rule(&second).unwrap();
    let proof = mail("a", "Editor <ed@studio.example>", "June PROOF");
    let other = mail("b", "Editor <ed@studio.example>", "Agenda");
    let wrong_sender = mail("c", "ed@studio.example <ed@other.example>", "Proof");
    let spoof = mail("d", "ed@studio.example.net", "Proof");
    let raw = &[proof.clone(), other, wrong_sender, spoof];
    e.index_messages(team, "INBOX", raw, true).unwrap();
    e.index_messages(personal, "INBOX", std::slice::from_ref(&proof), true)
        .unwrap();
    let book = e.conversations().unwrap();
    let current = book.containing(&key(team, "INBOX", "a")).unwrap();
    assert_eq!(current.pile, Pile::ReplyLater);
    assert_eq!(
        book.containing(&key(team, "INBOX", "b")).unwrap().pile,
        Pile::SetAside
    );
    assert_eq!(
        book.containing(&key(team, "INBOX", "c")).unwrap().pile,
        Pile::Inbox
    );
    assert_eq!(
        book.containing(&key(team, "INBOX", "d")).unwrap().pile,
        Pile::Inbox
    );
    assert_eq!(
        book.containing(&key(personal, "INBOX", "a")).unwrap().pile,
        Pile::SetAside
    );
    e.edit_conversation(current.id, ThreadEdit::File(Pile::Inbox, None))
        .unwrap();
    drop(e);
    let mut e = Engine::open_at(dir.path()).unwrap();
    assert_eq!(e.filing_rules().unwrap()[0].sender, "studio.example");
    e.index_messages(team, "INBOX", raw, true).unwrap();
    let mut followup = mail("e", "ed@studio.example", "Re: June proof");
    followup.thread_keys.push("mid:a@example".into());
    e.index_messages(team, "INBOX", &[followup], false).unwrap();
    let book = e.conversations().unwrap();
    assert_eq!(
        book.containing(&key(team, "INBOX", "e")).unwrap().id,
        current.id
    );
    assert_eq!(
        book.containing(&key(team, "INBOX", "e")).unwrap().pile,
        Pile::Inbox
    );
}
#[test]
fn opaque_inbox_ids_are_resolved_without_filing_other_folders_or_preexisting_mail() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = add(&e, "test@example.org").id;
    let folders = [Folder {
        role: Default::default(),
        id: "opaque".into(),
        name: "Posteingang".into(),
        inbox: true,
    }];
    e.db.execute(
        "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'folders','','',?)",
        params![account.to_string(), serde_json::to_vec(&folders).unwrap()],
    )
    .unwrap();
    let before = mail("old", "desk@example.org", "Notes");
    e.index_messages(account, "opaque", std::slice::from_ref(&before), true)
        .unwrap();
    let mut r = FilingRule {
        subject: "notes".into(),
        ..Default::default()
    };
    e.save_filing_rule(&r).unwrap();
    let new = mail("new", "a@example.org", "Another set of notes");
    e.index_messages(account, "archive", std::slice::from_ref(&new), false)
        .unwrap();
    e.index_messages(account, "opaque", &[before, new], true)
        .unwrap();
    let book = e.conversations().unwrap();
    assert_eq!(
        book.containing(&key(account, "opaque", "old"))
            .unwrap()
            .pile,
        Pile::Inbox
    );
    assert_eq!(
        book.containing(&key(account, "opaque", "new"))
            .unwrap()
            .pile,
        Pile::SetAside
    );
    r.enabled = false;
    e.save_filing_rule(&r).unwrap();
    e.index_messages(
        account,
        "opaque",
        &[mail("last", "b@example.org", "Notes")],
        false,
    )
    .unwrap();
    assert_eq!(
        e.conversations()
            .unwrap()
            .containing(&key(account, "opaque", "last"))
            .unwrap()
            .pile,
        Pile::Inbox
    );
    assert!(e.save_filing_rule(&FilingRule::default()).is_err());
    e.remove_filing_rule(r.id).unwrap();
    assert!(e.filing_rules().unwrap().is_empty());
}

#[test]
fn compound_conditions_match_addresses_partial_text_and_negation() {
    use Comparison::*;
    use Field::*;
    let mut m = mail("a", "Sales <team@studio.example>", "März invoice");
    m.to = "Sales <billing@example.org>, Operations <ops@example.net>".into();
    let mut excluded = Condition::new(Subject, Contains, "reminder");
    excluded.negated = true;
    let groups = vec![
        vec![
            Condition::new(SenderDomain, EndsWith, ".EXAMPLE"),
            Condition::new(Subject, StartsWith, "MÄRZ"),
            Condition::new(Recipient, Equals, "OPS@example.net"),
            excluded,
        ],
        vec![Condition::new(Body, Contains, "approved")],
    ];
    assert_eq!(conditions::evaluate(&groups, &m, None), Some(true));
    m.subject.push_str(" REMINDER");
    assert_eq!(conditions::evaluate(&groups, &m, None), None);
    assert_eq!(
        conditions::evaluate(&groups, &m, Some("Approved today")),
        Some(true)
    );
    assert_eq!(conditions::evaluate(&groups, &m, Some("")), Some(false));
}

#[test]
fn pending_body_rules_preserve_priority_and_attach_tags_only_once() {
    use crate::tags::{TagColor, TagTarget};
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = add(&e, "pending@example.org").id;
    let teal = e.save_tag(None, "Expenses", TagColor::Teal).unwrap().id;
    let blue = e.save_tag(None, "Travel", TagColor::Blue).unwrap().id;
    let mut excluded = Condition::new(Field::Body, Comparison::Contains, "draft");
    excluded.negated = true;
    let first = FilingRule {
        groups: vec![vec![
            Condition::new(Field::Subject, Comparison::StartsWith, "Ticket"),
            excluded,
        ]],
        tag_only: true,
        tags: vec![teal, blue],
        ..Default::default()
    };
    e.save_filing_rule(&first).unwrap();
    e.save_filing_rule(&FilingRule {
        subject: "ticket".into(),
        destination: Destination::SetAside,
        ..Default::default()
    })
    .unwrap();
    let items = [
        mail("final", "billing@example.org", "Ticket 1"),
        mail("draft", "billing@example.org", "Ticket 2"),
    ];
    e.index_messages(account, "INBOX", &items, true).unwrap();
    let book = e.conversations().unwrap();
    let target =
        TagTarget::Conversation(book.containing(&key(account, "INBOX", "final")).unwrap().id);
    assert!(e.tag_book().unwrap().on(&target).is_empty());
    assert_eq!(
        book.containing(&key(account, "INBOX", "draft"))
            .unwrap()
            .pile,
        Pile::Inbox
    );
    drop(e);
    let mut e = Engine::open_at(dir.path()).unwrap();
    assert_eq!(e.filing_rules().unwrap()[0].groups, first.groups);
    for (m, body) in items.iter().zip(["final version", "working DRAFT"]) {
        let data = serde_json::to_vec(&mail_core::Letter {
            body: body.into(),
            ..Default::default()
        })
        .unwrap();
        e.db.execute(
            "INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'letter','INBOX',?,?)",
            params![account.to_string(), m.id, data],
        )
        .unwrap();
    }
    e.index_messages(account, "INBOX", &items, true).unwrap();
    let book = e.conversations().unwrap();
    assert_eq!(
        book.containing(&key(account, "INBOX", "final"))
            .unwrap()
            .pile,
        Pile::Inbox
    );
    assert_eq!(
        book.containing(&key(account, "INBOX", "draft"))
            .unwrap()
            .pile,
        Pile::SetAside
    );
    let tags = e.tag_book().unwrap();
    assert!(tags.has(&target, teal) && tags.has(&target, blue));
    e.set_tag(&target, teal, false).unwrap();
    e.index_messages(account, "INBOX", &items, true).unwrap();
    assert!(!e.tag_book().unwrap().has(&target, teal));
    assert!(
        e.save_filing_rule(&FilingRule {
            tags: vec![Uuid::new_v4()],
            ..first.clone()
        })
        .is_err()
    );
    assert_eq!(e.filing_rules().unwrap()[0].tags.len(), 2);
    e.delete_tag(blue).unwrap();
    assert_eq!(e.filing_rules().unwrap()[0].tags, vec![teal]);
}
