//! Exercise the real protocol adapters and OS keyring against two disposable local mailboxes.
use mail_core::{Attachment, Change, Draft, Endpoint, Result};
use mail_engine::{Engine, ServerLogin};
fn login(name: &str, port: u16) -> ServerLogin {
    ServerLogin {
        endpoint: Endpoint {
            bridge_certificate: None,
            host: "localhost".into(),
            port,
            starttls: false,
        },
        username: name.into(),
        password: "example".into(),
    }
}
#[test]
#[ignore = "requires the isolated local TLS mail server described in README"]
fn delivery_and_drafts_should_remain_scoped_to_their_account() -> Result<()> {
    let imaps = std::env::var("BETTER_MAIL_TEST_IMAPS")
        .expect("run bun run test:delivery")
        .parse()
        .unwrap();
    let smtps = std::env::var("BETTER_MAIL_TEST_SMTPS")
        .expect("run bun run test:delivery")
        .parse()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut engine = Engine::open_at(directory.path())?;
    let sender = engine.add_imap(
        "sender@localhost",
        login("sender", imaps),
        login("sender", smtps),
    )?;
    // Exercise the same explicit STARTTLS and per-account certificate as Proton Bridge.
    let cert = std::fs::read_to_string(std::env::var("SSL_CERT_FILE").unwrap()).unwrap();
    let bridge_login = |port_env| {
        let port = std::env::var(port_env).unwrap().parse().unwrap();
        let mut login = login("reader", port);
        login.endpoint.host = "127.0.0.1".into();
        login.endpoint.bridge_certificate = Some(cert.clone());
        login.endpoint.starttls = true;
        login
    };
    let reader = engine.add_imap(
        "reader@localhost",
        bridge_login("BETTER_MAIL_TEST_IMAP_STARTTLS"),
        bridge_login("BETTER_MAIL_TEST_SMTP_STARTTLS"),
    )?;
    let draft = Draft {
        to: reader.email.clone(),
        subject: format!("Delivery {}", sender.id),
        body: "Mail from the first account.".into(),
        formatting: vec![mail_core::DraftSpan {
            range: 0..4,
            style: mail_core::InlineStyle::Bold,
        }],
        attachments: vec![Attachment {
            name: "notes.txt".into(),
            bytes: b"field notes".to_vec(),
        }],
        ..Default::default()
    };
    let draft_id = mail_core::Uuid::new_v4();
    engine.save_draft(reader.id, draft_id, &draft)?;
    engine.change_draft_sender(reader.id, sender.id, draft_id, &draft)?;
    let preferences = mail_engine::MailPreferences {
        bcc_self: true,
        ..engine.mail_preferences()?
    };
    engine.save_mail_preferences(&preferences)?;
    drop(engine);
    let mut engine = Engine::open_at(directory.path())?;
    assert_eq!(engine.accounts()?.len(), 2);
    assert!(engine.draft(reader.id, draft_id)?.is_none());
    let mut prefs = engine.mail_preferences()?;
    prefs.mailboxes.insert(
        sender.id.to_string(),
        mail_engine::MailboxOptions {
            drafts: mail_engine::DraftDestination::Account,
            delete: mail_engine::DeleteBehavior::Permanent,
            ..Default::default()
        },
    );
    engine.save_mail_preferences(&prefs)?;
    assert_eq!(
        engine.special_folder(sender.id, mail_core::SpecialFolder::Sent)?,
        "Sent"
    );
    engine.file_draft(
        sender.id,
        draft_id,
        &Draft {
            subject: "No recipients yet".into(),
            ..Default::default()
        },
    )?;
    assert_eq!(
        engine
            .mailbox(sender.id)?
            .list("Drafts", "", None)?
            .messages
            .len(),
        1
    );
    prefs
        .mailboxes
        .get_mut(&sender.id.to_string())
        .unwrap()
        .drafts = mail_engine::DraftDestination::Folder("Writing".into());
    engine.save_mail_preferences(&prefs)?;
    engine.file_draft(sender.id, draft_id, &draft)?;
    assert!(
        engine
            .mailbox(sender.id)?
            .list("Drafts", "", None)?
            .messages
            .is_empty()
    );
    assert_eq!(
        engine
            .mailbox(sender.id)?
            .list("Writing", "", None)?
            .messages
            .len(),
        1
    );
    let search = mail_core::MailSearch::parse("has:attachment to:reader field")?;
    assert_eq!(
        engine.search_drafts(
            sender.id,
            &mail_core::MailSearch {
                text: "Mail from".into(),
                ..search
            }
        )?,
        vec![(draft_id, draft.subject.clone())]
    );
    let resumed = engine.draft(sender.id, draft_id)?.unwrap();
    assert_eq!(resumed.subject, draft.subject);
    assert_eq!(resumed.formatting, draft.formatting);
    assert!(resumed.bcc.is_empty());
    let receipt = engine.send_saved_draft(sender.id, draft_id)?;
    assert!(matches!(receipt.submission, mail_engine::Submission::Sent));
    assert!(receipt.cleanup_error.is_none());
    assert!(
        engine
            .mailbox(sender.id)?
            .list("Writing", "", None)?
            .messages
            .is_empty()
    );
    let private_copy = engine
        .mailbox(sender.id)?
        .list("INBOX", &draft.subject, None)?;
    assert_eq!(private_copy.messages.len(), 1);
    assert!(engine.draft(sender.id, draft_id)?.is_none());
    let mut inbox = engine.mailbox(reader.id)?;
    let page = engine
        .messages(reader.id, "INBOX", &draft.subject, None)?
        .value;
    let item = page.messages.first().expect("delivered message");
    assert_eq!(
        item.snippet, draft.body,
        "bounded IMAP preview before opening"
    );
    assert!(!item.read, "listing previews must preserve the unread flag");
    let matched = engine
        .messages(
            reader.id,
            "INBOX",
            &format!(
                "from:{} to:{} is:unread has:attachment",
                sender.email, reader.email
            ),
            None,
        )?
        .value;
    assert_eq!(matched.messages.len(), 1);
    assert_eq!(matched.messages[0].id, item.id);
    assert!(
        engine
            .messages(
                reader.id,
                "INBOX",
                "from:missing@example.org has:attachment",
                None
            )?
            .value
            .messages
            .is_empty()
    );
    let letter = engine.letter(reader.id, "INBOX", &item.id)?.value;
    let (preview, sizes) = engine
        .saved_reading_copy(reader.id, "INBOX", &item.id)?
        .unwrap();
    assert_eq!(sizes, vec![b"field notes".len()]);
    assert!(preview.attachments[0].bytes.is_empty());
    assert_eq!(
        engine.saved_attachment(
            &mail_engine::threads::MessageKey {
                account: reader.id,
                folder: "INBOX".into(),
                id: item.id.clone()
            },
            0
        )?,
        b"field notes"
    );
    assert_eq!(letter.subject, draft.subject);
    assert_eq!(letter.body.trim(), draft.body);
    assert!(
        letter
            .spans
            .iter()
            .any(|span| span.bold && &letter.body[span.range.clone()] == "Mail")
    );
    assert_eq!(letter.attachments[0].bytes, b"field notes");
    engine.change(reader.id, "INBOX", &item.id, Change::Read(true))?;
    engine.change(reader.id, "INBOX", &item.id, Change::Star(true))?;
    let unrelated = Draft {
        to: sender.email.clone(),
        subject: "Unrelated receipt".into(),
        body: "Payment received".into(),
        ..Default::default()
    };
    engine.send(reader.id, &unrelated)?;
    let receipt = engine
        .messages(sender.id, "INBOX", &unrelated.subject, None)?
        .value
        .messages
        .pop()
        .unwrap();
    use mail_engine::threads::{MessageKey, Pile, ThreadEdit};
    let address = |account, remote: &str| MessageKey {
        account,
        folder: "INBOX".into(),
        id: remote.into(),
    };
    let source_key = address(sender.id, &receipt.id);
    let book = engine.conversations()?;
    let target = book.containing(&address(reader.id, &item.id)).unwrap().id;
    let source = book.containing(&source_key).unwrap().id;
    engine.edit_conversation(target, ThreadEdit::Rename("Winter issue".into()))?;
    engine.edit_conversation(source, ThreadEdit::MoveMessage(source_key.clone(), target))?;
    engine.edit_conversation(target, ThreadEdit::File(Pile::ReplyLater, None))?;
    drop(engine);
    let mut engine = Engine::open_at(directory.path())?;
    engine.messages(sender.id, "INBOX", "", None)?;
    let book = engine.conversations()?;
    let joined = book.containing(&source_key).unwrap();
    assert_eq!(
        (joined.title(), joined.pile, joined.members.len()),
        ("Winter issue", Pile::ReplyLater, 2)
    );
    assert_eq!(
        engine
            .letter(sender.id, "INBOX", &receipt.id)?
            .value
            .subject,
        unrelated.subject
    );
    engine.edit_conversation(target, ThreadEdit::Split(source_key.clone()))?;
    assert_eq!(
        engine
            .conversations()?
            .containing(&source_key)
            .unwrap()
            .title(),
        unrelated.subject
    );
    let flags = inbox
        .list("INBOX", &draft.subject, None)?
        .messages
        .pop()
        .unwrap();
    assert!(flags.starred && flags.read);
    inbox.change("INBOX", &item.id, Change::Trash)?;
    assert!(
        inbox
            .list("INBOX", &draft.subject, None)?
            .messages
            .is_empty()
    );
    assert_eq!(
        inbox
            .list("Deleted Messages", &draft.subject, None)?
            .messages
            .len(),
        1
    );
    assert_eq!(
        engine
            .mailbox(sender.id)?
            .list("Sent", &draft.subject, None)?
            .messages
            .len(),
        1
    );
    let mut external = Draft {
        subject: "Written on another device".into(),
        bcc: "private@localhost".into(),
        reply_id: Some("parent@example.org".into()),
        ..draft.clone()
    };
    let raw = external.draft_mime(&reader.email)?.formatted();
    let remote = inbox.create_draft("Drafts", &raw)?;
    let (claimed, restored) = engine.open_server_draft(reader.id, "Drafts", &remote.message)?;
    assert_eq!(restored.bcc, external.bcc);
    assert_eq!(restored.reply_id, external.reply_id);
    assert_eq!(restored.attachments[0].bytes, external.attachments[0].bytes);
    assert_eq!(
        engine
            .open_server_draft(reader.id, "Drafts", &remote.message)?
            .0,
        claimed
    );
    external.body.push_str(" Edited here.");
    engine.file_draft(reader.id, claimed, &external)?;
    assert!(inbox.list("Drafts", "", None)?.messages.is_empty());
    assert_eq!(
        engine.draft(reader.id, claimed)?.unwrap().body,
        external.body
    );
    let trashed = inbox
        .list("Deleted Messages", &draft.subject, None)?
        .messages
        .remove(0);
    engine.change(
        reader.id,
        "Deleted Messages",
        &trashed.id,
        Change::Permanent,
    )?;
    assert!(
        inbox
            .list("Deleted Messages", &draft.subject, None)?
            .messages
            .is_empty()
    );
    // The automatic importer discovers unopened folders, commits one page at a time,
    // and continues in a fresh engine after the process is restarted.
    let folders = engine.folders(reader.id)?.value;
    engine.discover_history(reader.id, &folders)?;
    let store = rusqlite::Connection::open(directory.path().join("mail.sqlite3")).unwrap();
    // Simulate one message that cannot be saved on its first attempt.
    store
        .execute_batch(
            "CREATE TRIGGER reject_one_letter BEFORE INSERT ON cache WHEN NEW.kind='letter'
      AND NEW.folder='Archive' AND json_extract(NEW.data,'$.subject')='Imported 20'
      BEGIN SELECT RAISE(ABORT,'temporary storage failure'); END;",
        )
        .unwrap();
    let mut retried = false;
    let mut restarted = false;
    let mut pages = 0;
    let mut first_total = None;
    while let Some(job) = engine.next_history_job()? {
        pages += 1;
        assert!(pages < 128, "history cursor did not terminate");
        if !retried && job.ready_at > chrono::Utc::now().timestamp_millis() + 30_000 {
            let from_older_page: bool=store.query_row("SELECT EXISTS(SELECT 1 FROM cache WHERE kind='letter' AND folder='Archive' AND json_extract(data,'$.subject')='Imported 41')",[],|row|row.get(0)).unwrap();
            assert!(
                from_older_page,
                "one failed body held up the rest of the folder"
            );
            store
                .execute_batch("DROP TRIGGER reject_one_letter")
                .unwrap();
            retried = true;
        }
        let before = engine.history_progress()?;
        if !job.is_discovery() && first_total.is_none() {
            assert_eq!(before.folders_checked, before.folders);
            assert_eq!(before.saved, 0);
            assert!(before.pending >= 42);
            first_total = Some(before.total());
        }
        engine.import_history_with_progress(&job, |p| {
            assert_eq!(Some(p.total()), first_total);
            assert!(p.saved >= before.saved);
        })?;
        if !restarted && job.folder == "Archive" {
            drop(engine);
            engine = Engine::open_at(directory.path())?;
            engine.discover_history(reader.id, &folders)?;
            restarted = true;
        }
    }
    assert!(restarted && retried);
    let completed = engine.history_progress()?;
    assert_eq!(completed.pending, 0);
    assert_eq!(Some(completed.saved), first_total);
    engine.discover_history(reader.id, &folders)?;
    assert!(engine.next_history_job()?.is_none());
    let first = inbox.list("Archive", "", None)?;
    let second = inbox.list("Archive", "", first.next.as_deref())?;
    let received: Vec<_> = first.messages.into_iter().chain(second.messages).collect();
    assert_eq!(received.len(), 42);
    for header in &received {
        let saved = engine
            .saved_letter(reader.id, "Archive", &header.id)?
            .expect("automatically downloaded body");
        assert_eq!(saved.subject, header.subject);
        assert_eq!(saved.body.trim(), "Archive");
        assert!(!header.read, "background import marked a message read");
    }
    assert!(
        received
            .windows(2)
            .all(|pair| pair[0].timestamp_ms() >= pair[1].timestamp_ms())
    );
    assert_eq!(received.first().unwrap().subject, "Imported 41");
    assert_eq!(received.last().unwrap().subject, "Imported 0");
    // Mail arriving while the client is quit, across more than one page and outside Inbox.
    drop(engine);
    let count = mail_core::PAGE_SIZE + 3;
    let mut arrivals = Vec::new();
    for index in 0..count {
        let folder = if index == count - 1 {
            "Writing"
        } else {
            "INBOX"
        };
        let subject = format!("Away {index}");
        let raw = format!(
            "From: sender@localhost\r\nTo: reader@localhost\r\nSubject: {subject}\r\nDate: Thu, 01 Jan 2004 00:00:00 +0000\r\n\r\nArrived while closed.\r\n"
        );
        let remote = inbox.create_draft(folder, raw.as_bytes())?;
        arrivals.push((folder, remote.message, subject));
    }
    let mut engine = Engine::open_at(directory.path())?;
    engine.catch_up_on_open()?;
    // The usual first-page refresh may index the newest headers before import runs.
    let first = engine.messages(reader.id, "INBOX", "", None)?.value;
    assert!(first.next.is_some());
    engine.catch_up_folder(reader.id, "INBOX", &first.messages)?;
    let mut interrupted = false;
    while let Some(job) = engine.next_history_job()? {
        engine.import_history_page(&job)?;
        if !interrupted && job.folder == "INBOX" {
            drop(engine);
            engine = Engine::open_at(directory.path())?;
            engine.catch_up_on_open()?;
            interrupted = true;
        }
    }
    assert!(interrupted);
    for (folder, id, subject) in arrivals {
        let saved = engine
            .saved_letter(reader.id, folder, &id)?
            .expect("catch-up missed an arrival");
        assert_eq!(saved.subject, subject);
        assert_eq!(saved.body.trim(), "Arrived while closed.");
    }
    // Exercise calendar mail through real IMAP, SMTP and the SQLite cache.
    let invite=Draft {to:reader.email.clone(), subject:"Planning invitation".into(), attachments:vec![Attachment {
        name:"meeting.ics".into(),bytes:format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:planning@example.org\r\nDTSTAMP:20261210T090000Z\r\nDTSTART:20261217T090000Z\r\nDTEND:20261217T100000Z\r\nSUMMARY:Planning\r\nORGANIZER:mailto:{}\r\nATTENDEE;PARTSTAT=NEEDS-ACTION:mailto:{}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",sender.email,reader.email).into_bytes()
    }],..Default::default()};
    engine.send(sender.id, &invite)?;
    let message = engine
        .messages(reader.id, "INBOX", &invite.subject, None)?
        .value
        .messages
        .remove(0);
    engine.letter(reader.id, "INBOX", &message.id)?;
    let meeting_key = mail_engine::threads::MessageKey {
        account: reader.id,
        folder: "INBOX".into(),
        id: message.id.clone(),
    };
    let stale_key = mail_engine::threads::MessageKey {
        id: "invalid".into(),
        ..meeting_key.clone()
    };
    let receipts = engine.change_messages([
        (meeting_key.clone(), Change::Star(true)),
        (stale_key, Change::Read(true)),
        (meeting_key, Change::Star(false)),
    ]);
    assert!(receipts[0].1.is_ok() && receipts[1].1.is_err() && receipts[2].1.is_ok());
    let pending = engine.calendar_invitations(reader.id)?.value;
    assert_eq!(pending.len(), 1);
    engine.respond_to_invitation(reader.id, &pending[0], mail_core::invitations::Rsvp::Accept)?;
    assert!(engine.calendar_invitations(reader.id)?.value.is_empty());
    assert!(
        engine
            .respond_to_invitation(reader.id, &pending[0], mail_core::invitations::Rsvp::Accept)
            .is_err()
    );
    let accepted = engine.appointments(
        reader.id,
        mail_core::calendar::DateRange {
            start: "2026-12-17".parse().unwrap(),
            end: "2026-12-18".parse().unwrap(),
        },
    )?;
    assert_eq!(accepted.value[0].title, "Planning");
    let reply = engine
        .messages(sender.id, "INBOX", "subject:Planning", None)?
        .value
        .messages
        .remove(0);
    let response = engine.letter(sender.id, "INBOX", &reply.id)?.value;
    assert!(
        response
            .attachments
            .iter()
            .filter_map(|a| std::str::from_utf8(&a.bytes).ok())
            .any(|ics| ics.contains("METHOD:REPLY") && ics.contains("PARTSTAT=ACCEPTED"))
    );
    // A keyword beyond the preview must file and label the conversation without marking it read.
    use mail_engine::rules::{Comparison, Condition, Destination, Field, FilingRule};
    use mail_engine::tags::{TagColor, TagTarget};
    let tag = engine.save_tag(None, "Purchases", TagColor::Teal)?;
    let invoice = Draft {
        to: reader.email.clone(),
        subject: "Quarterly statement".into(),
        body: format!("{}\nApproved for payment.", "Statement line.\n".repeat(160)),
        ..Default::default()
    };
    engine.save_filing_rule(&FilingRule {
        account: Some(reader.id),
        groups: vec![vec![
            Condition::new(Field::Subject, Comparison::Equals, &invoice.subject),
            Condition::new(Field::Body, Comparison::Contains, "approved for payment"),
        ]],
        tags: vec![tag.id],
        destination: Destination::SetAside,
        ..Default::default()
    })?;
    engine.send(sender.id, &invoice)?;
    let result = engine.messages(reader.id, "INBOX", &invoice.subject, None)?;
    let message = result.value.messages.first().unwrap();
    let book = engine.conversations()?;
    let thread = book.containing(&address(reader.id, &message.id)).unwrap();
    assert_eq!(thread.pile, Pile::SetAside);
    assert!(
        engine
            .tag_book()?
            .has(&TagTarget::Conversation(thread.id), tag.id)
    );
    assert!(!inbox.list("INBOX", &invoice.subject, None)?.messages[0].read);
    engine.remove(sender.id)?;
    assert_eq!(engine.accounts()?, vec![reader.clone()]);
    assert!(engine.draft(sender.id, draft_id)?.is_none());
    engine.remove(reader.id)?;
    Ok(())
}

#[test]
fn legacy_plain_drafts_keep_their_body_and_singlepart_delivery() {
    let draft: Draft = serde_json::from_value(serde_json::json!({
        "to":"reader@example.org", "cc":"", "bcc":"", "subject":"Legacy",
        "body":"**as typed**", "reply_id":null, "attachments":[]
    }))
    .unwrap();
    assert!(draft.formatting.is_empty());
    let bytes = draft.mime("from@example.org", false).unwrap().formatted();
    let mime = std::str::from_utf8(&bytes).unwrap();
    assert!(mime.contains("Content-Type: text/plain"));
    assert!(!mime.contains("multipart/alternative"));
    assert!(mime.contains("**as typed**"));
}
