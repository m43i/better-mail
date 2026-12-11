use mail_core::{AddressBookContact, Result, service};
use mail_http::{Api, execute};
use reqwest::Method;
use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Page {
    connections: Vec<Person>,
    next_page_token: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Person {
    resource_name: String,
    #[serde(default)]
    names: Vec<Name>,
    #[serde(default)]
    email_addresses: Vec<Value>,
    #[serde(default)]
    phone_numbers: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Name {
    #[serde(default)]
    display_name: String,
}

#[derive(Deserialize)]
struct Value {
    value: String,
}

pub fn address_book_contacts(token: String) -> Result<Vec<AddressBookContact>> {
    list_contacts(&Api::new("https://people.googleapis.com/v1/", token)?)
}

fn list_contacts(api: &Api) -> Result<Vec<AddressBookContact>> {
    let mut contacts = Vec::new();
    let mut token = None;
    loop {
        let mut req = api
            .request(Method::GET, &["people", "me", "connections"])?
            .query(&[
                ("personFields", "names,emailAddresses,phoneNumbers"),
                ("sources", "READ_SOURCE_TYPE_CONTACT"),
                ("pageSize", "1000"),
            ]);
        if let Some(t) = token {
            req = req.query(&[("pageToken", t)]);
        }
        let page: Page = execute(req)?.json().map_err(service("Google contacts"))?;
        contacts.extend(page.connections.into_iter().map(|person| {
            AddressBookContact {
                id: person.resource_name,
                name: person
                    .names
                    .into_iter()
                    .next()
                    .map(|n| n.display_name)
                    .unwrap_or_default(),
                emails: person
                    .email_addresses
                    .into_iter()
                    .map(|v| v.value)
                    .collect(),
                phones: person.phone_numbers.into_iter().map(|v| v.value).collect(),
            }
        }));
        token = page.next_page_token;
        if token.is_none() {
            return Ok(contacts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mockito::Matcher;

    #[test]
    fn google_contacts_reads_contacts_only_and_follows_page_tokens() {
        let mut server = mockito::Server::new();
        let path = "/people/me/connections";
        let first = server.mock("GET", path)
            .match_query(Matcher::Regex("^personFields=.*sources=READ_SOURCE_TYPE_CONTACT.*pageSize=1000$".into()))
            .with_body(r#"{"connections":[{"resourceName":"people/one","names":[{"displayName":"Alex"}],"emailAddresses":[{"value":"alex@example.org"}]}],"nextPageToken":"two"}"#)
            .create();
        let next = server.mock("GET", path)
            .match_query(Matcher::UrlEncoded("pageToken".into(), "two".into()))
            .with_body(r#"{"connections":[{"resourceName":"people/two","phoneNumbers":[{"value":"+49 555 123"}]}]}"#)
            .create();
        let api = Api::new(&server.url(), "fixture".into()).unwrap();
        let contacts = list_contacts(&api).unwrap();
        assert_eq!(contacts[0].emails, ["alex@example.org"]);
        assert_eq!(contacts[1].phones, ["+49 555 123"]);
        first.assert();
        next.assert();
    }
}
