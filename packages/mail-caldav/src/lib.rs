//! CalDAV calendars and CardDAV address books for iCloud and Fastmail.
use chrono::{DateTime, Utc};
use icalendar::{Calendar, CalendarComponent, Component, EventLike};
use mail_core::{MailError, Result, calendar::*, service};
use reqwest::{Method, blocking::Client};
use roxmltree::{Document, Node};
use std::time::Duration;
use url::Url;
const DAV: &str = "DAV:";
const CAL: &str = "urn:ietf:params:xml:ns:caldav";
const CARD: &str = "urn:ietf:params:xml:ns:carddav";
const APPLE: &str = "http://apple.com/ns/ical/";
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Service {
    ICloud,
    Fastmail,
}
impl Service {
    pub fn from_imap(host: &str) -> Option<Self> {
        if host.eq_ignore_ascii_case("imap.mail.me.com") {
            Some(Self::ICloud)
        } else if host.eq_ignore_ascii_case("imap.fastmail.com") {
            Some(Self::Fastmail)
        } else {
            None
        }
    }
    fn url(self) -> &'static str {
        match self {
            Self::ICloud => "https://caldav.icloud.com/",
            Self::Fastmail => "https://caldav.fastmail.com/",
        }
    }
}
pub struct CalDav {
    service: Service,
    client: Client,
    user: String,
    password: String,
}
impl CalDav {
    pub fn new(provider: Service, user: String, password: String) -> Result<Self> {
        Ok(Self {
            service: provider,
            client: Client::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(20))
                .build()
                .map_err(service("CalDAV"))?,
            user,
            password,
        })
    }
    fn request(&self, method: &[u8], url: &Url, depth: &str, body: &str) -> Result<(Url, String)> {
        let mut url = url.clone();
        for _ in 0..5 {
            let res = self
                .client
                .request(
                    Method::from_bytes(method).map_err(service("DAV method"))?,
                    url.clone(),
                )
                .basic_auth(&self.user, Some(&self.password))
                .header("Depth", depth)
                .header("Content-Type", "application/xml; charset=utf-8")
                .body(body.to_owned())
                .send()
                .map_err(|e| service("DAV connection")(e.without_url()))?;
            if res.status().is_redirection() {
                url = destination(
                    &url,
                    res.headers()
                        .get("Location")
                        .and_then(|v| v.to_str().ok())
                        .ok_or_else(invalid)?,
                )?;
                continue;
            }
            if !res.status().is_success() {
                return Err(service("DAV")(res.status()));
            }
            return Ok((url, res.text().map_err(service("DAV response"))?));
        }
        Err(invalid())
    }
    fn properties(&self, url: &Url, depth: &str, props: &str) -> Result<(Url, String)> {
        self.request(b"PROPFIND",url,depth,&format!(r#"<d:propfind xmlns:d="DAV:" xmlns:c="{CAL}" xmlns:ab="{CARD}" xmlns:a="{APPLE}"><d:prop>{props}</d:prop></d:propfind>"#))
    }
    fn href(&self, url: &Url, prop: (&str, &str), query: &str) -> Result<Url> {
        let (base, xml) = self.properties(url, "0", query)?;
        let doc = multistatus(&xml)?;
        let href = responses(&doc)
            .flat_map(properties)
            .find(|n| n.has_tag_name(prop))
            .and_then(child_href)
            .ok_or_else(invalid)?;
        destination(&base, href)
    }
}
fn invalid() -> MailError {
    MailError::Invalid("Unexpected DAV response.".into())
}
fn child_href<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    child(node, "href")
}
fn child<'a>(node: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    node.children().find(|n| n.has_tag_name((DAV, tag)))?.text()
}
fn multistatus(xml: &str) -> Result<Document<'_>> {
    let doc = Document::parse(xml).map_err(|_| invalid())?;
    if !doc.root_element().has_tag_name((DAV, "multistatus")) {
        return Err(invalid());
    }
    Ok(doc)
}

fn responses<'a, 'input>(doc: &'a Document<'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    doc.root_element()
        .children()
        .filter(|n| n.has_tag_name((DAV, "response")))
}
fn successful(status: &str) -> bool {
    status
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse::<u16>().ok())
        .is_some_and(|code| (200..300).contains(&code))
}
fn properties<'a, 'input>(response: Node<'a, 'input>) -> impl Iterator<Item = Node<'a, 'input>> {
    response
        .children()
        .filter(|n| {
            n.has_tag_name((DAV, "propstat")) && child(*n, "status").is_some_and(successful)
        })
        .flat_map(|n| n.children().filter(|p| p.has_tag_name((DAV, "prop"))))
        .flat_map(|p| p.children().filter(Node::is_element))
}

fn apple_dav_host(host: &str, service: &str) -> bool {
    let Some(prefix) = host.strip_suffix(".icloud.com") else {
        return false;
    };
    prefix == service
        || prefix
            .strip_prefix('p')
            .and_then(|shard| shard.split_once('-'))
            .is_some_and(|(id, name)| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) && name == service
            })
}
fn destination(base: &Url, href: &str) -> Result<Url> {
    let url = base.join(href.trim()).map_err(service("DAV address"))?;
    let host = url.host_str().unwrap_or_default();
    let base_host = base.host_str().unwrap_or_default();
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || !(url.origin() == base.origin()
            || ["caldav", "contacts"]
                .into_iter()
                .any(|name| apple_dav_host(base_host, name) && apple_dav_host(host, name)))
    {
        return Err(invalid());
    }
    Ok(url)
}

impl CalDav {
    fn principal(&self) -> Result<Url> {
        let base = Url::parse(self.service.url()).map_err(service("CalDAV address"))?;
        self.href(
            &base,
            (DAV, "current-user-principal"),
            "<d:current-user-principal/>",
        )
    }

    fn collections(&self) -> Result<Vec<Url>> {
        self.calendar_collections(&self.principal()?, false)
    }

    fn calendar_collections(&self, principal: &Url, owned_writable: bool) -> Result<Vec<Url>> {
        Ok(self
            .discover_calendars(principal, owned_writable)?
            .into_iter()
            .map(|(url, _)| url)
            .collect())
    }

    fn discover_calendars(
        &self,
        principal: &Url,
        owned_writable: bool,
    ) -> Result<Vec<(Url, CalendarCollection)>> {
        let home = self.href(
            principal,
            (CAL, "calendar-home-set"),
            "<c:calendar-home-set/>",
        )?;
        let (base, xml) = self.properties(
            &home,
            "1",
            "<d:resourcetype/><d:displayname/><a:calendar-color/><c:supported-calendar-component-set/><d:current-user-privilege-set/><d:owner/>",
        )?;
        calendar_collections(&base, principal, &xml, owned_writable)
    }
}

fn calendar_collections(
    base: &Url,
    principal: &Url,
    xml: &str,
    owned_writable: bool,
) -> Result<Vec<(Url, CalendarCollection)>> {
    let doc = multistatus(xml)?;
    let mut calendars = Vec::new();
    for response in responses(&doc) {
        let prop = |tag| properties(response).find(|n| n.has_tag_name(tag));
        if !prop((DAV, "resourcetype"))
            .is_some_and(|n| n.children().any(|c| c.has_tag_name((CAL, "calendar"))))
        {
            continue;
        }
        if let Some(types) = prop((CAL, "supported-calendar-component-set"))
            && !types
                .children()
                .any(|c| c.has_tag_name((CAL, "comp")) && c.attribute("name") == Some("VEVENT"))
        {
            continue;
        }
        let privileges = prop((DAV, "current-user-privilege-set"))
            .into_iter()
            .flat_map(|n| n.descendants())
            .filter(|n| n.has_tag_name((DAV, "privilege")))
            .flat_map(|n| n.children());
        let allows = |keys: &[&str]| {
            privileges
                .clone()
                .any(|n| keys.iter().any(|key| n.has_tag_name((DAV, *key))))
        };
        let owned = prop((DAV, "owner"))
            .and_then(child_href)
            .and_then(|href| destination(base, href).ok())
            .is_some_and(|url| {
                url.path().trim_end_matches('/') == principal.path().trim_end_matches('/')
            });
        if owned_writable && (!owned || !allows(&["bind", "write", "all"])) {
            continue;
        }
        let url = destination(base, child_href(response).ok_or_else(invalid)?)?;
        let collection = CalendarCollection {
            id: url.path().trim_end_matches('/').to_owned(),
            name: prop((DAV, "displayname"))
                .and_then(|n| n.text())
                .unwrap_or_default()
                .trim()
                .to_owned(),
            color: prop((APPLE, "calendar-color"))
                .and_then(|n| n.text())
                .map(|s| s.trim().to_owned()),
            writable: if prop((DAV, "current-user-privilege-set")).is_some() {
                allows(&["write-content", "write", "all"])
            } else {
                owned
            },
            // Adding an appointment adds a resource to the collection: RFC 3744 `bind`. Without
            // the privilege set, owning the collection doesn't say.
            creatable: prop((DAV, "current-user-privilege-set"))
                .is_some()
                .then(|| allows(&["bind", "write", "all"])),
        };
        calendars.push((url, collection));
    }
    Ok(calendars)
}

impl CalendarSource for CalDav {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
        Ok(self.agenda(range)?.events)
    }

    fn agenda(&self, range: DateRange) -> Result<CalendarAgenda> {
        let (a, b) = range.bounds()?;
        let format = |v: &str| {
            DateTime::parse_from_rfc3339(v)
                .map(|d| d.with_timezone(&Utc).format("%Y%m%dT%H%M%SZ").to_string())
                .map_err(service("Calendar range"))
        };
        let (a, b) = (format(&a)?, format(&b)?);
        let query = format!(
            r#"<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><c:calendar-data><c:expand start="{a}" end="{b}"/></c:calendar-data></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VEVENT"><c:time-range start="{a}" end="{b}"/></c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#
        );
        let mut agenda = CalendarAgenda::default();
        for (url, collection) in self.discover_calendars(&self.principal()?, false)? {
            let events = self
                .request(b"REPORT", &url, "1", &query)
                .and_then(|(_, response)| calendar_events(url.path(), &response, range));
            agenda.add_collection(collection, events);
        }
        Ok(agenda)
    }
}
fn calendar_events(path: &str, response: &str, range: DateRange) -> Result<Vec<Appointment>> {
    let data = multistatus(response)?;
    let mut events = Vec::new();
    for response in responses(&data) {
        let Some(ics) = properties(response)
            .find(|n| n.has_tag_name((CAL, "calendar-data")))
            .and_then(|n| n.text())
        else {
            continue;
        };
        events.extend(decode(ics, path)?.into_iter().filter(|e| range.contains(e)));
    }
    Ok(events)
}
fn decode(ics: &str, calendar: &str) -> Result<Vec<Appointment>> {
    let cal = ics.parse::<Calendar>().map_err(service("iCalendar"))?;
    let mut result = vec![];
    for component in cal.components {
        let CalendarComponent::Event(e) = component else {
            continue;
        };
        if e.property_value("STATUS") == Some("CANCELLED") {
            continue;
        }
        let Some(when) = mail_core::invitations::event_time(&e)? else {
            continue;
        };
        let id = format!(
            "{calendar}|{}|{}",
            e.get_uid().unwrap_or_default(),
            e.property_value("RECURRENCE-ID")
                .or_else(|| e.property_value(write::INITIAL_START))
                .unwrap_or(e.property_value("DTSTART").unwrap_or_default())
        );
        result.push(Appointment {
            calendar_id: Some(calendar.trim_end_matches('/').to_owned()),
            id,
            title: e.get_summary().unwrap_or_default().into(),
            location: e.get_location().unwrap_or_default().into(),
            scheduling: mail_core::calendar::Scheduling::from_ical(&e),
            meeting: mail_core::calendar::ical_meeting_link(&e),
            when,
        });
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovery_should_keep_named_calendars_and_their_colors_even_when_empty() {
        let home = Url::parse("https://p09-caldav.icloud.com/123/calendars/").unwrap();
        let xml = r##"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/">
<d:response><d:href>/123/calendars/work/</d:href>
<d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar/></d:resourcetype><d:displayname>Work &amp; travel</d:displayname><a:calendar-color>#3072FAFF</a:calendar-color></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
</d:response>
<d:response><d:href>/123/calendars/personal/</d:href>
<d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype><d:displayname>Personal</d:displayname><a:calendar-color>#C46237FF</a:calendar-color></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
</d:response>
<d:response><d:href>/123/calendars/tasks/</d:href>
<d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype><c:supported-calendar-component-set><c:comp name="VTODO"/></c:supported-calendar-component-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
</d:response></d:multistatus>"##;
        let found = calendar_collections(&home, &home, xml, false).unwrap();
        let calendars = found
            .iter()
            .map(|(_, c)| (c.id.as_str(), c.name.as_str(), c.color.as_deref()))
            .collect::<Vec<_>>();
        assert_eq!(
            calendars,
            [
                ("/123/calendars/work", "Work & travel", Some("#3072FAFF")),
                ("/123/calendars/personal", "Personal", Some("#C46237FF")),
            ]
        );
    }

    #[test]
    fn only_calendars_that_grant_bind_should_accept_new_appointments() {
        let home = Url::parse("https://dav.example/1/calendars/").unwrap();
        let shared = |name: &str, privilege: &str| {
            format!(
                r#"<d:response><d:href>/1/calendars/{name}/</d:href><d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype><d:current-user-privilege-set><d:privilege><d:read/></d:privilege><d:privilege><d:{privilege}/></d:privilege></d:current-user-privilege-set></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"#
            )
        };
        let xml = format!(
            r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">{}{}</d:multistatus>"#,
            shared("edit", "write-content"),
            shared("add", "bind")
        );
        let found = calendar_collections(&home, &home, &xml, false).unwrap();
        let permissions = found
            .iter()
            .map(|(_, c)| (c.name.is_empty(), c.writable, c.accepts_new()))
            .collect::<Vec<_>>();
        assert_eq!(permissions, [(true, true, false), (true, false, true)]);
    }

    #[test]
    fn an_owned_calendar_without_its_privileges_should_leave_creation_unknown() {
        let principal = Url::parse("https://dav.example/1/principal/").unwrap();
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:response><d:href>/1/calendars/home/</d:href><d:propstat><d:prop><d:resourcetype><c:calendar/></d:resourcetype><d:owner><d:href>/1/principal/</d:href></d:owner></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>"#;
        let found = calendar_collections(&principal, &principal, xml, false).unwrap();
        assert!(found[0].1.writable);
        assert_eq!(found[0].1.creatable, None);
    }

    #[test]
    fn address_book_discovery_should_only_accept_icloud_contacts_hosts() {
        let base = Url::parse("https://contacts.icloud.com/").unwrap();
        assert!(destination(&base, "https://p09-contacts.icloud.com/123/").is_ok());
        assert!(destination(&base, "https://p09-caldav.icloud.com/123/").is_err());
        assert!(destination(&base, "https://p09-contacts.icloud.com.example.net/123/").is_err());
    }

    #[test]
    fn discovery_only_accepts_apple_calendar_shards() {
        let base = Url::parse("https://caldav.icloud.com/").unwrap();
        assert!(destination(&base, "https://p09-caldav.icloud.com/123/").is_ok());
        assert!(destination(&base, "https://p09-caldav.icloud.com.example.net/").is_err());
    }
    #[test]
    fn windows_zone_invitations_use_the_offset_on_the_event_date() {
        for (day, offset) in [("20260715", 2), ("20261215", 1)] {
            let ics = format!(
                "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:meeting\r\nDTSTART;TZID=W. Europe Standard Time:{day}T100000\r\nDTEND;TZID=W. Europe Standard Time:{day}T110000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
            );
            let events = decode(&ics, "work").unwrap();
            let When::Timed { start, end } = events[0].when else {
                panic!("expected a timed appointment")
            };
            assert_eq!(chrono::Timelike::hour(&start), 10 - offset);
            assert_eq!(end - start, chrono::Duration::hours(1));
        }
    }
    #[test]
    fn expanded_occurrences_have_distinct_ids() {
        let events=decode("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:weekly\r\nDTSTART:20260609T150000Z\r\nDTEND:20260609T160000Z\r\nSUMMARY:Review\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:weekly\r\nDTSTART:20260616T150000Z\r\nDTEND:20260616T160000Z\r\nSUMMARY:Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n","work").unwrap();
        assert_eq!(events.len(), 2);
        assert_ne!(events[0].id, events[1].id);
    }
}

mod address_book;
mod invitations;
mod resource;
mod write;
