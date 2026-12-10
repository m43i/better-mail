use super::*;
#[test]
fn smtp_should_hide_the_blind_copy_while_api_submission_preserves_its_routing() {
    let d = Draft {
        to: "Tess <tess@example.org>".into(),
        bcc: "private@example.org".into(),
        subject: "Réseau".into(),
        body: "One\nTwo".into(),
        attachments: vec![Attachment {
            name: "notes.txt".into(),
            bytes: vec![0, 255, 42],
        }],
        ..Default::default()
    };
    let smtp = d.mime("sender@example.org", false).unwrap();
    assert_eq!(smtp.envelope().to().len(), 2);
    assert!(!String::from_utf8_lossy(&smtp.formatted()).contains("private@example.org"));
    let api = d.mime("sender@example.org", true).unwrap().formatted();
    assert!(String::from_utf8_lossy(&api).contains("Bcc: private@example.org"));
    let letter = Letter::parse(&api).unwrap();
    assert_eq!(letter.subject, "Réseau");
    assert_eq!(letter.attachments[0].bytes, [0, 255, 42]);
}
#[test]
fn html_only_mail_should_have_a_readable_text_body() {
    let letter =
        Letter::parse(b"Content-Type: text/html; charset=UTF-8\r\n\r\n<p>Hello <b>Ada</b></p>")
            .unwrap();
    assert_eq!(letter.body.trim(), "Hello Ada");
}

#[test]
fn the_unified_inbox_should_sort_time_zones_and_undated_messages_across_accounts() {
    use crate::{Account, Page, Provider, Summary, inbox_timeline};
    let one = Account::new("one@example.org", Provider::Gmail).unwrap();
    let two = Account::new("two@example.org", Provider::Exchange).unwrap();
    let message = |id: &str, date: &str, received_at_ms| Summary {
        id: id.into(),
        date: date.into(),
        received_at_ms,
        ..Default::default()
    };
    let a = Page {
        messages: vec![
            message("same", "Thu, 10 Dec 2026 15:00:00 +0900", None),
            message("missing", "", None),
        ],
        next: None,
    };
    let b = Page {
        messages: vec![
            message("same", "2026-12-10T07:00:00Z", None),
            message("old", "2026-12-10T18:00:00Z", Some(1000)),
        ],
        next: None,
    };
    let rows = inbox_timeline([(&one, &a), (&two, &b)]);
    assert_eq!(
        rows.iter()
            .map(|(a, m, _)| (a.id, m.id.as_str()))
            .collect::<Vec<_>>(),
        [
            (two.id, "same"),
            (one.id, "same"),
            (two.id, "old"),
            (one.id, "missing")
        ]
    );
}

#[test]
fn html_messages_keep_the_link_target_and_formatting_across_multibyte_text() {
    let mail = Letter::parse("Content-Type: text/html; charset=utf-8

<p>Grüße <a href='https://example.org/invite'><strong>hier</strong></a> <a href='javascript:void(0)'>ignore</a></p>".as_bytes()).unwrap();
    let links: Vec<_> = mail.spans.iter().filter(|s| s.url.is_some()).collect();
    assert_eq!(links.len(), 1);
    let link = links[0];
    assert!(link.bold);
    assert_eq!(link.url.as_deref(), Some("https://example.org/invite"));
    assert_eq!(&mail.body[link.range.clone()], "hier");
}

#[test]
fn rich_mail_preserves_block_hierarchy_unicode_ranges_and_private_resources() {
    let source = concat!(
        "<style>ignored</style><p hidden>hidden text</p><p style='display:none'>hidden</p>",
        "<table role='presentation'><tr><td><h2>Fähre · 東京</h2>",
        "<p>Open <a href='https://example.org/details'><strong>détails</strong> here</a>.</p>",
        "<ol start='3'><li>Vérifier <code>alpha</code><ul><li>Résumé</li></ul></li><li value='8'>Relire</li></ol>",
        "<blockquote><p>Previous reply</p><blockquote>Second layer</blockquote></blockquote>",
        "<pre>let α = 3;\n    verify(α);</pre><img src='cid:photo%40studio'>",
        "<img src='https://example.org/open.gif'><p>Done</p></td></tr></table>"
    );
    let mail =
        Letter::parse(format!("Content-Type: text/html; charset=utf-8\r\n\r\n{source}").as_bytes())
            .unwrap();
    let block = |text| {
        mail.blocks
            .iter()
            .find(|b| &mail.body[b.range.clone()] == text)
            .unwrap()
    };
    assert_eq!(block("Fähre · 東京").kind, BodyKind::Heading(2));
    assert_eq!(block("Previous reply").quote_depth, 1);
    assert_eq!(block("Second layer").quote_depth, 2);
    assert_eq!(
        block("Résumé").kind,
        BodyKind::ListItem {
            marker: "•".into(),
            depth: 2
        }
    );
    assert_eq!(
        block("Relire").kind,
        BodyKind::ListItem {
            marker: "8.".into(),
            depth: 1
        }
    );
    assert_eq!(
        block("let α = 3;\n    verify(α);").kind,
        BodyKind::Preformatted
    );
    assert!(mail.blocks.iter().any(|b| b.range.is_empty()
        && b.kind
            == (BodyKind::InlineImage {
                cid: "photo@studio".into()
            })));
    assert!(
        mail.spans
            .iter()
            .any(|s| s.code && &mail.body[s.range.clone()] == "alpha")
    );
    assert!(
        !mail.body.contains("hidden")
            && !mail.body.contains("ignored")
            && !mail.body.contains("open.gif")
    );
    for mode in [ReplyMode::Reply, ReplyMode::Forward] {
        let quoted = mail.response(mode, "reader@example.org").body;
        assert!(quoted.contains("détails here <https://example.org/details>"));
        assert_eq!(quoted.matches("https://example.org/details").count(), 1);
    }
}

#[test]
fn plain_quoted_lines_keep_raw_bytes_and_cached_letters_keep_their_earlier_links() {
    let src = b"Content-Type: text/plain\r\n\r\nFirst\r\n\r\n> earlier link https://example.org/one\r\n>> nested\r\n\r\nlast";
    let mail = Letter::parse(src).unwrap();
    let nested = mail.blocks.iter().find(|b| b.quote_depth == 2).unwrap();
    assert_eq!(&mail.body[nested.range.clone()], "nested");
    assert_eq!(
        &mail.body[mail.spans[0].range.clone()],
        "https://example.org/one"
    );
    assert!(mail.body.contains(">> nested"));
    let old = serde_json::json!({
        "subject":"Legacy","from":"","to":"","cc":"","reply_to":"","date":"",
        "body":"old link","attachments":[],
        "spans":[{"range":{"start":4,"end":8},"bold":false,"italic":false,"url":"https://example.org/old"}]
    });
    let old: Letter = serde_json::from_value(old).unwrap();
    assert!(old.blocks.is_empty());
    assert!(!old.spans[0].code);
    assert!(
        old.response(ReplyMode::Forward, "")
            .body
            .contains("old link <https://example.org/old>")
    );
}

#[test]
fn selective_quoting_keeps_reply_headers_and_signatures_while_forwarding_the_original() {
    let source = Letter {
        subject: "Schedule".into(),
        from: "Avery".into(),
        reply_to: "avery@example.org".into(),
        to: "Me <me@example.org>, Pat <pat@example.org>".into(),
        cc: "Pat <pat@example.org>, Kai <kai@example.org>".into(),
        body: "Original text".into(),
        message_id: Some("source@example.org".into()),
        attachments: vec![Attachment {
            name: "notes.txt".into(),
            bytes: vec![23],
        }],
        ..Default::default()
    };
    for mode in [ReplyMode::Reply, ReplyMode::All] {
        let mut reply = source.response_with_quote(mode, "me@example.org", false);
        assert!(reply.body.is_empty());
        assert_eq!(reply.reply_id, source.message_id);
        assert_eq!(reply.to, "avery@example.org");
        assert_eq!(
            reply.cc,
            if mode == ReplyMode::All {
                "Pat <pat@example.org>, Kai <kai@example.org>"
            } else {
                ""
            }
        );
        reply.initialize_signature("Alex");
        assert_eq!(reply.body, "\n\n-- \nAlex");
        assert_eq!(
            reply
                .signature
                .as_ref()
                .unwrap()
                .writing_position(&reply.body),
            Some(0)
        );
        assert!(reply.attachments.is_empty());
        let quoted = source.response_with_quote(mode, "me@example.org", true);
        assert!(quoted.body.contains("> Original text"));
    }
    let mut forward = source.response_with_quote(ReplyMode::Forward, "me@example.org", false);
    forward.initialize_signature("Alex");
    assert!(forward.body.starts_with("\n\n-- \nAlex\n\n"));
    assert!(forward.body.contains("> Original text"));
    assert_eq!(forward.attachments[0].name, "notes.txt");
}

#[test]
fn the_automatic_blind_copy_uses_the_submission_identity_without_changing_the_saved_recipients() {
    use std::borrow::Cow;
    let sender = "me@example.org";
    let addressed = "My Account <ME@EXAMPLE.ORG>";
    for (to, cc, bcc) in [
        (addressed, "", ""),
        ("reader@example.org", addressed, ""),
        ("", "", addressed),
    ] {
        let draft = Draft {
            to: to.into(),
            cc: cc.into(),
            bcc: bcc.into(),
            ..Default::default()
        };
        assert!(matches!(
            draft.with_bcc_to_sender(sender).unwrap(),
            Cow::Borrowed(_)
        ));
    }
    let draft = Draft {
        to: "Reader <reader@example.org>".into(),
        bcc: "Private <copy@example.org>".into(),
        ..Default::default()
    };
    let outgoing = draft.with_bcc_to_sender(sender).unwrap();
    assert_eq!(draft.bcc, "Private <copy@example.org>");
    let smtp = outgoing.mime(sender, false).unwrap();
    assert_eq!(smtp.envelope().to().len(), 3);
    assert!(
        !String::from_utf8(smtp.formatted())
            .unwrap()
            .contains("\nBcc:")
    );
    assert!(
        String::from_utf8(outgoing.mime(sender, true).unwrap().formatted())
            .unwrap()
            .contains("Bcc: Private <copy@example.org>, me@example.org")
    );
    let switched = draft.with_bcc_to_sender("studio@example.org").unwrap();
    assert_eq!(
        switched.bcc,
        "Private <copy@example.org>, studio@example.org"
    );
    let empty = Draft::default();
    assert!(
        empty
            .with_bcc_to_sender(sender)
            .unwrap()
            .mime(sender, false)
            .is_err()
    );
}
