use super::*;
use mail_core::{AddressBookContact, CardField, ContactCard};

impl ExchangeServer {
    pub fn address_book_contacts(&self) -> Result<Vec<AddressBookContact>> {
        let mut contacts = Vec::new();
        for (folder, _) in self.folders_of_class("IPF.Contact", "ContactsFolder")? {
            let folder = escape(&folder);
            let mut start = 0;
            loop {
                let body = format!(
                    r#"<m:FindItem Traversal="Shallow"><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape></m:ItemShape><m:IndexedPageItemView MaxEntriesReturned="100" Offset="{start}" BasePoint="Beginning"/><m:ParentFolderIds><t:FolderId Id="{folder}"/></m:ParentFolderIds></m:FindItem>"#
                );
                let (ids, next) = self.call("FindItem", &body, |root| {
                    let root = first(root, "RootFolder")?;
                    let ids = first(root, "Items")?
                        .children()
                        .filter(|n| n.has_tag_name((T, "Contact")))
                        .map(|contact| id(contact, "ItemId"))
                        .collect::<Result<Vec<_>>>()?;
                    Ok((ids, offset(root, start)?))
                })?;
                if !ids.is_empty() {
                    let ids: String = ids
                        .iter()
                        .map(|id| format!(r#"<t:ItemId Id="{}"/>"#, escape(id)))
                        .collect();
                    let body = format!(
                        r#"<m:GetItem><m:ItemShape><t:BaseShape>IdOnly</t:BaseShape><t:BodyType>Text</t:BodyType><t:AdditionalProperties><t:FieldURI FieldURI="contacts:DisplayName"/><t:FieldURI FieldURI="contacts:Nickname"/><t:FieldURI FieldURI="contacts:CompanyName"/><t:FieldURI FieldURI="contacts:JobTitle"/><t:FieldURI FieldURI="contacts:Birthday"/><t:FieldURI FieldURI="contacts:EmailAddresses"/><t:FieldURI FieldURI="contacts:PhoneNumbers"/><t:FieldURI FieldURI="contacts:PhysicalAddresses"/><t:FieldURI FieldURI="contacts:BusinessHomePage"/><t:FieldURI FieldURI="item:Body"/></t:AdditionalProperties></m:ItemShape><m:ItemIds>{ids}</m:ItemIds></m:GetItem>"#
                    );
                    contacts.extend(self.call("GetItem", &body, read_contacts)?);
                }
                let Some(next) = next else { break };
                start = next;
            }
        }
        Ok(contacts)
    }
}

fn read_contacts(root: Node<'_, '_>) -> Result<Vec<AddressBookContact>> {
    let mut contacts = Vec::new();
    for response in root
        .descendants()
        .filter(|n| n.has_tag_name((M, "GetItemResponseMessage")))
    {
        let code = value(response, "ResponseCode");
        if code != "NoError" {
            return Err(service("EWS contacts")(code));
        }
        for contact in first(response, "Items")?
            .children()
            .filter(|n| n.has_tag_name((T, "Contact")))
        {
            let entries = |tag| {
                first(contact, tag)
                    .ok()
                    .into_iter()
                    .flat_map(|n| n.children())
                    .filter(|n| n.has_tag_name((T, "Entry")))
            };
            let text = |entry: Node<'_, '_>| entry.text().unwrap_or_default().trim().to_owned();
            let birthday = value(contact, "Birthday");
            contacts.push(AddressBookContact {
                id: id(contact, "ItemId")?,
                name: value(contact, "DisplayName").into(),
                card: ContactCard {
                    nickname: value(contact, "Nickname").into(),
                    organization: value(contact, "CompanyName").into(),
                    title: value(contact, "JobTitle").into(),
                    birthday: if birthday.is_empty() {
                        String::new()
                    } else {
                        mail_core::birthday(birthday)
                    },
                    emails: entries("EmailAddresses")
                        .map(|e| {
                            let email = text(e);
                            CardField::new("", email.strip_prefix("SMTP:").unwrap_or(&email))
                        })
                        .collect(),
                    phones: entries("PhoneNumbers")
                        .map(|e| CardField::typed(e.attribute("Key").unwrap_or_default(), text(e)))
                        .filter(|f| !f.value.is_empty())
                        .collect(),
                    addresses: entries("PhysicalAddresses")
                        .filter_map(|e| {
                            let town = [value(e, "PostalCode"), value(e, "City")]
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" ");
                            let lines = [
                                value(e, "Street"),
                                &town,
                                value(e, "State"),
                                value(e, "CountryOrRegion"),
                            ]
                            .into_iter()
                            .filter(|s| !s.trim().is_empty())
                            .collect::<Vec<_>>();
                            (!lines.is_empty()).then(|| {
                                CardField::typed(
                                    e.attribute("Key").unwrap_or_default(),
                                    lines.join("\n"),
                                )
                            })
                        })
                        .collect(),
                    urls: Some(value(contact, "BusinessHomePage"))
                        .filter(|url| !url.is_empty())
                        .map(|url| CardField::new("work", url))
                        .into_iter()
                        .collect(),
                    note: value(contact, "Body").trim().into(),
                },
            });
        }
    }
    Ok(contacts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mockito::Matcher;

    #[test]
    fn ews_should_fetch_contact_fields_in_get_item_and_skip_deleted_folders() {
        let mut server = mockito::Server::new();
        let xml = |body: &str| {
            format!(
                r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/" xmlns:m="{M}" xmlns:t="{T}"><s:Body>{body}</s:Body></s:Envelope>"#
            )
        };
        let folder_list = |ids: &[&str]| {
            let folders: String = ids
                .iter()
                .map(|id| {
                    format!(r#"<t:ContactsFolder><t:FolderId Id="{id}"/></t:ContactsFolder>"#)
                })
                .collect();
            xml(&format!(
                r#"<m:ResponseCode>NoError</m:ResponseCode><m:RootFolder IncludesLastItemInRange="true"><t:Folders>{folders}</t:Folders></m:RootFolder>"#
            ))
        };
        let deleted = server
            .mock("POST", "/EWS")
            .match_header("soapaction", format!(r#""{M}/FindFolder""#).as_str())
            .match_body(Matcher::Regex(
                r#"DistinguishedFolderId Id="deleteditems""#.into(),
            ))
            .with_body(folder_list(&["deleted"]))
            .create();
        let root = server
            .mock("POST", "/EWS")
            .match_header("soapaction", format!(r#""{M}/FindFolder""#).as_str())
            .match_body(Matcher::Regex(
                r#"DistinguishedFolderId Id="msgfolderroot""#.into(),
            ))
            .with_body(folder_list(&["contacts", "deleted"]))
            .create();
        let find = server.mock("POST", "/EWS")
            .match_header("soapaction", format!(r#""{M}/FindItem""#).as_str())
            .match_body(Matcher::Regex(r#"<t:BaseShape>IdOnly</t:BaseShape></m:ItemShape>.*<t:FolderId Id="contacts"/>"#.into()))
            .with_body(xml(r#"<m:ResponseCode>NoError</m:ResponseCode><m:RootFolder IncludesLastItemInRange="true"><t:Items><t:Contact><t:ItemId Id="one"/></t:Contact><t:Contact><t:ItemId Id="two"/></t:Contact></t:Items></m:RootFolder>"#)).create();
        let get = server.mock("POST", "/EWS")
            .match_header("soapaction", format!(r#""{M}/GetItem""#).as_str())
            .match_body(Matcher::Regex(r#"contacts:EmailAddresses.*contacts:PhoneNumbers.*<t:ItemId Id="one"/><t:ItemId Id="two"/>"#.into()))
            .with_body(xml(r#"<m:GetItemResponseMessage><m:ResponseCode>NoError</m:ResponseCode><m:Items><t:Contact><t:ItemId Id="one"/><t:DisplayName>Alex</t:DisplayName><t:EmailAddresses><t:Entry Key="EmailAddress1">SMTP:alex@example.org</t:Entry></t:EmailAddresses></t:Contact></m:Items></m:GetItemResponseMessage><m:GetItemResponseMessage><m:ResponseCode>NoError</m:ResponseCode><m:Items><t:Contact><t:ItemId Id="two"/><t:DisplayName>Studio</t:DisplayName><t:CompanyName>Studio North</t:CompanyName><t:PhysicalAddresses><t:Entry Key="Business"><t:Street>Harbour Road 4</t:Street><t:City>Hamburg</t:City><t:PostalCode>20457</t:PostalCode></t:Entry></t:PhysicalAddresses><t:PhoneNumbers><t:Entry Key="BusinessPhone">+49 555 123</t:Entry></t:PhoneNumbers></t:Contact></m:Items></m:GetItemResponseMessage>"#)).create();
        let source = ExchangeServer {
            endpoint: format!("{}/EWS", server.url()).parse().unwrap(),
            username: "test".into(),
            password: "fixture".into(),
        };
        let contacts = source.address_book_contacts();
        deleted.assert();
        root.assert();
        find.assert();
        get.assert();
        let contacts = contacts.unwrap();
        assert_eq!(
            contacts[0].card.emails,
            [CardField::new("", "alex@example.org")]
        );
        assert_eq!(
            contacts[1].card.phones,
            [CardField::new("work", "+49 555 123")]
        );
        assert_eq!(contacts[1].card.organization, "Studio North");
        assert_eq!(
            contacts[1].card.addresses,
            [CardField::new("work", "Harbour Road 4\n20457 Hamburg")]
        );
    }
}
