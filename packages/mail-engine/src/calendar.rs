mod mutations;
mod saved;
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
        self.appointments_with_saved(account, range, |_| {})
    }

    /// Publish the locally available part of the range before contacting its calendar provider.
    pub fn appointments_with_saved(
        &mut self,
        account: Uuid,
        range: DateRange,
        publish: impl FnOnce(&[Appointment]),
    ) -> Result<Snapshot<Vec<Appointment>>> {
        let a = self.account(account)?;
        if !has_calendar(&a.provider) {
            return Ok(Snapshot {
                value: self.accepted_mail_appointments(account, range)?,
                warning: None,
            });
        }
        let resource = format!("{}/{}", range.start, range.end);
        let version = self.calendar_version(account)?;
        let saved = self.saved_calendar_range(account, &version, range);
        if let Ok(Some(rows)) = &saved {
            publish(rows);
        }
        let live = self
            .calendar_connection(a, false)
            .and_then(|source| source.appointments(range));
        match live {
            Ok(value) => {
                let key = super::cache::Key {
                    kind: "calendar",
                    folder: &version,
                    resource: &resource,
                };
                let warning = self
                    .cache_store(&account.to_string(), &key, &value)
                    .err()
                    .map(|e| e.to_string());
                Ok(Snapshot { value, warning })
            }
            Err(error) => match saved? {
                Some(value) => Ok(Snapshot {
                    value,
                    warning: Some(format!("Showing the saved copy · {error}")),
                }),
                None => Err(error),
            },
        }
    }
}

trait ProviderCalendar: CalendarSource + mail_core::invitations::InvitationSource {}
impl<T: CalendarSource + mail_core::invitations::InvitationSource> ProviderCalendar for T {}
impl Engine {
    fn calendar_connection(
        &mut self,
        a: mail_core::Account,
        write: bool,
    ) -> Result<Box<dyn ProviderCalendar>> {
        let c = self.credentials(&a)?;
        if write && let Credentials::OAuth { tokens, .. } = &c {
            let cloud = if matches!(a.provider, Provider::Gmail) {
                mail_oauth::Cloud::Google
            } else {
                mail_oauth::Cloud::Microsoft
            };
            if !tokens.can_edit_calendar(cloud) {
                return Err(mail_core::MailError::CalendarConsent(a.email));
            }
        }
        let source: Box<dyn ProviderCalendar> = match (a.provider, c) {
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
            ) => Box::new(caldav(&incoming.host, a.email, username, password)?),
            _ => return Err(super::mismatch()),
        };

        Ok(source)
    }
}
fn caldav(
    host: &str,
    email: String,
    username: String,
    password: String,
) -> Result<mail_caldav::CalDav> {
    let service = mail_caldav::Service::from_imap(host).ok_or_else(super::mismatch)?;
    let login = if service == mail_caldav::Service::ICloud {
        email
    } else {
        username
    };
    mail_caldav::CalDav::new(service, login, password)
}
mod inbox;
pub(crate) mod mail_inbox;

impl Engine {
    /// Calendars selected for desktop publication. Keep the last snapshot for a source
    /// that is temporarily unavailable, including across a change in the date window.
    pub fn desktop_calendar(
        &mut self,
        range: DateRange,
        prefs: &crate::CalendarPreferences,
    ) -> Result<Snapshot<CalendarEventsBySource>> {
        let mut sources = CalendarEventsBySource::new();
        let mut warnings = Vec::new();
        if !prefs.publish_to_desktop {
            return Ok(Snapshot {
                value: sources,
                warning: None,
            });
        }
        if !prefs.hidden_sources.contains(&None) {
            sources.insert(None, self.local_agenda(range)?.events);
        }
        for account in self.accounts()? {
            if prefs.hidden_sources.contains(&Some(account.id)) {
                continue;
            }
            let cached = self.snapshot(
                account.id,
                super::cache::Key {
                    kind: "desktop-calendar",
                    folder: "",
                    resource: "",
                },
                |engine, id| {
                    if !has_calendar(&account.provider) {
                        return engine.accepted_mail_appointments(id, range);
                    }
                    engine
                        .calendar_connection(account.clone(), false)?
                        .appointments(range)
                },
            );
            match cached {
                Ok(mut result) => {
                    result.value.retain(|event| range.contains(event));
                    sources.insert(Some(account.id), result.value);
                    if let Some(reason) = result.warning {
                        warnings.push(format!("{} · {reason}", account.email));
                    }
                }
                Err(reason) => warnings.push(format!("{} · {reason}", account.email)),
            }
        }
        Ok(Snapshot {
            value: sources,
            warning: (!warnings.is_empty()).then(|| warnings.join("\n")),
        })
    }
}
