use super::{Collection, Exchange};
use mail_core::{Result, calendar::*, service};
use mail_http::execute;
use reqwest::Method;
use serde::Deserialize;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Event {
    id: String,
    subject: Option<String>,
    location: Option<Location>,
    start: Moment,
    end: Moment,
    original_start_time_zone: Option<String>,
    is_all_day: bool,
    is_cancelled: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Location {
    display_name: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Moment {
    date_time: String,
}
impl CalendarSource for Exchange {
    fn appointments(&self, range: DateRange) -> Result<Vec<Appointment>> {
        let (start, end) = range.bounds()?;
        let mut req = self.0.request(Method::GET, &["calendarView"])?.query(&[
            ("startDateTime", start.as_str()),
            ("endDateTime", end.as_str()),
            ("$top", "1000"),
            (
                "$select",
                "id,subject,location,start,end,originalStartTimeZone,isAllDay,isCancelled",
            ),
        ]);
        let mut result = vec![];
        loop {
            let page: Collection<Event> =
                execute(req.header("Prefer", "outlook.timezone=\"UTC\""))?
                    .json()
                    .map_err(service("Exchange calendar"))?;
            for e in page.value.into_iter().filter(|e| !e.is_cancelled) {
                let mut when = When::from_provider(&e.start.date_time, &e.end.date_time, false)?;
                if e.is_all_day
                    && let When::Timed { start, end } = when
                {
                    let zone = e
                        .original_start_time_zone
                        .as_deref()
                        .and_then(|name| {
                            name.parse::<chrono_tz::Tz>().ok().or_else(|| {
                                name.parse::<windows_timezones::WindowsTimezone>()
                                    .ok()?
                                    .tzdb_id()
                                    .parse()
                                    .ok()
                            })
                        })
                        .unwrap_or(chrono_tz::UTC);
                    when = When::AllDay {
                        start: start.with_timezone(&zone).date_naive(),
                        end: end.with_timezone(&zone).date_naive(),
                    };
                }
                result.push(Appointment {
                    id: e.id,
                    title: e.subject.unwrap_or_default(),
                    location: e.location.and_then(|l| l.display_name).unwrap_or_default(),
                    when,
                });
            }
            if let Some(next) = page.next {
                req = self.0.next(&next)?;
            } else {
                break;
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_http::Api;
    #[test]
    fn calendar_view_keeps_all_day_dates_in_the_organizers_timezone() {
        let mut server = mockito::Server::new();
        let request = server.mock("GET", "/me/calendarView")
            .match_query(mockito::Matcher::Any)
            .match_header("Prefer", "outlook.timezone=\"UTC\"")
            .with_body(r#"{"value":[{"id":"a","subject":"Holiday","isAllDay":true,"isCancelled":false,"originalStartTimeZone":"Tokyo Standard Time","start":{"dateTime":"2026-03-31T15:00:00.0000000"},"end":{"dateTime":"2026-04-01T15:00:00.0000000"}}]}"#)
            .create();
        let source = Exchange(Api::new(&format!("{}/me/", server.url()), "test".into()).unwrap());
        let range = DateRange {
            start: "2026-04-01".parse().unwrap(),
            end: "2026-04-02".parse().unwrap(),
        };
        let items = source.appointments(range).unwrap();
        assert_eq!(
            items[0].when,
            When::AllDay {
                start: range.start,
                end: range.end
            }
        );
        request.assert();
    }
}

mod write;
