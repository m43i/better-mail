//! iCloud calendar discovery and range queries with server-expanded recurring appointments.
use chrono::{DateTime, Utc};
use icalendar::{Calendar, CalendarComponent, Component, EventLike};
use mail_core::{MailError, Result, calendar::*, service};
use reqwest::{Method, blocking::Client};
use roxmltree::{Document, Node};
use std::time::Duration;
use url::Url;
const DAV: &str = "DAV:";
const CAL: &str = "urn:ietf:params:xml:ns:caldav";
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
                    Method::from_bytes(method).map_err(service("CalDAV method"))?,
                    url.clone(),
                )
                .basic_auth(&self.user, Some(&self.password))
                .header("Depth", depth)
                .header("Content-Type", "application/xml; charset=utf-8")
                .body(body.to_owned())
                .send()
                .map_err(|e| service("CalDAV connection")(e.without_url()))?;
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
                return Err(service("CalDAV")(res.status()));
            }
            return Ok((url, res.text().map_err(service("Calendar response"))?));
        }
        Err(invalid())
    }
    fn properties(&self, url: &Url, depth: &str, props: &str) -> Result<(Url, String)> {
        self.request(b"PROPFIND",url,depth,&format!(r#"<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop>{props}</d:prop></d:propfind>"#))
    }
    fn href(&self, url: &Url, prop: (&str, &str), query: &str) -> Result<Url> {
        let (base, xml) = self.properties(url, "0", query)?;
        let doc = Document::parse(&xml).map_err(service("CalDAV XML"))?;
        let href = doc
            .descendants()
            .find(|n| n.has_tag_name(prop))
            .and_then(child_href)
            .ok_or_else(invalid)?;
        destination(&base, href)
    }
}
fn invalid() -> MailError {
    MailError::Invalid("Unexpected CalDAV response.".into())
}
fn child_href<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name((DAV, "href")))?
        .text()
}
fn destination(base: &Url, href: &str) -> Result<Url> {
    let url = base.join(href).map_err(service("CalDAV address"))?;
    let host = url.host_str().unwrap_or_default();
    let shard = host
        .strip_prefix('p')
        .and_then(|h| h.strip_suffix("-caldav.icloud.com"))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if url.scheme() != "https"
        || url.port_or_known_default() != Some(443)
        || !url.username().is_empty()
        || url.password().is_some()
        || !(url.origin() == base.origin()
            || ((base.host_str() == Some("caldav.icloud.com")
                || base
                    .host_str()
                    .is_some_and(|h| h.ends_with("-caldav.icloud.com")))
                && (host == "caldav.icloud.com" || shard)))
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
        let home = self.href(
            principal,
            (CAL, "calendar-home-set"),
            "<c:calendar-home-set/>",
        )?;
        let (base, xml) = self.properties(
            &home,
            "1",
            "<d:resourcetype/><c:supported-calendar-component-set/><d:current-user-privilege-set/><d:owner/>",
        )?;
        let doc = Document::parse(&xml).map_err(service("CalDAV XML"))?;
        let mut urls = Vec::new();
        for collection in doc.descendants().filter(|n| {
            n.has_tag_name((DAV, "response"))
                && n.descendants().any(|c| c.has_tag_name((CAL, "calendar")))
        }) {
            if let Some(types) = collection
                .descendants()
                .find(|n| n.has_tag_name((CAL, "supported-calendar-component-set")))
                && !types
                    .children()
                    .any(|c| c.attribute("name") == Some("VEVENT"))
            {
                continue;
            }
            if owned_writable {
                let owner = collection
                    .descendants()
                    .find(|c| c.has_tag_name((DAV, "owner")))
                    .and_then(child_href);
                let owned = owner
                    .and_then(|href| destination(&base, href).ok())
                    .is_some_and(|url| {
                        url.path().trim_end_matches('/') == principal.path().trim_end_matches('/')
                    });
                let bind = collection
                    .descendants()
                    .filter(|n| n.has_tag_name((DAV, "privilege")))
                    .flat_map(|n| n.children())
                    .any(|n| {
                        ["bind", "write", "all"]
                            .iter()
                            .any(|key| n.has_tag_name((DAV, *key)))
                    });
                if !owned || !bind {
                    continue;
                }
            }
            let url = destination(&base, child_href(collection).ok_or_else(invalid)?)?;
            urls.push(url);
        }
        Ok(urls)
    }
}
impl CalendarSource for CalDav {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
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
        let mut events = vec![];
        for url in self.collections()? {
            let (_, response) = self.request(b"REPORT", &url, "1", &query)?;
            let data = Document::parse(&response).map_err(service("CalDAV XML"))?;
            for ics in data
                .descendants()
                .filter(|n| n.has_tag_name((CAL, "calendar-data")))
                .filter_map(|n| n.text())
            {
                events.extend(
                    decode(ics, url.path())?
                        .into_iter()
                        .filter(|e| range.contains(e)),
                );
            }
        }
        Ok(events)
    }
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
            id,
            title: e.get_summary().unwrap_or_default().into(),
            location: e.get_location().unwrap_or_default().into(),
            when,
        });
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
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

mod invitations;
mod resource;
mod write;
