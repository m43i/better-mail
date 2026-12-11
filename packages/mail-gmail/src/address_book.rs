use mail_core::{AddressBookContact, CardField, ContactCard, Result, service};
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
    nicknames: Vec<Value>,
    #[serde(default)]
    organizations: Vec<Organization>,
    #[serde(default)]
    birthdays: Vec<Birthday>,
    #[serde(default)]
    email_addresses: Vec<Value>,
    #[serde(default)]
    phone_numbers: Vec<Value>,
    #[serde(default)]
    addresses: Vec<Address>,
    #[serde(default)]
    urls: Vec<Value>,
    #[serde(default)]
    biographies: Vec<Biography>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Biography {
    #[serde(default)]
    value: String,
    #[serde(default)]
    content_type: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Name {
    #[serde(default)]
    display_name: String,
}

/// A typed value; `type` is Google's own word, such as `mobile` or `work`, or the user's.
#[derive(Deserialize)]
struct Value {
    #[serde(default)]
    value: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    metadata: Metadata,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Organization {
    name: String,
    title: String,
    metadata: Metadata,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Metadata {
    primary: bool,
}

#[derive(Deserialize)]
struct Birthday {
    date: Option<Date>,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize)]
struct Date {
    year: Option<u16>,
    month: Option<u8>,
    day: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Address {
    #[serde(default)]
    formatted_value: String,
    #[serde(default, rename = "type")]
    kind: String,
}

impl Date {
    /// Google writes `0` for a part it doesn't know.
    fn known(self) -> Self {
        Self {
            year: self.year.filter(|v| *v != 0),
            month: self.month.filter(|v| *v != 0),
            day: self.day.filter(|v| *v != 0),
        }
    }
}

impl Person {
    fn contact(self) -> AddressBookContact {
        let fields = |values: Vec<Value>| {
            values
                .into_iter()
                .map(|v| CardField::named(&v.kind, v.value))
                .collect()
        };
        // Google lists a field's values in no set order and marks the one to show as primary.
        let nickname = self
            .nicknames
            .into_iter()
            .min_by_key(|v| !v.metadata.primary)
            .map(|v| v.value);
        let organization = self
            .organizations
            .into_iter()
            .min_by_key(|o| !o.metadata.primary)
            .unwrap_or_default();
        // Google allows a date with only some parts; a birthday needs a day of the year.
        let birthday = self
            .birthdays
            .into_iter()
            .next()
            .map(|b| match b.date.map(Date::known) {
                Some(Date {
                    year: Some(year),
                    month: Some(month),
                    day: Some(day),
                }) => format!("{year:04}-{month:02}-{day:02}"),
                Some(Date {
                    month: Some(month),
                    day: Some(day),
                    ..
                }) => format!("--{month:02}-{day:02}"),
                // Only a year, or a year and a month: kept as far as Google knows it.
                Some(Date {
                    year: Some(year),
                    month,
                    ..
                }) if b.text.is_empty() => match month {
                    Some(month) => format!("{year:04}-{month:02}"),
                    None => year.to_string(),
                },
                _ => b.text,
            });
        AddressBookContact {
            id: self.resource_name,
            name: self
                .names
                .into_iter()
                .next()
                .map(|n| n.display_name)
                .unwrap_or_default(),
            card: ContactCard {
                nickname: nickname.unwrap_or_default(),
                organization: organization.name,
                title: organization.title,
                birthday: birthday.unwrap_or_default(),
                emails: fields(self.email_addresses),
                phones: fields(self.phone_numbers),
                addresses: self
                    .addresses
                    .into_iter()
                    .map(|a| CardField::named(&a.kind, a.formatted_value))
                    .collect(),
                urls: fields(self.urls),
                note: self
                    .biographies
                    .into_iter()
                    .next()
                    .map(|b| match b.content_type.as_str() {
                        "TEXT_HTML" => mail_core::html_text(&b.value),
                        _ => b.value,
                    })
                    .unwrap_or_default(),
            },
        }
    }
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
                (
                    "personFields",
                    "names,nicknames,organizations,birthdays,emailAddresses,phoneNumbers,addresses,urls,biographies",
                ),
                ("sources", "READ_SOURCE_TYPE_CONTACT"),
                ("pageSize", "1000"),
            ]);
        if let Some(t) = token {
            req = req.query(&[("pageToken", t)]);
        }
        let page: Page = execute(req)?.json().map_err(service("Google contacts"))?;
        contacts.extend(page.connections.into_iter().map(Person::contact));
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
        assert_eq!(
            contacts[0].card.emails,
            [CardField::new("", "alex@example.org")]
        );
        assert_eq!(contacts[1].card.phones, [CardField::new("", "+49 555 123")]);
        first.assert();
        next.assert();
    }

    #[test]
    fn a_google_contact_should_bring_its_work_birthday_addresses_links_and_notes() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/one","names":[{"displayName":"Alex"}],
            "nicknames":[{"value":"Lex"}],"organizations":[{"name":"Studio","title":"Editor"}],
            "birthdays":[{"date":{"month":4,"day":12}}],
            "phoneNumbers":[{"value":"+49 555 1","type":"mobile"}],
            "addresses":[{"formattedValue":"Harbour Road 4\n20457 Hamburg","type":"home"}],
            "urls":[{"value":"https://studio.example.org","type":"work"}],
            "biographies":[{"value":"Prefers mornings"}]}"#,
        )
        .unwrap();
        let card = person.contact().card;
        assert_eq!(
            (
                card.nickname.as_str(),
                card.organization.as_str(),
                card.title.as_str()
            ),
            ("Lex", "Studio", "Editor")
        );
        assert_eq!(card.birthday, "--04-12");
        assert_eq!(card.phones, [CardField::new("mobile", "+49 555 1")]);
        assert_eq!(
            card.addresses,
            [CardField::new("home", "Harbour Road 4\n20457 Hamburg")]
        );
        assert_eq!(
            card.urls,
            [CardField::new("work", "https://studio.example.org")]
        );
        assert_eq!(card.note, "Prefers mornings");
    }

    #[test]
    fn a_birthday_with_only_a_year_should_keep_the_year_and_not_stop_the_address_book() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/two","names":[{"displayName":"Sam"}],
            "birthdays":[{"date":{"year":1980}}]}"#,
        )
        .unwrap();
        assert_eq!(person.contact().card.birthday, "1980");
    }

    #[test]
    fn a_birthday_with_a_year_and_a_month_should_keep_both() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/two","birthdays":[{"date":{"year":1980,"month":4}}]}"#,
        )
        .unwrap();
        assert_eq!(person.contact().card.birthday, "1980-04");
    }

    #[test]
    fn the_primary_organization_should_name_the_employer_and_job_title() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/two","organizations":[
            {"name":"Old Studio","title":"Intern"},
            {"name":"Studio","title":"Editor","metadata":{"primary":true}}]}"#,
        )
        .unwrap();
        let card = person.contact().card;
        assert_eq!(
            (card.organization.as_str(), card.title.as_str()),
            ("Studio", "Editor")
        );
    }

    #[test]
    fn a_birthday_with_zero_for_an_unknown_part_should_leave_that_part_out() {
        let birthday = |date: &str| {
            let person: Person = serde_json::from_str(&format!(
                r#"{{"resourceName":"people/two","birthdays":[{{"date":{date}}}]}}"#
            ))
            .unwrap();
            person.contact().card.birthday
        };
        assert_eq!(birthday(r#"{"year":1980,"month":4,"day":0}"#), "1980-04");
        assert_eq!(birthday(r#"{"year":0,"month":4,"day":12}"#), "--04-12");
    }

    #[test]
    fn an_html_note_should_be_kept_as_its_text() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/two","biographies":[
            {"value":"<p>Call after <b>noon</b>.</p>","contentType":"TEXT_HTML"}]}"#,
        )
        .unwrap();
        assert_eq!(person.contact().card.note, "Call after noon.");
    }

    #[test]
    fn the_primary_nickname_should_be_shown() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/two","nicknames":[
            {"value":"Lex"},{"value":"Alex","metadata":{"primary":true}}]}"#,
        )
        .unwrap();
        assert_eq!(person.contact().card.nickname, "Alex");
    }

    #[test]
    fn without_a_primary_the_first_organization_should_be_shown() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/two","organizations":[{"name":"Studio"},{"name":"Old"}]}"#,
        )
        .unwrap();
        assert_eq!(person.contact().card.organization, "Studio");
    }

    #[test]
    fn a_custom_phone_label_should_stay_whole() {
        let person: Person = serde_json::from_str(
            r#"{"resourceName":"people/two","phoneNumbers":[
            {"value":"+49 555 1","type":"School, evenings"}]}"#,
        )
        .unwrap();
        assert_eq!(
            person.contact().card.phones,
            [CardField::new("School, evenings", "+49 555 1")]
        );
    }
}
