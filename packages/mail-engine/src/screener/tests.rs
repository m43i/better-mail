use super::*;
use crate::rules::{Destination, FilingRule};
use crate::threads::{MessageKey, ThreadEdit};
use mail_core::{Account, Provider};

const OPTED_IN: i64 = 1_800_000_000_000;

fn add(e: &Engine, address: &str) -> Uuid {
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
    a.id
}
fn mail(id: &str, from: &str, at: i64) -> Summary {
    Summary {
        id: id.into(),
        internet_id: Some(format!("{id}@example")),
        from: from.into(),
        subject: format!("Subject {id}"),
        received_at_ms: Some(at),
        ..Default::default()
    }
}
fn pile(e: &Engine, account: Uuid, id: &str) -> Pile {
    e.conversations()
        .unwrap()
        .containing(&MessageKey {
            account,
            folder: "INBOX".into(),
            id: id.into(),
        })
        .unwrap()
        .pile
}

#[test]
fn only_opted_in_accounts_screen_unfamiliar_senders_of_new_mail() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let work = add(&e, "me@work.example");
    let home = add(&e, "me@home.example");
    let before = OPTED_IN - 1_000;
    let after = OPTED_IN + 1_000;
    e.index_messages(
        work,
        "INBOX",
        &[mail("known", "Avery <avery@example.org>", before)],
        false,
    )
    .unwrap();
    e.set_screening_since(work, true, OPTED_IN).unwrap();
    assert_eq!(e.screened_accounts().unwrap(), vec![work]);
    e.save_contact(
        None,
        "Lea",
        mail_core::ContactCard {
            emails: vec![
                mail_core::CardField::new("work", "office@example.org"),
                mail_core::CardField::new("home", "LEA@example.org"),
            ],
            ..Default::default()
        },
    )
    .unwrap();
    let batch = [
        mail("old", "Old <old@news.example>", before),
        mail("avery", "Avery <avery@example.org>", after),
        mail("lea", "lea@example.org", after),
        mail("self", "me@home.example", after),
        mail("new", "Deals <deals@shop.example>", after),
        mail("again", "Deals <deals@shop.example>", after + 1),
        mail("undated", "Who <who@unknown.example>", 0),
    ];
    let mut undated = batch[6].clone();
    undated.received_at_ms = None;
    undated.date = String::new();
    let mut batch = batch.to_vec();
    batch[6] = undated;
    e.index_messages(work, "INBOX", &batch, false).unwrap();
    for id in ["known", "old", "avery", "lea", "self", "undated"] {
        assert_eq!(pile(&e, work, id), Pile::Inbox, "{id}");
    }
    assert_eq!(pile(&e, work, "new"), Pile::Screener);
    assert_eq!(pile(&e, work, "again"), Pile::Screener);
    // Other folders and accounts that did not opt in are unaffected.
    e.index_messages(
        work,
        "Archive",
        &[mail("arch", "x@new.example", after)],
        false,
    )
    .unwrap();
    e.index_messages(
        home,
        "INBOX",
        &[mail("h", "Deals <deals@shop.example>", after)],
        false,
    )
    .unwrap();
    assert_eq!(pile(&e, home, "h"), Pile::Inbox);
    let routed = e.routed_messages(work, "INBOX").unwrap();
    assert_eq!(routed.len(), 2);
    assert!(routed.contains("new") && routed.contains("again"));

    // A reply in a screened conversation waits with it; a reply in an inbox thread stays there.
    let mut reply = mail("reply", "Deals <deals@shop.example>", after + 2);
    reply.thread_keys.push("mid:new@example".into());
    let mut answer = mail("answer", "Stranger <stranger@example.net>", after + 2);
    answer.thread_keys.push("mid:avery@example".into());
    e.index_messages(work, "INBOX", &[reply, answer], false)
        .unwrap();
    assert_eq!(pile(&e, work, "reply"), Pile::Screener);
    assert_eq!(pile(&e, work, "answer"), Pile::Inbox);

    // Opting out releases everything waiting for that account; nothing is lost.
    e.set_screening(work, false).unwrap();
    assert_eq!(pile(&e, work, "new"), Pile::Inbox);
    assert!(e.screened_accounts().unwrap().is_empty());
    assert_eq!(e.conversations().unwrap().conversations().count(), 10);
}

#[test]
fn similar_addresses_and_display_names_do_not_bypass_the_screener() {
    let dir = tempfile::tempdir().unwrap();
    let mut engine = Engine::open_at(dir.path()).unwrap();
    let account = add(&engine, "me@example.org");
    let known = mail(
        "known",
        "\"alias@example.org\" <avery@example.org>",
        OPTED_IN - 1_000,
    );
    engine
        .index_messages(account, "INBOX", &[known], false)
        .unwrap();
    engine.set_screening_since(account, true, OPTED_IN).unwrap();
    for (id, sender) in [
        ("suffix", "very@example.org"),
        ("name", "alias@example.org"),
    ] {
        engine
            .index_messages(
                account,
                "INBOX",
                &[mail(id, sender, OPTED_IN + 1_000)],
                false,
            )
            .unwrap();
        assert_eq!(pile(&engine, account, id), Pile::Screener);
    }
}

#[test]
fn sender_decisions_move_existing_mail_route_future_mail_and_survive_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let work = add(&e, "me@work.example");
    let home = add(&e, "me@home.example");
    e.set_screening_since(work, true, OPTED_IN).unwrap();
    let t = OPTED_IN + 10;
    e.index_messages(
        work,
        "INBOX",
        &[
            mail("n1", "News <news@paper.example>", t),
            mail("n2", "news@paper.example", t + 1),
            mail("r1", "Shop <orders@shop.example>", t),
        ],
        false,
    )
    .unwrap();
    // Personal filing is preserved when a decision moves the sender's other mail.
    let later = e
        .conversations()
        .unwrap()
        .containing(&MessageKey {
            account: work,
            folder: "INBOX".into(),
            id: "n2".into(),
        })
        .unwrap()
        .id;
    e.edit_conversation(later, ThreadEdit::File(Pile::ReplyLater, None))
        .unwrap();
    assert_eq!(
        e.screen_sender("NEWS <News@Paper.example>", Screening::Inbox)
            .unwrap(),
        1
    );
    assert_eq!(pile(&e, work, "n1"), Pile::Inbox);
    assert_eq!(pile(&e, work, "n2"), Pile::ReplyLater);
    e.screen_sender("orders@shop.example", Screening::Out)
        .unwrap();
    assert_eq!(pile(&e, work, "r1"), Pile::ScreenedOut);
    drop(e);

    let mut e = Engine::open_at(dir.path()).unwrap();
    assert_eq!(
        e.sender_decisions().unwrap(),
        vec![
            SenderDecision {
                sender: "news@paper.example".into(),
                screening: Screening::Inbox
            },
            SenderDecision {
                sender: "orders@shop.example".into(),
                screening: Screening::Out
            },
        ]
    );
    // Decisions route new conversations in every account, screened or not.
    e.index_messages(
        home,
        "INBOX",
        &[
            mail("n3", "news@paper.example", t + 5),
            mail("r2", "orders@shop.example", t + 5),
        ],
        false,
    )
    .unwrap();
    assert_eq!(pile(&e, home, "n3"), Pile::Inbox);
    assert_eq!(pile(&e, home, "r2"), Pile::ScreenedOut);
    // Screening a sender back in restores all of their conversations.
    assert_eq!(
        e.screen_sender("orders@shop.example", Screening::Inbox)
            .unwrap(),
        2
    );
    assert_eq!(pile(&e, work, "r1"), Pile::Inbox);
    assert_eq!(pile(&e, home, "r2"), Pile::Inbox);
    assert!(e.screen_sender("Undisclosed", Screening::Inbox).is_err());

    // Filing rules run before sender decisions.
    e.save_filing_rule(&FilingRule {
        subject: "receipt".into(),
        destination: Destination::SetAside,
        ..Default::default()
    })
    .unwrap();
    let mut receipt = mail("n4", "news@paper.example", t + 9);
    receipt.subject = "Your receipt".into();
    e.index_messages(home, "INBOX", &[receipt], false).unwrap();
    assert_eq!(pile(&e, home, "n4"), Pile::SetAside);
}

#[test]
fn stores_with_the_original_rule_constraint_are_migrated_in_order() {
    let dir = tempfile::tempdir().unwrap();
    {
        let db = rusqlite::Connection::open(dir.path().join("mail.sqlite3")).unwrap();
        db.execute_batch(
            "CREATE TABLE accounts (id TEXT PRIMARY KEY, email TEXT NOT NULL COLLATE NOCASE UNIQUE, profile TEXT NOT NULL);
            CREATE TABLE filing_rules(
                id TEXT NOT NULL PRIMARY KEY, account TEXT REFERENCES accounts(id) ON DELETE CASCADE,
                sender TEXT NOT NULL, subject TEXT NOT NULL, destination TEXT NOT NULL CHECK(destination IN ('later','aside')), enabled INTEGER NOT NULL);
            INSERT INTO filing_rules VALUES('00000000-0000-0000-0000-000000000002',NULL,'b.example','','later',1);
            INSERT INTO filing_rules VALUES('00000000-0000-0000-0000-000000000001',NULL,'a.example','','aside',0);",
        )
        .unwrap();
    }
    let e = Engine::open_at(dir.path()).unwrap();
    let rules = e.filing_rules().unwrap();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].sender, "b.example");
    assert_eq!(rules[0].destination, Destination::ReplyLater);
    assert!(!rules[1].enabled);
    let rule = FilingRule {
        sender: "c.example".into(),
        destination: Destination::SetAside,
        ..Default::default()
    };
    e.save_filing_rule(&rule).unwrap();
    drop(e);
    let e = Engine::open_at(dir.path()).unwrap();
    assert_eq!(
        e.filing_rules().unwrap()[2].destination,
        Destination::SetAside
    );
}

#[test]
fn retiring_reading_piles_should_restore_inbox_mail_and_preserve_rule_conditions_and_tags() {
    use crate::tags::TagColor;
    let dir = tempfile::tempdir().unwrap();
    let mut e = Engine::open_at(dir.path()).unwrap();
    let account = add(&e, "me@work.example");
    e.index_messages(
        account,
        "INBOX",
        &[mail("n1", "news@paper.example", OPTED_IN)],
        false,
    )
    .unwrap();
    let tag = e.save_tag(None, "Bookings", TagColor::Teal).unwrap().id;
    for (subject, tags) in [("news", vec![]), ("receipt", vec![tag])] {
        e.save_filing_rule(&FilingRule {
            subject: subject.into(),
            tags,
            ..Default::default()
        })
        .unwrap();
    }
    // Seed destinations accepted by the version 6 schema.
    e.db.execute_batch(
        "PRAGMA ignore_check_constraints=ON;
        UPDATE threads SET pile='feed';
        INSERT INTO sender_decisions VALUES ('news@paper.example','paper');
        UPDATE filing_rules SET destination=CASE subject WHEN 'news' THEN 'feed' ELSE 'paper' END;
        PRAGMA user_version=6;",
    )
    .unwrap();
    drop(e);
    let e = Engine::open_at(dir.path()).unwrap();
    assert_eq!(pile(&e, account, "n1"), Pile::Inbox);
    assert_eq!(e.sender_decisions().unwrap()[0].screening, Screening::Inbox);
    let rules = e.filing_rules().unwrap();
    assert_eq!(rules[0].subject, "news");
    assert!(!rules[0].enabled && rules[0].tag_only);
    assert!(rules[1].enabled && rules[1].tag_only);
    assert_eq!(rules[1].tags, [tag]);
}
