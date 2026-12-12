use super::*;
use mockito::{Matcher, Server};
#[test]
fn listing_a_label_should_preserve_order_flags_and_the_next_page_token() {
    let mut server = Server::new();
    let list = server
        .mock("GET", "/messages")
        .match_query(Matcher::AllOf(vec![
            Matcher::UrlEncoded("pageToken".into(), "previous".into()),
            Matcher::UrlEncoded("labelIds".into(), "INBOX".into()),
            Matcher::UrlEncoded("q".into(), "from:ada".into()),
        ]))
        .match_header("authorization", "Bearer fixture")
        .with_body(r#"{"messages":[{"id":"second"},{"id":"first"}],"nextPageToken":"next"}"#)
        .create();
    let mut mocks = vec![];
    for id in ["first", "second"] {
        mocks.push(server.mock("GET",format!("/messages/{id}").as_str()).match_query(Matcher::UrlEncoded("format".into(),"full".into()))
            .with_body(json!({"id":id,"snippet":"We&#39;re ready &amp; waiting.","labelIds":["UNREAD","STARRED"],"payload":{"headers":[{"name":"Subject","value":id}]}}).to_string()).create());
    }
    let mut gmail = Gmail(Api::new(&server.url(), "fixture".into()).unwrap());
    let page = gmail.list("INBOX", "from:ada", Some("previous")).unwrap();
    assert_eq!(page.next.as_deref(), Some("next"));
    assert_eq!(
        page.messages
            .iter()
            .map(|s| s.subject.as_str())
            .collect::<Vec<_>>(),
        ["second", "first"]
    );
    assert!(page.messages.iter().all(|s| s.starred && !s.read));
    assert!(
        page.messages
            .iter()
            .all(|m| m.snippet == "We're ready & waiting.")
    );
    list.assert();
    for m in mocks {
        m.assert();
    }
}
#[test]
fn moving_a_message_should_change_only_the_source_and_destination_labels() {
    let mut server = Server::new();
    let change = server
        .mock("POST", "/messages/msg/modify")
        .match_body(Matcher::Json(
            json!({"addLabelIds":["new"],"removeLabelIds":["old"]}),
        ))
        .create();
    Gmail(Api::new(&server.url(), "fixture".into()).unwrap())
        .change("old", "msg", Change::Move("new"))
        .unwrap();
    change.assert();
}

#[test]
fn gmail_recognizes_nested_file_attachments_but_ignores_inline_images() {
    let payload:Payload=serde_json::from_value(json!({"mimeType":"multipart/mixed","parts":[{"mimeType":"multipart/related","parts":[{"filename":"logo.png","headers":[{"name":"Content-Disposition","value":"inline"}]}]},{"mimeType":"application/pdf","filename":"receipt.pdf"}]})).unwrap();
    assert_eq!(payload.has_attachment(), Some(true));
    assert_eq!(payload.parts[0].has_attachment(), Some(false));
}

#[test]
fn saved_draft_and_permanent_delete_use_their_own_resources() {
    let mut server = Server::new();
    let create = server
        .mock("POST", "/drafts")
        .match_body(Matcher::Json(
            json!({"message":{"raw":URL_SAFE_NO_PAD.encode(b"mail")}}),
        ))
        .with_body(r#"{"id":"draft-id","message":{"id":"message-id"}}"#)
        .create();
    let current = server
        .mock("GET", "/drafts/draft-id")
        .match_query(Matcher::Any)
        .with_body(r#"{"message":{"id":"message-id"}}"#)
        .create();
    let discard = server
        .mock("DELETE", "/drafts/draft-id")
        .with_status(204)
        .create();
    let purge = server
        .mock("DELETE", "/messages/another-id")
        .with_status(204)
        .create();
    let mut gmail = Gmail(Api::new(&server.url(), "test".into()).unwrap());
    let saved = gmail.create_draft("DRAFT", b"mail").unwrap();
    assert_eq!(saved.message, "message-id");
    gmail.discard_draft("DRAFT", &saved).unwrap();
    gmail
        .change("INBOX", "another-id", Change::Permanent)
        .unwrap();
    for req in [create, current, discard, purge] {
        req.assert();
    }
}

#[test]
fn creating_a_folder_should_return_the_new_gmail_label_id() {
    let mut server = Server::new();
    let post = server
        .mock("POST", "/labels")
        .match_body(Matcher::Json(json!({"name":"Receipts"})))
        .with_body(r#"{"id":"Label_17","name":"Receipts"}"#)
        .create();
    let mut gmail = Gmail(Api::new(&server.url(), "fixture".into()).unwrap());
    let folder = gmail.create_folder("Receipts").unwrap();
    assert_eq!(folder.id, "Label_17");
    post.assert();
}
