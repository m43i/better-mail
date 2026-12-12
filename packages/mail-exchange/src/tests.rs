use super::*;
use mockito::{Matcher, Server};
#[test]
fn graph_should_follow_nested_folders_and_opaque_same_service_page_links() {
    let mut server = Server::new();
    let url = server.url();
    let inbox = server
        .mock("POST", "/v1.0/$batch")
        .with_body(r#"{"responses":[{"id":"inbox","status":200,"body":{"id":"in"}},{"id":"junkemail","status":200,"body":{"id":"opaque-junk"}}]}"#)
        .create();
    let root=server.mock("GET","/v1.0/me/mailFolders").with_body(json!({"value":[{"id":"in","displayName":"Inbox","childFolderCount":1}],"@odata.nextLink":format!("{url}/v1.0/users/me/folders-next")}).to_string()).create();
    let next = server
        .mock("GET", "/v1.0/users/me/folders-next")
        .with_body(
            r#"{"value":[{"id":"opaque-junk","displayName":"Indésirables","childFolderCount":0}]}"#,
        )
        .create();
    let child = server
        .mock("GET", "/v1.0/me/mailFolders/in/childFolders")
        .with_body(r#"{"value":[{"id":"child","displayName":"Receipts","childFolderCount":0}]}"#)
        .create();
    let mut exchange = Exchange(Api::new(&format!("{url}/v1.0/me/"), "fixture".into()).unwrap());
    let folders = exchange.folders().unwrap();
    assert!(folders[0].inbox);
    assert!(
        folders
            .iter()
            .any(|f| f.id == "opaque-junk" && f.role == mail_core::FolderRole::Spam)
    );
    assert!(
        folders
            .iter()
            .any(|f| f.name == "Inbox / Receipts" && f.role == mail_core::FolderRole::Custom)
    );
    for m in [inbox, root, next, child] {
        m.assert();
    }
}
#[test]
fn an_external_graph_cursor_should_be_rejected_before_credentials_are_sent() {
    let mut exchange = Exchange::new("fixture".into()).unwrap();
    assert!(
        exchange
            .list("inbox", "", Some("https://example.org/v1.0/me/messages"))
            .is_err()
    );
}

#[test]
fn graph_combines_flag_attachment_and_read_filters_and_verifies_selected_fields() {
    let mut server = Server::new();
    let result=server.mock("GET","/v1.0/me/mailFolders/inbox/messages")
        .match_query(Matcher::UrlEncoded("$filter".into(),"isRead eq false and flag/flagStatus eq 'flagged' and hasAttachments eq true".into()))
        .with_body(json!({"value":[{"id":"mail","subject":"Proof","bodyPreview":"Dear Alex,\nThese are the proofs.","from":{"emailAddress":{"name":"Avery","address":"avery@example.org"}},"toRecipients":[{"emailAddress":{"name":"Alex","address":"alex@example.org"}}],"receivedDateTime":"2026-03-10T10:00:00Z","isRead":false,"hasAttachments":true,"flag":{"flagStatus":"flagged"}}]}).to_string()).create();
    let mut source =
        Exchange(Api::new(&format!("{}/v1.0/me/", server.url()), "test".into()).unwrap());
    let q = mail_core::MailSearch::parse("has:attachment is:starred is:unread").unwrap();
    let page = source.search("inbox", &q, None).unwrap();
    assert_eq!(page.messages[0].to, "Alex <alex@example.org>");
    assert_eq!(page.messages[0].snippet, "Dear Alex, These are the proofs.");
    result.assert();
}

#[test]
fn mime_draft_moves_to_the_custom_folder_and_retains_its_new_id() {
    let mut server = Server::new();
    let default = server
        .mock("GET", "/mailFolders/drafts")
        .match_query(Matcher::Any)
        .with_body(r#"{"id":"default"}"#)
        .create();
    let create = server
        .mock("POST", "/messages")
        .match_header("content-type", "text/plain")
        .match_body(STANDARD.encode(b"mail").as_str())
        .with_body(r#"{"id":"original"}"#)
        .create();
    let moved = server
        .mock("POST", "/messages/original/move")
        .match_body(Matcher::Json(json!({"destinationId":"custom"})))
        .with_body(r#"{"id":"moved"}"#)
        .create();
    let purge = server
        .mock("POST", "/messages/another/permanentDelete")
        .with_status(204)
        .create();
    let mut exchange = Exchange(Api::new(&server.url(), "test".into()).unwrap());
    assert_eq!(
        exchange.create_draft("custom", b"mail").unwrap().message,
        "moved"
    );
    exchange
        .change("inbox", "another", Change::Permanent)
        .unwrap();
    for req in [default, create, moved, purge] {
        req.assert();
    }
}

#[test]
fn creating_a_folder_should_return_the_graph_id_in_the_mailbox_root() {
    let mut server = Server::new();
    let post = server
        .mock("POST", "/v1.0/me/mailFolders")
        .match_body(Matcher::Json(json!({"displayName":"Receipts"})))
        .with_status(201)
        .with_body(r#"{"id":"abc","displayName":"Receipts","childFolderCount":0}"#)
        .create();
    let mut exchange =
        Exchange(Api::new(&format!("{}/v1.0/me/", server.url()), "fixture".into()).unwrap());
    assert_eq!(exchange.create_folder("Receipts").unwrap().id, "abc");
    post.assert();
}
