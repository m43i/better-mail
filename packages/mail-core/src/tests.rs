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

fn designed(html: &str) -> bool {
    crate::designed_html(&scraper::Html::parse_document(html))
}

fn structured(html: &str) -> String {
    crate::html_body(&scraper::Html::parse_document(html)).0
}

#[test]
fn html_that_only_marks_up_text_should_read_as_plain_text() {
    let assistant = r##"<div style="white-space: pre-wrap">Hi,<br><br>Reply here or forward me a thread.
        <a href="mailto:someone@example.org">someone@example.org</a>.<br><br>Bob</div>
        <p style="margin: 24px 0 0; font-size: smaller; font-weight: 600; color: #858585; line-height: 20px;">
        Sent by a <a href="https://example.org/dots" style="color: #858585;">dot</a>.</p>"##;
    assert!(!designed(assistant));
}

#[test]
fn mailer_resets_and_reply_separators_should_keep_personal_mail_native() {
    for source in [
        "<style>html, body { height:100% !important; width:100% }</style><p>Hi</p>",
        "<body style='height:100%'><div style='min-width:0px'>Hi</div></body>",
        "<p class='MsoNormal' style='tab-stops:36pt'>Hi</p>",
        "<div id='divRplyFwdMsg' style='border-top:solid gray 1pt'>Hi</div>",
        "<style>blockquote{border-left:2px solid blue}</style><blockquote>Hi</blockquote>",
        "<div class='gmail_quote' style='border-left:1px solid grey'>Hi</div>",
        "<p>Hi</p><img src='https://example.org/photo' style='visibility:hidden'>",
        "<p>Hi</p><img src=''>",
    ] {
        assert!(!designed(source), "{source}");
        assert!(structured(source).contains("Hi"));
    }
}

#[test]
fn a_gmail_attribution_should_not_double_indent_a_blockquote() {
    let source = "<div class='gmail_quote'><div>Earlier</div><blockquote>Reply</blockquote></div>";
    let (_, _, blocks) = crate::html_body(&scraper::Html::parse_document(source));
    assert_eq!(blocks[0].quote_depth, 0);
    assert_eq!(blocks[1].quote_depth, 1);
}

#[test]
fn a_tracker_should_not_insert_its_alt_text_in_a_native_reply() {
    let html = "<p>Hi<img width='1' height='1' alt='open' src='https://example.org/pixel'></p>";
    assert_eq!(structured(html), "Hi");
}

#[test]
fn real_design_inside_reply_wrappers_should_keep_its_layout() {
    for source in [
        "<div class='gmail_quote' style='background:blue'>Banner</div>",
        "<div id='divRplyFwdMsg'><table width='600'><tr><td>News</td></tr></table></div>",
        "<style>blockquote, .card {border:1px solid}</style><div class='card'>Card</div>",
        "<div style='height:100%'>Panel</div>",
        "<p>Hi</p><img src='' data-src='https://example.org/photo'>",
        "<p>Hi</p><img srcset='https://example.org/photo 2x'>",
    ] {
        assert!(designed(source), "{source}");
    }
}

#[test]
fn a_quoted_reply_should_read_as_plain_text() {
    let reply = r##"<div dir="ltr">Sounds good.<img src="cid:photo@example.org"></div>
        <blockquote class="gmail_quote" style="margin:0 0 0 .8ex;border-left:1px #ccc solid;padding-left:1ex">
        Earlier message<img width="1" height="1" src="https://example.org/open.gif"></blockquote>"##;
    assert!(!designed(reply));
}

#[test]
fn a_width_limit_on_a_quoted_heading_should_keep_the_readers_theme() {
    assert!(!designed(
        r#"<div>Hello</div><blockquote><div style="max-width:1080px"><b>Notes</b></div></blockquote>"#
    ));
}

#[test]
fn a_vertical_list_in_a_reply_should_keep_its_bullets_and_the_readers_theme() {
    let source = r#"<blockquote><ul style="flex-direction:column;display:flex">
        <li style="align-self:start">First</li><li>Second</li></ul></blockquote>"#;
    let letter = crate::Letter::parse(
        format!("Content-Type: text/html; charset=utf-8\r\n\r\n{source}").as_bytes(),
    )
    .unwrap();
    assert!(letter.html_for_layout().is_none());
    assert_eq!(
        letter
            .blocks
            .iter()
            .filter(|block| block.quote_depth == 1
                && matches!(block.kind, crate::BodyKind::ListItem { .. }))
            .count(),
        2
    );
}

#[test]
fn quoted_designs_should_still_use_the_authored_layout() {
    for content in [
        "<ul style='display:flex;flex-direction:row'><li>Left</li><li>Right</li></ul>",
        "<div style='max-width:480px;background:blue'>Banner</div>",
        "<div style='max-width:480px'><p>Column</p></div>",
        "<table width='480'><tr><td>Newsletter</td></tr></table>",
        "<img src='https://example.org/logo.png'>",
    ] {
        assert!(
            designed(&format!("<blockquote>{content}</blockquote>")),
            "{content}"
        );
    }
}

#[test]
fn html_with_its_own_design_should_be_drawn_as_authored() {
    for html in [
        r#"<html><head><style>.card { border: 1px solid; width: 600px }</style></head><body><p class="card">Terms</p></body></html>"#,
        r#"<style>@media (max-width: 480px) { #background { background-color: #202124 !important } }</style><p>Hi</p>"#,
        r#"<style>.preview { display: none }</style><p class="preview">Preheader</p><p>Hi</p>"#,
        r#"<style>.preview { visibility: hidden }</style><p class="preview">Preheader</p><p>Hi</p>"#,
        r#"<style>.message { white-space: pre-wrap }</style><div class="message">Hi</div>"#,
        r#"<p>Receipt</p><img style="border-width: 1px" src="https://example.org/receipt.png">"#,
        r#"<blockquote style="background: #1459bc; color: white">Banner</blockquote>"#,
        r#"<p>Rating: <span aria-hidden="true">★★★★★</span></p>"#,
        r#"<table width="600"><tr><td>Newsletter</td></tr></table>"#,
        r##"<div bgcolor="#000000">Dark</div>"##,
        r##"<div style="background-color:#001a2e;color:white">Banner</div>"##,
        r#"<div style="max-width:600px;margin:0 auto">Centered column</div>"#,
        r#"<p>Hello</p><img src="https://example.org/logo.png" alt="Logo">"#,
    ] {
        assert!(designed(html), "{html}");
    }
}

#[test]
fn an_outlook_reply_with_only_font_definitions_should_read_as_plain_text() {
    let outlook = r#"<html><head><style><!--
        /* Font Definitions */ @font-face {font-family:Calibri; panose-1:2 15 5 2 2 2 4 3 2 4;}
        p.MsoNormal, li.MsoNormal {margin:0cm; font-size:11.0pt; font-family:"Calibri",sans-serif;}
        a:link, span.MsoHyperlink {mso-style-priority:99; color:#0563C1; text-decoration:underline;}
        @page WordSection1 {size:612.0pt 792.0pt; margin:70.85pt 70.85pt 2.0cm 70.85pt;}
        div.WordSection1 {page:WordSection1;}
        --></style></head><body lang="DE" style="word-wrap:break-word;line-break:after-white-space">
        <div class="WordSection1"><p class="MsoNormal" style="background:white">Hallo,</p></div></body></html>"#;
    assert!(!designed(outlook));
}

#[test]
fn a_tracking_pixel_sized_by_its_style_should_not_give_plain_mail_a_design() {
    assert!(!designed(
        r#"<p>Hello</p><img width="600" style="width:1px" src="https://example.org/open.gif">"#
    ));
    assert!(!designed(
        r#"<p>Hello</p><img width="1" style="width:0.75pt" src="https://example.org/open.gif">"#
    ));
}

#[test]
fn a_quote_border_in_capitals_should_read_as_plain_text() {
    assert!(!designed(
        r#"<blockquote style="BORDER-LEFT: 1px solid gray">Quoted</blockquote>"#
    ));
}

#[test]
fn hidden_markup_should_not_give_plain_mail_a_design() {
    let personal = r#"<p>See you tomorrow.</p><div style="display: none"><img src="https://example.org/t.gif"></div>
        <input type="hidden" name="campaign" value="1"><div hidden><table><tr><td>Old</td></tr></table></div>
        <span aria-hidden="true"><span hidden>Preview</span></span>
        <span aria-hidden="true"><span style="visibility: hidden">Preview</span></span>"#;
    assert!(!designed(personal));
}

#[test]
fn pre_wrap_html_should_keep_its_line_breaks_and_indentation() {
    let body = structured(
        "<div style=\"white-space: pre-wrap\">Line one\nLine two\n    indented<br>after</div>",
    );
    assert_eq!(body, "Line one\nLine two\n    indented\nafter");
}

#[test]
fn preserved_text_should_stay_apart_from_the_words_around_it() {
    let body = structured(r#"<p>Meet <span style="white-space: pre-wrap">at</span> noon</p>"#);
    assert_eq!(body, "Meet at noon");
}

#[test]
fn pre_line_html_should_keep_line_breaks_and_collapse_spaces() {
    let body = structured("<div style=\"white-space: pre-line\">One   two\n   three</div>");
    assert_eq!(body, "One two\nthree");
}

#[test]
fn a_display_none_overridden_later_in_the_style_should_keep_its_content() {
    let html = r#"<p>Hello</p><div style="display: none; display: block">World</div>"#;
    assert!(structured(html).contains("World"));
}

#[test]
fn fallback_content_of_embedded_media_should_stay_hidden() {
    let html = r#"<p>Hi</p><video><a href="https://example.org/clip.mp4">Download</a></video>"#;
    assert!(!structured(html).contains("Download"));
}

#[test]
fn an_important_white_space_should_outrank_a_later_one() {
    let html =
        "<div style=\"white-space: pre-wrap !important; white-space: normal\">One\nTwo</div>";
    assert_eq!(structured(html), "One\nTwo");
}

#[test]
fn a_spaced_important_white_space_should_outrank_a_later_one() {
    let html =
        "<div style=\"white-space: pre-wrap ! important; white-space: normal\">One\nTwo</div>";
    assert_eq!(structured(html), "One\nTwo");
}

#[test]
fn inherited_white_space_should_keep_line_breaks() {
    let html = "<div style=\"white-space: pre-wrap\"><span style=\"white-space: inherit\">One\nTwo</span></div>";
    assert_eq!(structured(html), "One\nTwo");
}

#[test]
fn deeply_nested_hidden_text_should_classify_without_overflowing_the_stack() {
    let depth = 200_000;
    let html = format!(
        "<p>Hello</p><div aria-hidden=\"true\">{}Preview{}</div>",
        "<span>".repeat(depth),
        "</span>".repeat(depth)
    );
    assert!(designed(&html));
}

#[test]
fn single_cell_text_wrappers_and_mailer_resets_should_use_the_readers_theme() {
    for source in [
        r##"<style>body { width:100% !important; height:auto; background:#fff; }
        table { border-collapse:collapse; border-spacing:0 } * {box-sizing:border-box}</style>
        <table role="presentation" width="100%" border="0"><tr><td>
        <p>Hi <b>Lee</b></p><p><a href="https://example.org/">Agenda</a></p></td></tr></table>"##,
        r#"<div style="background:rgba(255, 255, 255, 1); display:block; border:none; width:100%">Hi Lee</div>"#,
    ] {
        assert!(!designed(source));
        assert!(structured(source).contains("Hi Lee"));
    }
}

#[test]
fn a_text_wrapper_should_keep_real_layout_and_images_inside_it() {
    for content in [
        "<table><tr><td>First</td><td>Second</td></tr></table>",
        "<table><tr><td>Header</td></tr><tr><td>Next</td></tr></table>",
        "<table border='1'><tr><td>Number</td></tr></table>",
        "<a style='background:#30f;display:inline-block'>Open</a>",
        "<img src='https://example.org/logo.png'>",
        "<div style='max-width:640px'>Column</div>",
    ] {
        assert!(designed(&format!(
            "<table width='100%'><tr><td>{content}</td></tr></table>"
        )));
    }
}

#[test]
fn cached_text_html_should_reuse_formatted_blocks_and_keep_the_original() {
    let parse = |source: &str| {
        crate::Letter::parse(
            format!("Content-Type: text/html; charset=utf-8\r\n\r\n{source}").as_bytes(),
        )
        .unwrap()
    };
    let letter = parse("<p style='white-space:pre-wrap'>Hi\n  <b>Lee</b></p>");
    let mut stored = serde_json::to_value(&letter).unwrap();
    let saved: crate::Letter = serde_json::from_value(stored.clone()).unwrap();
    assert!(saved.html_for_layout().is_none());
    assert_eq!(saved.body, "Hi\n  Lee");
    assert!(saved.spans.iter().any(|span| span.bold));
    assert!(saved.html.is_some());
    stored
        .as_object_mut()
        .unwrap()
        .remove("themed_html_version");
    let old: crate::Letter = serde_json::from_value(stored).unwrap();
    assert!(old.html_for_layout().is_some());
    assert!(
        parse("<p style='background:blue'>Banner</p>")
            .html_for_layout()
            .is_some()
    );
}
