use super::*;
use mail_core::{AddressBookContact, CardField, CardList};
use std::collections::BTreeSet;

const CARD_FIELDS: &str = r#"<d:prop><ab:address-data><ab:prop name="VERSION"/><ab:prop name="UID"/><ab:prop name="FN"/><ab:prop name="N"/><ab:prop name="NICKNAME"/><ab:prop name="ORG"/><ab:prop name="TITLE"/><ab:prop name="BDAY"/><ab:prop name="EMAIL"/><ab:prop name="TEL"/><ab:prop name="ADR"/><ab:prop name="LABEL"/><ab:prop name="URL"/><ab:prop name="NOTE"/><ab:prop name="X-ABLABEL"/><ab:prop name="KIND"/><ab:prop name="X-ADDRESSBOOKSERVER-KIND"/></ab:address-data></d:prop>"#;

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
    let mut contact = AddressBookContact {
        id,
        ..Default::default()
    };
    let mut fallback = String::new();
    // Apple names a grouped field's label in a sibling `itemN.X-ABLabel` line.
    let mut labels = Vec::new();
    let mut grouped = Vec::new();
    // vCard 3.0 may give an address only as its formatted `LABEL`.
    let mut formatted = Vec::new();
    for line in lines.filter_map(content_line) {
        let card = &mut contact.card;
        let text = || decode_text(line.value);
        let (list, value) = match line.name.to_ascii_uppercase().as_str() {
            "KIND" | "X-ADDRESSBOOKSERVER-KIND" if line.value.eq_ignore_ascii_case("group") => {
                return None;
            }
            "FN" => {
                contact.name = text();
                continue;
            }
            // Structured N lists family name first. Use it when the formatted name is absent.
            "N" => {
                let parts = components(line.value, ';')
                    .into_iter()
                    .map(decode_text)
                    .collect::<Vec<_>>();
                fallback = [1, 2, 0]
                    .into_iter()
                    .filter_map(|i| parts.get(i))
                    .filter(|s| !s.is_empty())
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                continue;
            }
            "NICKNAME" => {
                card.nickname = decode_text(
                    components(line.value, ',')
                        .first()
                        .copied()
                        .unwrap_or_default(),
                );
                continue;
            }
            "ORG" => {
                card.organization = decode_text(
                    components(line.value, ';')
                        .first()
                        .copied()
                        .unwrap_or_default(),
                );
                continue;
            }
            "TITLE" => {
                card.title = text();
                continue;
            }
            "NOTE" => {
                card.note = text();
                continue;
            }
            "BDAY" => {
                card.birthday = mail_core::birthday(line.value);
                // Apple keeps a placeholder year for a birthday saved without one.
                if line.has_param("X-APPLE-OMIT-YEAR") && card.birthday.len() == 10 {
                    card.birthday = format!("-{}", &card.birthday[4..]);
                }
                continue;
            }
            "X-ABLABEL" => {
                if let Some(group) = line.group {
                    labels.push((group, apple_label(&text())));
                }
                continue;
            }
            "EMAIL" => (CardList::Email, text()),
            "TEL" => (
                CardList::Phone,
                text().trim_start_matches("tel:").to_owned(),
            ),
            "ADR" => (CardList::Address, postal_address(line.value)),
            "LABEL" => {
                formatted.push((line.group, CardField::typed(&line.kind(), text())));
                continue;
            }
            "URL" => (CardList::Website, text()),
            _ => continue,
        };
        let entries = card.list_mut(list);
        entries.push(CardField::typed(&line.kind(), value));
        if let Some(group) = line.group {
            grouped.push((group, list, entries.len() - 1));
        }
    }
    for (group, label) in labels {
        for (_, list, index) in grouped
            .iter()
            .filter(|(g, ..)| g.eq_ignore_ascii_case(group))
        {
            contact.card.list_mut(*list)[*index]
                .label
                .clone_from(&label);
        }
    }
    // A `LABEL` formats the `ADR` in its group, or else the one of the same type; one without
    // its `ADR` is kept.
    let types: Vec<_> = contact
        .card
        .addresses
        .iter()
        .map(|a| a.label.clone())
        .collect();
    let has_adr = |group: &str| {
        grouped
            .iter()
            .any(|(g, list, _)| matches!(list, CardList::Address) && g.eq_ignore_ascii_case(group))
    };
    let standalone: Vec<_> = formatted
        .into_iter()
        .filter(|(group, field)| match group {
            Some(group) => !has_adr(group),
            None => !types.contains(&field.label),
        })
        .map(|(_, field)| field)
        .collect();
    contact.card.addresses.extend(standalone);
    if contact.name.is_empty() {
        contact.name = fallback;
    }
    Some(contact)
}

/// Apple's built-in labels, such as `_$!<Mobile>!$_`, read as the app's; others as written.
fn apple_label(label: &str) -> String {
    match label
        .strip_prefix("_$!<")
        .and_then(|l| l.strip_suffix(">!$_"))
    {
        Some(builtin) => CardField::typed(builtin, "").label,
        None => label.to_owned(),
    }
}

/// A structured `ADR` value (post office box; extended; street; locality; region; postal code;
/// country) as the lines of the address.
fn postal_address(value: &str) -> String {
    let parts = components(value, ';');
    let part = |i: usize| parts.get(i).map_or_else(String::new, |p| decode_text(p));
    let town = [part(5), part(3)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    [part(0), part(1), part(2), town, part(4), part(6)]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A structured or list value's components: split on `separator`, but not where it's escaped
/// (`\;`, `\,`).
fn components(value: &str, separator: char) -> Vec<&str> {
    let mut parts = vec![];
    let (mut start, mut escaped) = (0, false);
    for (i, c) in value.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            _ if c == separator => {
                parts.push(&value[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&value[start..]);
    parts
}

/// One content line: `group.NAME;PARAM=...:value`.
struct Line<'a> {
    group: Option<&'a str>,
    name: &'a str,
    params: &'a str,
    value: &'a str,
}

impl Line<'_> {
    /// The line's types: every `TYPE` value and bare vCard 2.1 parameter, comma-separated.
    fn kind(&self) -> String {
        self.params
            .split(';')
            .filter(|p| !p.is_empty())
            .filter_map(|p| match p.split_once('=') {
                Some((key, value)) if key.eq_ignore_ascii_case("TYPE") => Some(value),
                Some(_) => None,
                None => Some(p),
            })
            .map(|v| v.trim_matches('"'))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn has_param(&self, name: &str) -> bool {
        self.params.split(';').any(|p| {
            p.split('=')
                .next()
                .is_some_and(|k| k.eq_ignore_ascii_case(name))
        })
    }
}

fn content_line(line: &str) -> Option<Line<'_>> {
    let mut quoted = false;
    let (colon, _) = line.char_indices().find(|&(_, ch)| {
        if ch == '"' {
            quoted = !quoted;
        }
        ch == ':' && !quoted
    })?;
    let (head, params) = line[..colon]
        .split_once(';')
        .unwrap_or((&line[..colon], ""));
    let (group, name) = match head.rsplit_once('.') {
        Some((group, name)) => (Some(group), name),
        None => (None, head),
    };
    Some(Line {
        group,
        name,
        params,
        value: line[colon + 1..].trim_end(),
    })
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
        assert_eq!(
            contacts[0].card.emails,
            [CardField::new("work", "alex@example.org")]
        );
        assert_eq!(
            contacts[1].card.phones,
            [CardField::new("work", "+49 555 123")]
        );
    }

    #[test]
    fn a_card_should_bring_its_work_birthday_addresses_links_notes_and_apple_labels() {
        let card = vcard(
            "/book/alex.vcf".into(),
            "BEGIN:VCARD\r
VERSION:3.0\r
FN:Alex Chen\r
NICKNAME:Lex,Al\r
ORG:Studio North;Editorial\r
TITLE:Photo editor\r
BDAY;X-APPLE-OMIT-YEAR=1604:1604-04-12\r
item1.TEL;type=pref:+49 555 1\r
item1.X-ABLabel:_$!<Mobile>!$_\r
item2.TEL:+49 555 2\r
item2.X-ABLabel:Studio\r
ADR;TYPE=HOME:;;Harbour Road 4\\nFlat 2;Hamburg;;20457;Germany\r
URL;TYPE=WORK:https://studio.example.org\r
NOTE:Prefers mornings\\, not Fridays\r
END:VCARD",
        )
        .unwrap();
        let c = card.card;
        assert_eq!(
            (
                c.nickname.as_str(),
                c.organization.as_str(),
                c.title.as_str()
            ),
            ("Lex", "Studio North", "Photo editor")
        );
        assert_eq!(c.birthday, "--04-12");
        assert_eq!(
            c.phones,
            [
                CardField::new("mobile", "+49 555 1"),
                CardField::new("Studio", "+49 555 2")
            ]
        );
        assert_eq!(
            c.addresses,
            [CardField::new(
                "home",
                "Harbour Road 4\nFlat 2\n20457 Hamburg\nGermany"
            )]
        );
        assert_eq!(
            c.urls,
            [CardField::new("work", "https://studio.example.org")]
        );
        assert_eq!(c.note, "Prefers mornings, not Fridays");
    }

    #[test]
    fn an_escaped_semicolon_should_stay_inside_its_address_line() {
        let card = vcard(
            "/book/sam.vcf".into(),
            "BEGIN:VCARD\r
VERSION:3.0\r
FN:Sam\r
ADR:;;10 Main St\\; Apt 2;Boston;MA;02101;USA\r
END:VCARD",
        )
        .unwrap();
        assert_eq!(
            card.card.addresses[0].value,
            "10 Main St; Apt 2\n02101 Boston\nMA\nUSA"
        );
    }

    #[test]
    fn an_address_given_only_as_a_label_should_be_kept() {
        let card = vcard(
            "/book/sam.vcf".into(),
            "BEGIN:VCARD\r
VERSION:3.0\r
FN:Sam\r
LABEL;TYPE=HOME:12 Main St\\nBoston MA 02110\r
END:VCARD",
        )
        .unwrap();
        assert_eq!(
            card.card.addresses,
            [CardField::new("home", "12 Main St\nBoston MA 02110")]
        );
    }

    #[test]
    fn a_label_for_another_place_than_the_structured_address_should_be_kept() {
        let card = vcard(
            "/book/sam.vcf".into(),
            "BEGIN:VCARD\r
VERSION:3.0\r
FN:Sam\r
ADR;TYPE=WORK:;;10 Work St;Boston;MA;02101;USA\r
LABEL;TYPE=WORK:10 Work St\\nBoston MA 02101\r
LABEL;TYPE=HOME:22 Home St\\nCambridge MA 02139\r
END:VCARD",
        )
        .unwrap();
        let places: Vec<_> = card
            .card
            .addresses
            .iter()
            .map(|a| a.label.as_str())
            .collect();
        assert_eq!(places, ["work", "home"]);
    }

    #[test]
    fn two_labels_of_the_same_type_should_both_be_kept() {
        let card = vcard(
            "/book/sam.vcf".into(),
            "BEGIN:VCARD\r
VERSION:3.0\r
FN:Sam\r
LABEL;TYPE=WORK:10 North St\r
LABEL;TYPE=WORK:22 South St\r
END:VCARD",
        )
        .unwrap();
        assert_eq!(card.card.addresses.len(), 2);
    }

    #[test]
    fn a_grouped_label_should_only_format_the_address_in_its_group() {
        let card = vcard(
            "/book/sam.vcf".into(),
            "BEGIN:VCARD\r
VERSION:3.0\r
FN:Sam\r
item1.ADR;TYPE=WORK:;;10 North St;Boston;MA;02101;USA\r
item1.LABEL;TYPE=WORK:10 North St\\nBoston MA 02101\r
item2.LABEL;TYPE=WORK:22 South St\\nBoston MA 02110\r
END:VCARD",
        )
        .unwrap();
        assert_eq!(card.card.addresses.len(), 2);
        assert_eq!(card.card.addresses[1].value, "22 South St\nBoston MA 02110");
    }

    #[test]
    fn a_nickname_with_an_escaped_comma_should_stay_whole() {
        let card = vcard(
            "/book/ace.vcf".into(),
            "BEGIN:VCARD\r
VERSION:3.0\r
FN:Ace\r
NICKNAME:Ace\\, Jr.,Junior\r
END:VCARD",
        )
        .unwrap();
        assert_eq!(card.card.nickname, "Ace, Jr.");
    }
}
