//! Meeting links: the address an appointment is joined at online, from the provider's
//! conference data or recognised in its location or notes.
use super::Appointment;
use url::Url;

/// The conferencing service a meeting link opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetingService {
    GoogleMeet,
    Zoom,
    Teams,
    Webex,
    Jitsi,
    Whereby,
    FaceTime,
    GoTo,
    BigBlueButton,
    Discord,
    /// A web address the appointment is held at, by a service not recognised.
    Other,
}

/// An appointment's meeting link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeetingLink {
    pub url: String,
    pub service: MeetingService,
}

/// A BigBlueButton room on any server: Greenlight's `/b/abc-def-ghi` and
/// `/rooms/abc-def-ghi/join`, the API's `/bigbluebutton/api/join`, or a host named for it.
fn big_blue_button(host: &str, url: &Url) -> bool {
    let room = |id: &str| {
        let parts: Vec<&str> = id.split('-').collect();
        parts.len() >= 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.chars().all(char::is_alphanumeric))
    };
    let segments: Vec<&str> = url
        .path_segments()
        .map_or(vec![], |s| s.filter(|p| !p.is_empty()).collect());
    let named = host
        .split('.')
        .any(|label| label == "bbb" || label.starts_with("bigbluebutton"));
    named
        || matches!(segments.as_slice(), ["b", id] if room(id))
        || matches!(segments.as_slice(), ["rooms", id, "join"] if room(id))
        || segments.first() == Some(&"bigbluebutton")
}

fn service(url: &Url) -> Option<MeetingService> {
    let host = url.host_str()?.to_ascii_lowercase();
    let on = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));
    // Self-hosted Jitsi lives on any domain, usually on a host named for it.
    let jitsi_host = host.split('.').any(|label| label.starts_with("jitsi"));
    let discord = host == "discord.gg"
        || (on("discord.com") || on("discordapp.com"))
            && url
                .path_segments()
                .and_then(|mut s| s.next())
                .is_some_and(|first| matches!(first, "channels" | "events" | "invite"));
    Some(if host == "meet.google.com" {
        MeetingService::GoogleMeet
    } else if on("zoom.us") || on("zoomgov.com") {
        MeetingService::Zoom
    } else if host == "teams.microsoft.com" || host == "teams.live.com" {
        MeetingService::Teams
    } else if on("webex.com") {
        MeetingService::Webex
    } else if host == "meet.jit.si" || host == "8x8.vc" || jitsi_host {
        MeetingService::Jitsi
    } else if on("whereby.com") {
        MeetingService::Whereby
    } else if host == "facetime.apple.com" {
        MeetingService::FaceTime
    } else if on("gotomeeting.com") || host == "meet.goto.com" {
        MeetingService::GoTo
    } else if discord {
        MeetingService::Discord
    } else if big_blue_button(&host, url) {
        MeetingService::BigBlueButton
    } else {
        return None;
    })
}

fn web(text: &str) -> Option<Url> {
    Url::parse(text)
        .ok()
        .filter(|u| matches!(u.scheme(), "https" | "http") && u.host_str().is_some())
}

/// The web addresses in free text and where each stands, including ones typed without a
/// scheme ("meet.google.com/abc-defg-hij"), which read as https.
pub fn web_links(text: &str) -> Vec<(std::ops::Range<usize>, Url)> {
    let mut finder = linkify::LinkFinder::new();
    finder
        .kinds(&[linkify::LinkKind::Url])
        .url_must_have_scheme(false);
    finder
        .links(text)
        .filter_map(|link| {
            let typed = link.as_str();
            let url = web(typed).or_else(|| {
                (!typed.contains("://"))
                    .then(|| web(&format!("https://{typed}")))
                    .flatten()
            })?;
            Some((link.start()..link.end(), url))
        })
        .collect()
}

/// The first link to a recognised conferencing service in free text, such as a location or
/// an invitation's notes.
pub fn find_meeting_link(text: &str) -> Option<MeetingLink> {
    web_links(text)
        .into_iter()
        .map(|(_, url)| url)
        .find_map(|url| {
            Some(MeetingLink {
                service: service(&url)?,
                url: url.into(),
            })
        })
}

/// The conference an iCalendar event names: the properties Google and Microsoft add for it,
/// then a conferencing link in its notes. Its location is read on its own.
pub fn ical_meeting_link(event: &icalendar::Event) -> Option<String> {
    use icalendar::Component;
    const CONFERENCE: [&str; 4] = [
        "X-GOOGLE-CONFERENCE",
        "X-MICROSOFT-SKYPETEAMSMEETINGURL",
        "X-MICROSOFT-ONLINEMEETINGCONFLINK",
        "CONFERENCE",
    ];
    CONFERENCE
        .iter()
        .filter_map(|name| event.property_value(name))
        .find_map(MeetingLink::from_provider)
        .or_else(|| find_meeting_link(event.property_value("DESCRIPTION")?))
        .map(|link| link.url)
}

impl MeetingLink {
    /// A link the provider names as the appointment's conference: recognised when it can be,
    /// and joined either way.
    pub fn from_provider(url: &str) -> Option<Self> {
        let url = web(url.trim())?;
        Some(Self {
            service: service(&url).unwrap_or(MeetingService::Other),
            url: url.into(),
        })
    }
}

impl Appointment {
    /// Where the appointment is joined online: the provider's conference, a conferencing
    /// link in the location, or a location that is only a web address.
    pub fn meeting_link(&self) -> Option<MeetingLink> {
        self.meeting
            .as_deref()
            .and_then(MeetingLink::from_provider)
            .or_else(|| find_meeting_link(&self.location))
            .or_else(|| MeetingLink::from_provider(&self.location))
    }

    /// The location without the meeting link offered as a join button: "Room 4, <link>"
    /// reads "Room 4", and a location that is only the link reads as no place.
    pub fn place(&self) -> String {
        let mut text = self.location.clone();
        if let Some(link) = self.meeting_link() {
            let found: Vec<_> = web_links(&self.location)
                .into_iter()
                .filter(|(_, url)| url.as_str() == link.url)
                .map(|(range, _)| range)
                .collect();
            for range in found.into_iter().rev() {
                text.replace_range(range, "");
            }
        }
        text.split([',', ';', '\n'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calendar::When;

    fn at(location: &str, meeting: Option<&str>) -> Appointment {
        Appointment {
            calendar_id: None,
            id: "1".into(),
            title: "Sync".into(),
            location: location.into(),
            scheduling: Default::default(),
            meeting: meeting.map(Into::into),
            when: When::AllDay {
                start: chrono::NaiveDate::from_ymd_opt(2026, 12, 11).unwrap(),
                end: chrono::NaiveDate::from_ymd_opt(2026, 12, 12).unwrap(),
            },
        }
    }

    #[test]
    fn a_location_that_is_a_google_meet_link_should_join_google_meet_and_name_no_place() {
        let event = at("https://meet.google.com/rju-wrdr-oeo", None);
        let link = event.meeting_link().unwrap();
        assert_eq!(link.service, MeetingService::GoogleMeet);
        assert_eq!(link.url, "https://meet.google.com/rju-wrdr-oeo");
        assert_eq!(event.place(), "");
    }

    #[test]
    fn a_conferencing_link_inside_a_location_should_keep_the_place() {
        let event = at(
            "Room 4.12; https://example.zoom.us/j/123?pwd=abc, or dial in",
            None,
        );
        let link = event.meeting_link().unwrap();
        assert_eq!(link.service, MeetingService::Zoom);
        assert_eq!(link.url, "https://example.zoom.us/j/123?pwd=abc");
        assert_eq!(event.place(), "Room 4.12, or dial in");
    }

    #[test]
    fn the_providers_conference_should_win_over_the_location() {
        let event = at(
            "Berlin office",
            Some("https://teams.microsoft.com/l/meetup-join/abc"),
        );
        assert_eq!(event.meeting_link().unwrap().service, MeetingService::Teams);
        assert_eq!(event.place(), "Berlin office");
    }

    #[test]
    fn a_plain_place_or_an_unknown_link_in_text_should_have_no_meeting_link() {
        assert_eq!(at("Café Einstein, Berlin", None).meeting_link(), None);
        assert_eq!(
            at("See https://example.org/menu for the menu", None).meeting_link(),
            None
        );
    }

    #[test]
    fn a_location_that_is_only_an_unknown_web_address_should_still_be_joined() {
        let link = at("https://meet.example.org/team", None)
            .meeting_link()
            .unwrap();
        assert_eq!(link.service, MeetingService::Other);
    }

    #[test]
    fn an_invitation_should_name_its_conference_or_the_link_in_its_notes() {
        let event = |extra: &str| {
            let ics = format!(
                "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261211T110000Z\r\n{extra}END:VEVENT\r\nEND:VCALENDAR\r\n"
            );
            let calendar: icalendar::Calendar = ics.parse().unwrap();
            let Some(icalendar::CalendarComponent::Event(event)) =
                calendar.components.into_iter().next()
            else {
                panic!("no event");
            };
            ical_meeting_link(&event)
        };
        assert_eq!(
            event("X-GOOGLE-CONFERENCE:https://meet.google.com/abc-defg-hij\r\n").as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(
            event("DESCRIPTION:Join: https://us02web.zoom.us/j/42\\nThanks\r\n").as_deref(),
            Some("https://us02web.zoom.us/j/42")
        );
        assert_eq!(event("DESCRIPTION:Agenda attached\r\n"), None);
    }

    #[test]
    fn self_hosted_jitsi_bigbluebutton_and_discord_should_be_recognised() {
        let service = |text: &str| find_meeting_link(text).map(|l| l.service);
        assert_eq!(
            service("https://jitsi.example.org/TeamSync"),
            Some(MeetingService::Jitsi)
        );
        assert_eq!(
            service("https://meet.jit.si/TeamSync"),
            Some(MeetingService::Jitsi)
        );
        assert_eq!(
            service("https://bbb.uni-example.de/b/max-a1b-c2d"),
            Some(MeetingService::BigBlueButton)
        );
        assert_eq!(
            service("https://lecture.example.org/rooms/abc-def-ghi/join"),
            Some(MeetingService::BigBlueButton)
        );
        assert_eq!(
            service("https://conf.example.org/bigbluebutton/api/join?meetingID=1"),
            Some(MeetingService::BigBlueButton)
        );
        assert_eq!(
            service("https://discord.gg/abc123"),
            Some(MeetingService::Discord)
        );
        assert_eq!(
            service("https://discord.com/channels/1234/5678"),
            Some(MeetingService::Discord)
        );
        assert_eq!(service("https://example.org/b/about"), None);
        assert_eq!(
            service("See https://hotel.example/rooms/deluxe-double-room for the suite"),
            None
        );
        assert_eq!(service("https://discord.com/developers"), None);
    }

    #[test]
    fn a_link_typed_without_a_scheme_should_still_be_joined_and_left_out_of_the_place() {
        let event = at("Room 4, meet.google.com/abc-defg-hij", None);
        let link = event.meeting_link().unwrap();
        assert_eq!(link.url, "https://meet.google.com/abc-defg-hij");
        assert_eq!(event.place(), "Room 4");
    }

    #[test]
    fn a_lookalike_host_should_not_count_as_a_known_service() {
        assert_eq!(
            find_meeting_link("https://notzoom.us/j/1 and https://meet.google.com.evil.test/x"),
            None
        );
    }
}
