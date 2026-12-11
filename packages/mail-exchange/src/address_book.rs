use super::{Address, Exchange, Id};
use mail_core::{AddressBookContact, Result};
use reqwest::Method;
use serde::Deserialize;
use std::collections::{HashSet, VecDeque};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphContact {
    id: String,
    display_name: Option<String>,
    #[serde(default)]
    email_addresses: Vec<Address>,
    #[serde(default)]
    home_phones: Vec<String>,
    #[serde(default)]
    business_phones: Vec<String>,
    mobile_phone: Option<String>,
}

impl Exchange {
    pub fn address_book_contacts(&self) -> Result<Vec<AddressBookContact>> {
        let mut contacts = self.contacts_in(&["contacts"])?;
        let folders = self
            .0
            .request(Method::GET, &["contactFolders"])?
            .query(&[("$select", "id")]);
        let mut pending =
            VecDeque::from(self.collection::<Id>(folders, "Exchange address books", None)?);
        let mut seen = HashSet::new();
        while let Some(folder) = pending.pop_front() {
            if !seen.insert(folder.id.clone()) {
                continue;
            }
            contacts.extend(self.contacts_in(&["contactFolders", &folder.id, "contacts"])?);
            let children = self
                .0
                .request(Method::GET, &["contactFolders", &folder.id, "childFolders"])?
                .query(&[("$select", "id")]);
            pending.extend(self.collection::<Id>(children, "Exchange address books", None)?);
        }
        Ok(contacts)
    }

    fn contacts_in(&self, path: &[&str]) -> Result<Vec<AddressBookContact>> {
        let req = self.0.request(Method::GET, path)?.query(&[
            (
                "$select",
                "id,displayName,emailAddresses,homePhones,businessPhones,mobilePhone",
            ),
            ("$top", "100"),
        ]);
        Ok(self
            .collection::<GraphContact>(req, "Exchange contacts", None)?
            .into_iter()
            .map(|c| AddressBookContact {
                id: c.id,
                name: c.display_name.unwrap_or_default(),
                emails: c.email_addresses.into_iter().map(|a| a.address).collect(),
                phones: c
                    .mobile_phone
                    .into_iter()
                    .chain(c.home_phones)
                    .chain(c.business_phones)
                    .collect(),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_http::Api;
    use mockito::Matcher;

    #[test]
    fn graph_contacts_should_read_nested_address_books() {
        let mut server = mockito::Server::new();
        for (path, response) in [
            ("/me/contacts", r#"{"value":[]}"#),
            ("/me/contactFolders", r#"{"value":[{"id":"personal"}]}"#),
            ("/me/contactFolders/personal/contacts", r#"{"value":[]}"#),
            (
                "/me/contactFolders/personal/childFolders",
                r#"{"value":[{"id":"family"}]}"#,
            ),
            (
                "/me/contactFolders/family/contacts",
                r#"{"value":[{"id":"alex","displayName":"Alex","emailAddresses":[{"address":"alex@example.org"}]}]}"#,
            ),
            ("/me/contactFolders/family/childFolders", r#"{"value":[]}"#),
        ] {
            server
                .mock("GET", path)
                .match_query(Matcher::Any)
                .with_body(response)
                .create();
        }
        let source = Exchange(Api::new(&format!("{}/me/", server.url()), "test".into()).unwrap());
        let contacts = source.address_book_contacts().unwrap();
        assert_eq!(contacts.len(), 1);
        assert_eq!(contacts[0].emails, ["alex@example.org"]);
    }
}
