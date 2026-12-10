//! iCloud calendar discovery and range queries with server-expanded recurring appointments.
use chrono::{DateTime, Local, TimeZone, Utc};
use icalendar::{
    Calendar, CalendarComponent, CalendarDateTime, Component, DatePerhapsTime, EventLike,
};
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
impl CalendarSource for CalDav {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
        let service_url = Url::parse(self.service.url()).map_err(service("CalDAV address"))?;
        let principal = self.href(
            &service_url,
            (DAV, "current-user-principal"),
            "<d:current-user-principal/>",
        )?;
        let home = self.href(
            &principal,
            (CAL, "calendar-home-set"),
            "<c:calendar-home-set/>",
        )?;
        let (base, xml) = self.properties(
            &home,
            "1",
            "<d:resourcetype/><c:supported-calendar-component-set/>",
        )?;
        let doc = Document::parse(&xml).map_err(service("CalDAV XML"))?;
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
            let url = destination(&base, child_href(collection).ok_or_else(invalid)?)?;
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
fn duration(e: &icalendar::Event) -> Result<Option<chrono::Duration>> {
    e.property_value("DURATION")
        .map(|v| {
            let span = v
                .parse::<iso8601::Duration>()
                .map_err(service("Appointment duration"))?;
            chrono::Duration::from_std(span.into()).map_err(service("Appointment duration"))
        })
        .transpose()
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
        let Some(start) = e.get_start() else { continue };
        let when = match (start, e.get_end()) {
            (DatePerhapsTime::Date(start), end) => When::AllDay {
                start,
                end: match end {
                    Some(DatePerhapsTime::Date(v)) => v,
                    _ => start
                        .checked_add_signed(duration(&e)?.unwrap_or(chrono::Duration::days(1)))
                        .ok_or_else(invalid)?,
                },
            },
            (DatePerhapsTime::DateTime(start), end) => {
                let utc = |v: CalendarDateTime| {
                    match v {
                        CalendarDateTime::Floating(d) => {
                            Local.from_local_datetime(&d).earliest().map(|d| d.to_utc())
                        }
                        _ => v.try_into_utc(),
                    }
                    .ok_or_else(invalid)
                };
                let start = utc(start)?;
                let end = match end {
                    Some(DatePerhapsTime::DateTime(v)) => utc(v)?,
                    _ => start
                        .checked_add_signed(duration(&e)?.unwrap_or(chrono::Duration::seconds(1)))
                        .ok_or_else(invalid)?,
                };
                When::Timed { start, end }
            }
        };
        let id = format!(
            "{calendar}|{}|{}",
            e.get_uid().unwrap_or_default(),
            e.property_value("RECURRENCE-ID")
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
    fn expanded_occurrences_have_distinct_ids() {
        let events=decode("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:weekly\r\nDTSTART:20260609T150000Z\r\nDTEND:20260609T160000Z\r\nSUMMARY:Review\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:weekly\r\nDTSTART:20260616T150000Z\r\nDTEND:20260616T160000Z\r\nSUMMARY:Review\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n","work").unwrap();
        assert_eq!(events.len(), 2);
        assert_ne!(events[0].id, events[1].id);
    }
}
