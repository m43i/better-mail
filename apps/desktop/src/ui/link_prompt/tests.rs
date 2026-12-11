use crate::{state::State, ui};
use rune::{Env, Key, KeyEvent, Runtime};

const URL: &str = "https://studio.example@proofs.example:8443/coast/issue?rev=2#page-3";

fn reader() -> State {
    let mut s = State::default();
    crate::scenes::mailbox(&mut s);
    let letter = &mut s.selected.as_mut().unwrap().1;
    letter.body = "Review the proofs".into();
    letter.blocks.clear();
    letter.spans = vec![mail_core::BodySpan {
        range: 0..letter.body.len(),
        url: Some(URL.into()),
        ..Default::default()
    }];
    s
}

fn runtime(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(s, ui::view, (1000., 800.), Env::new(true, 1.));
    rt.frame(0.);
    rt.frame(1. / 60.);
    rt
}

fn click(rt: &mut Runtime<State>, key: &str, secondary: bool) {
    // Each activation is a separate click. Two rapid presses select a word in message text.
    rt.frame(0.65);
    let (x, y) = rt.find(key).expect(key);
    if secondary {
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
    } else {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
}

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Default::default(),
    });
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
}

fn focused(rt: &Runtime<State>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused)
        .and_then(|e| e.key)
}

#[test]
fn message_links_ask_first_and_only_open_the_exact_reviewed_destination() {
    let mut rt = runtime(reader());
    assert!(rt.take_url_requests().is_empty());
    assert!(rt.find("link-prompt").is_none());
    click(&mut rt, URL, false);
    assert!(rt.take_url_requests().is_empty());
    let elements = rt.elements();
    let text = |key| {
        elements
            .iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.text.as_deref())
    };
    assert_eq!(text("link-address"), Some(URL));
    assert_eq!(text("link-destination"), Some("proofs.example:8443"));
    assert_eq!(focused(&rt).as_deref(), Some("link-cancel"));
    key(&mut rt, Key::Escape);
    assert!(rt.state.link_prompt.is_none());
    assert_eq!(focused(&rt).as_deref(), Some("reader"));
    assert!(rt.take_url_requests().is_empty());
    click(&mut rt, URL, false);
    assert!(rt.state.link_prompt.is_some(), "confirm reopens on click");
    assert_eq!(focused(&rt).as_deref(), Some("link-cancel"));
    key(&mut rt, Key::Enter);
    assert!(rt.state.link_prompt.is_none());
    assert!(rt.take_url_requests().is_empty());
    click(&mut rt, URL, false);
    key(&mut rt, Key::Tab);
    assert_eq!(focused(&rt).as_deref(), Some("link-open"));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.take_url_requests(), [URL]);
    assert!(rt.state.link_prompt.is_none());
}

#[test]
fn contextual_copy_and_unguarded_open_respect_the_privacy_choice() {
    let mut rt = runtime(reader());
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    click(&mut rt, URL, true);
    click(&mut rt, "context-copy-link", false);
    assert_eq!(clipboard.text().unwrap().as_str(), URL);
    assert!(rt.state.link_prompt.is_none());
    assert!(rt.take_url_requests().is_empty());
    click(&mut rt, URL, true);
    click(&mut rt, "context-open-link", false);
    assert!(rt.find("link-prompt").is_some());
    assert!(rt.take_url_requests().is_empty());
    click(&mut rt, "link-cancel", false);
    assert_eq!(focused(&rt).as_deref(), Some("reader"));
    rt.update(|s, _| s.preferences.confirm_external_links = false);
    rt.frame(0.);
    click(&mut rt, URL, true);
    click(&mut rt, "context-open-link", false);
    assert_eq!(rt.take_url_requests(), [URL]);
    click(&mut rt, URL, false);
    assert_eq!(rt.take_url_requests(), [URL]);
    assert!(rt.state.link_prompt.is_none());
}

#[test]
fn a_linked_inline_attachment_uses_the_same_primary_and_secondary_link_actions() {
    use image::{DynamicImage, ImageFormat};
    use mail_core::{Attachment, BodyBlock, BodyKind, InlineImage};
    let mut s = reader();
    let letter = &mut s.selected.as_mut().unwrap().1;
    let mut data = std::io::Cursor::new(Vec::new());
    DynamicImage::new_rgba8(180, 60)
        .write_to(&mut data, ImageFormat::Png)
        .unwrap();
    letter.attachments = vec![Attachment {
        name: "proof.png".into(),
        bytes: data.into_inner(),
    }];
    letter.blocks = vec![BodyBlock {
        range: 0..letter.body.len(),
        kind: BodyKind::InlineImage {
            cid: "proof".into(),
        },
        quote_depth: 0,
    }];
    letter.inline_images = vec![InlineImage {
        cid: "proof".into(),
        attachment: 0,
    }];
    s.reader_images = ui::inline_media::ReaderImages::from_letter(letter);
    let mut rt = runtime(s);
    assert!(rt.take_url_requests().is_empty());
    click(&mut rt, "linked-image-0", false);
    assert_eq!(
        rt.state.link_prompt.as_ref().map(url::Url::as_str),
        Some(URL)
    );
    key(&mut rt, Key::Escape);
    click(&mut rt, "linked-image-0", true);
    click(&mut rt, "context-open-link", false);
    assert!(rt.take_url_requests().is_empty());
    click(&mut rt, "link-open", false);
    assert_eq!(rt.take_url_requests(), [URL]);
}

#[test]
fn the_complete_address_and_actions_fit_a_small_window_with_a_long_url() {
    let mut rt = Runtime::new(reader(), ui::view, (360., 420.), Env::new(true, 1.25));
    rt.frame(0.);
    let address = format!(
        "https://example.org/{}/?edition=2#last-page",
        "proof-".repeat(220)
    );
    rt.update(|s, tx| super::request(s, &address, tx));
    rt.frame(0.);
    let (card, _) = rt.presented("link-prompt").unwrap();
    let (button, _) = rt.presented("link-open").unwrap();
    assert!(
        card[0] >= 0. && card[1] >= 0. && card[0] + card[2] <= 361. && card[1] + card[3] <= 421.
    );
    assert!(button[1] >= card[1] && button[1] + button[3] <= card[1] + card[3]);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("link-address")
                && e.text.as_deref() == Some(address.as_str()))
    );
    key(&mut rt, Key::Escape);
    assert!(rt.take_url_requests().is_empty());
}

#[test]
fn an_email_link_in_a_received_newsletter_opens_an_editable_draft() {
    let uri = "mailto:desk+tips@example.org?subject=News";
    // A full-width text wrapper reads in the theme, while a fixed column uses litehtml.
    for (width, designed) in [("100%", false), ("300", true)] {
        let mut s = reader();
        let raw = format!(
            "Content-Type: text/html\r\n\r\n<table width='{width}'><tr><td><a href='{uri}'>Email the desk</a></td></tr></table>"
        );
        let letter = mail_core::Letter::parse(raw.as_bytes()).unwrap();
        s.reader.document = letter
            .html_for_layout()
            .and_then(|html| ui::html_mail::Document::parse(html, &mut s.reader_images));
        assert_eq!(s.reader.document.is_some(), designed);
        s.selected.as_mut().unwrap().1 = letter;
        let mut rt = runtime(s);
        click(&mut rt, uri, false);
        assert_eq!(rt.state.composer.to.text, "desk+tips@example.org");
        assert_eq!(rt.state.composer.subject.text, "News");
        assert!(rt.state.draft_window.is_some());
        assert!(rt.take_url_requests().is_empty());
    }
}
