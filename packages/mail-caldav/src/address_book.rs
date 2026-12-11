use super::*;
use mail_core::AddressBookContact;
use std::collections::BTreeSet;

const CARD_FIELDS: &str = r#"<d:prop><ab:address-data><ab:prop name="VERSION"/><ab:prop name="UID"/><ab:prop name="FN"/><ab:prop name="N"/><ab:prop name="EMAIL"/><ab:prop name="TEL"/><ab:prop name="KIND"/><ab:prop name="X-ADDRESSBOOKSERVER-KIND"/></ab:address-data></d:prop>"#;

impl CalDav {
    pub fn address_book_contacts(&self) -> Result<Vec<AddressBookContact>> {
        let host = match self.service {
            Service::ICloud => "https://contacts.icloud.com/",
            Service::Fastmail => "https://carddav.fastmail.com/",
        };
        let base = Url::parse(host).map_err(service("CardDAV address"))?;
        let principal = self.href(
            &base,
            (DAV, "current-user-principal"),
            "<d:current-user-principal/>",
        )?;
        let (base, xml) = self.properties(&principal, "0", "<ab:addressbook-home-set/>")?;
        let doc = multistatus(&xml)?;
        let homes: BTreeSet<_> = responses(&doc)
            .flat_map(properties)
            .filter(|n| n.has_tag_name((CARD, "addressbook-home-set")))
            .flat_map(|node| node.children().filter(|n| n.has_tag_name((DAV, "href"))))
            .filter_map(|n| n.text())
            .map(|href| destination(&base, href))
            .collect::<Result<_>>()?;
        if homes.is_empty() {
            return Err(invalid());
        }
        let mut books = BTreeSet::new();
        for home in homes {
            let (base, xml) = self.properties(&home, "1", "<d:resourcetype/>")?;
            let doc = multistatus(&xml)?;
            for response in responses(&doc) {
                if properties(response).any(|n| {
                    n.has_tag_name((DAV, "resourcetype"))
                        && n.children()
                            .any(|kind| kind.has_tag_name((CARD, "addressbook")))
                }) {
                    books.insert(destination(
                        &base,
                        child_href(response).ok_or_else(invalid)?,
                    )?);
                }
            }
        }
        let mut contacts = Vec::new();
        for book in books {
            let (base, xml) = self.properties(&book, "1", "<d:resourcetype/>")?;
            let cards = card_paths(&base, &xml)?;
            for batch in cards.chunks(100) {
                let (base, xml) = self.request(b"REPORT", &base, "0", &multiget(batch))?;
                contacts.extend(decode_book(&base, &xml)?);
            }
        }
        Ok(contacts)
    }
}

fn card_paths(base: &Url, xml: &str) -> Result<Vec<String>> {
    let doc = multistatus(xml)?;
    let mut paths = Vec::new();
    for response in responses(&doc) {
        let href = child_href(response).ok_or_else(invalid)?;
        let url = destination(base, href)?;
        if url.path().trim_end_matches('/') == base.path().trim_end_matches('/') {
            continue;
        }
        let resource = properties(response)
            .find(|n| n.has_tag_name((DAV, "resourcetype")))
            .ok_or_else(invalid)?;
        if !resource
            .children()
            .any(|n| n.has_tag_name((DAV, "collection")))
        {
            paths.push(url.path().to_owned());
        }
    }
    Ok(paths)
}

fn multiget(paths: &[String]) -> String {
    use std::fmt::Write as _;
    let mut report =
        format!(r#"<ab:addressbook-multiget xmlns:d="{DAV}" xmlns:ab="{CARD}">{CARD_FIELDS}"#);
    for path in paths {
        let href = path
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let _ = write!(report, "<d:href>{href}</d:href>");
    }
    report.push_str("</ab:addressbook-multiget>");
    report
}

fn decode_book(base: &Url, xml: &str) -> Result<Vec<AddressBookContact>> {
    let doc = multistatus(xml)?;
    let mut contacts = Vec::new();
    for response in responses(&doc) {
        if let Some(status) = child(response, "status") {
            match status.split_whitespace().nth(1) {
                Some("404") => continue,
                _ if !successful(status) => return Err(invalid()),
                _ => {}
            }
        }
        let Some(data) = properties(response)
            .find(|n| n.has_tag_name((CARD, "address-data")))
            .and_then(|n| n.text())
        else {
            continue;
        };
        let url = destination(base, child_href(response).ok_or_else(invalid)?)?;
        contacts.extend(vcard(url.path().into(), data));
    }
    Ok(contacts)
}

fn vcard(id: String, data: &str) -> Option<AddressBookContact> {
    let data = icalendar::parser::unfold(data);
    let mut lines = data.trim().lines();
    if !lines
        .next()
        .is_some_and(|line| line.trim_end().eq_ignore_ascii_case("BEGIN:VCARD"))
        || !lines
            .next_back()
            .is_some_and(|line| line.trim_end().eq_ignore_ascii_case("END:VCARD"))
    {
        return None;
    }
    let mut card = AddressBookContact {
        id,
        ..Default::default()
    };
    let mut fallback = String::new();
    for (name, value) in lines.filter_map(content_line) {
        if (name.eq_ignore_ascii_case("KIND")
            || name.eq_ignore_ascii_case("X-ADDRESSBOOKSERVER-KIND"))
            && value.eq_ignore_ascii_case("group")
        {
            return None;
        }
        if name.eq_ignore_ascii_case("FN") {
            card.name = decode_text(value);
        } else if name.eq_ignore_ascii_case("N") {
            // Structured N lists family name first. Use it when the formatted name is absent.
            let parts = value.split(';').map(decode_text).collect::<Vec<_>>();
            fallback = [1, 2, 0]
                .into_iter()
                .filter_map(|i| parts.get(i))
                .filter(|s| !s.is_empty())
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" ");
        } else if name.eq_ignore_ascii_case("EMAIL") {
            card.emails.push(decode_text(value));
        } else if name.eq_ignore_ascii_case("TEL") {
            card.phones
                .push(decode_text(value).trim_start_matches("tel:").to_owned());
        }
    }
    if card.name.is_empty() {
        card.name = fallback;
    }
    Some(card)
}

fn content_line(line: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    let (colon, _) = line.char_indices().find(|&(_, ch)| {
        if ch == '"' {
            quoted = !quoted;
        }
        ch == ':' && !quoted
    })?;
    let name = line[..colon].split(';').next()?.rsplit('.').next()?;
    Some((name, line[colon + 1..].trim_end()))
}

fn decode_text(value: &str) -> String {
    icalendar::parser::ParseString::from(value)
        .unescape_text()
        .as_str()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_book_should_list_card_members_and_escape_the_multiget_paths() {
        let base = Url::parse("https://p09-contacts.icloud.com/book/").unwrap();
        let xml = r#"<d:multistatus xmlns:d="DAV:">
<d:response><d:href>/book/</d:href><d:propstat><d:status>HTTP/1.1 200 OK</d:status><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat></d:response>
<d:response><d:href>/book/a&amp;b.vcf</d:href><d:propstat><d:status>HTTP/1.1 200 OK</d:status><d:prop><d:resourcetype/></d:prop></d:propstat></d:response>
</d:multistatus>"#;
        let paths = card_paths(&base, xml).unwrap();
        assert_eq!(paths, ["/book/a&b.vcf"]);
        let request = Document::parse(&multiget(&paths))
            .map(|doc| child_href(doc.root_element()).unwrap().to_owned())
            .unwrap();
        assert_eq!(request, paths[0]);
    }

    #[test]
    fn address_book_reads_folded_cards_with_grouped_emails_and_phone_only_entries() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:ab="urn:ietf:params:xml:ns:carddav">
<d:response><d:href>/home/book/alex.vcf</d:href><d:propstat><d:status>HTTP/1.1 200 OK</d:status><d:prop><ab:address-data>BEGIN:VCARD
VERSION:3.0
FN:Alex\, Example
item1.EMAIL;TYPE="work:office":alex@
 example.org
END:VCARD
</ab:address-data></d:prop></d:propstat></d:response>
<d:response><d:href>/home/book/phone.vcf</d:href><d:propstat><d:status>HTTP/1.1 200 OK</d:status><d:prop><ab:address-data>BEGIN:VCARD
VERSION:3.0
FN:Studio
TEL;TYPE=WORK:+49 555 123
END:VCARD
</ab:address-data></d:prop></d:propstat></d:response>
<d:response><d:href>/home/book/stale.vcf</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>
<d:response><d:href>/home/book/bad.vcf</d:href><d:propstat><d:status>HTTP/1.1 200 OK</d:status><d:prop><ab:address-data>Malformed vCard</ab:address-data></d:prop></d:propstat></d:response>
</d:multistatus>"#;
        let base = Url::parse("https://p09-contacts.icloud.com/home/book/").unwrap();
        let contacts = decode_book(&base, xml).unwrap();
        assert_eq!(contacts.len(), 2);
        assert_eq!(contacts[0].name, "Alex, Example");
        assert_eq!(contacts[0].emails, ["alex@example.org"]);
        assert_eq!(contacts[1].phones, ["+49 555 123"]);
    }
}
