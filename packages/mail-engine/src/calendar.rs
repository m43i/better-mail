mod mutations;
use super::{Credentials, Engine, Snapshot};
use mail_core::{Provider, Result, Uuid, calendar::*};
pub use mutations::writable_calendar;
pub fn has_calendar(provider: &Provider) -> bool {
    match provider {
        Provider::Imap { incoming, .. } => {
            mail_caldav::Service::from_imap(&incoming.host).is_some()
        }
        _ => true,
    }
}
impl Engine {
    pub fn appointments(
        &mut self,
        account: Uuid,
        range: DateRange,
    ) -> Result<Snapshot<Vec<Appointment>>> {
        let resource = format!("{}/{}", range.start, range.end);
        let version = self.calendar_version(account)?;
        self.snapshot(
            account,
            super::cache::Key {
                kind: "calendar",
                folder: &version,
                resource: &resource,
            },
            move |e, id| {
                let a = e.account(id)?;
                if !has_calendar(&a.provider) {
                    return Ok(vec![]);
                }
                let c = e.credentials(&a)?;
                let source: Box<dyn CalendarSource> = match (a.provider, c) {
                    (Provider::Gmail, Credentials::OAuth { tokens, .. }) => {
                        Box::new(mail_gmail::GoogleCalendar::new(tokens.access)?)
                    }
                    (Provider::Exchange, Credentials::OAuth { tokens, .. }) => {
                        Box::new(mail_exchange::Exchange::new(tokens.access)?)
                    }
                    (Provider::ExchangeServer { endpoint, username }, Credentials::Ews(p)) => {
                        Box::new(mail_exchange::ExchangeServer::new(&endpoint, username, p)?)
                    }
                    (
                        Provider::Imap {
                            incoming, username, ..
                        },
                        Credentials::Passwords {
                            incoming: password, ..
                        },
                    ) => {
                        let service = mail_caldav::Service::from_imap(&incoming.host)
                            .ok_or_else(super::mismatch)?;
                        let login = if service == mail_caldav::Service::ICloud {
                            a.email
                        } else {
                            username
                        };
                        Box::new(mail_caldav::CalDav::new(service, login, password)?)
                    }
                    _ => return Err(super::mismatch()),
                };
                source.appointments(range)
            },
        )
    }
}
