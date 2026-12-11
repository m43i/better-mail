use super::{Address, Exchange, Id};
use mail_core::{AddressBookContact, CardField, ContactCard, Result, birthday};
use reqwest::Method;
use serde::Deserialize;
use std::collections::{HashSet, VecDeque};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GraphContact {
    id: String,
    display_name: Option<String>,
    nick_name: Option<String>,
    company_name: Option<String>,
    job_title: Option<String>,
    birthday: Option<String>,
    #[serde(default)]
    email_addresses: Vec<Address>,
    #[serde(default)]
    home_phones: Vec<String>,
    #[serde(default)]
    business_phones: Vec<String>,
    mobile_phone: Option<String>,
    home_address: Option<PhysicalAddress>,
    business_address: Option<PhysicalAddress>,
    other_address: Option<PhysicalAddress>,
    business_home_page: Option<String>,
    personal_notes: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PhysicalAddress {
    street: Option<String>,
    postal_code: Option<String>,
    city: Option<String>,
    state: Option<String>,
    country_or_region: Option<String>,
}

impl PhysicalAddress {
    /// The address's lines, or nothing when Graph sends an empty one.
    fn lines(self) -> Option<String> {
        let town = [self.postal_code, self.city]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let lines = [self.street, Some(town), self.state, self.country_or_region]
            .into_iter()
            .flatten()
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

impl GraphContact {
    fn contact(self) -> AddressBookContact {
        let typed = |label: &str, values: Vec<String>| {
            values
                .into_iter()
                .filter(|v| !v.is_empty())
                .map(|v| CardField::new(label, v))
                .collect::<Vec<_>>()
        };
        let address = |label: &str, address: Option<PhysicalAddress>| {
            address
                .and_then(PhysicalAddress::lines)
                .map(|lines| CardField::new(label, lines))
        };
        AddressBookContact {
            id: self.id,
            name: self.display_name.unwrap_or_default(),
            card: ContactCard {
                nickname: self.nick_name.unwrap_or_default(),
                organization: self.company_name.unwrap_or_default(),
                title: self.job_title.unwrap_or_default(),
                birthday: self.birthday.as_deref().map(birthday).unwrap_or_default(),
                emails: self
                    .email_addresses
                    .into_iter()
                    .map(|a| CardField::new("", a.address))
                    .collect(),
                phones: [
                    typed("mobile", self.mobile_phone.into_iter().collect()),
                    typed("home", self.home_phones),
                    typed("work", self.business_phones),
                ]
                .concat(),
                addresses: [
                    address("home", self.home_address),
                    address("work", self.business_address),
                    address("other", self.other_address),
                ]
                .into_iter()
                .flatten()
                .collect(),
                urls: typed("work", self.business_home_page.into_iter().collect()),
                note: self.personal_notes.unwrap_or_default(),
            },
        }
    }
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
                "id,displayName,nickName,companyName,jobTitle,birthday,emailAddresses,homePhones,\
                 businessPhones,mobilePhone,homeAddress,businessAddress,otherAddress,\
                 businessHomePage,personalNotes",
            ),
            ("$top", "100"),
        ]);
        Ok(self
            .collection::<GraphContact>(req, "Exchange contacts", None)?
            .into_iter()
            .map(GraphContact::contact)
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
        assert_eq!(
            contacts[0].card.emails,
            [CardField::new("", "alex@example.org")]
        );
    }

    #[test]
    fn a_graph_contact_should_bring_its_work_birthday_addresses_and_notes() {
        let contact: GraphContact = serde_json::from_str(
            r#"{"id":"alex","displayName":"Alex","companyName":"Studio","jobTitle":"Editor",
            "birthday":"1990-04-12T11:59:00Z","mobilePhone":"+49 555 1","businessPhones":["+49 555 2"],
            "homeAddress":{"street":"Harbour Road 4","postalCode":"20457","city":"Hamburg"},
            "businessAddress":{},"personalNotes":"Prefers mornings"}"#,
        )
        .unwrap();
        let card = contact.contact().card;
        assert_eq!(
            (card.organization.as_str(), card.title.as_str()),
            ("Studio", "Editor")
        );
        assert_eq!(card.birthday, "1990-04-12");
        assert_eq!(
            card.phones,
            [
                CardField::new("mobile", "+49 555 1"),
                CardField::new("work", "+49 555 2")
            ]
        );
        assert_eq!(
            card.addresses,
            [CardField::new("home", "Harbour Road 4\n20457 Hamburg")]
        );
        assert_eq!(card.note, "Prefers mornings");
    }
}
