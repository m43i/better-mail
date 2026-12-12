mod mutations;
mod saved;
use super::{Credentials, Engine, Snapshot, cache::Key};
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
    pub(crate) fn saved_appointments(
        &self,
        account: &mail_core::Account,
    ) -> Result<Vec<Appointment>> {
        let range = DateRange {
            start: chrono::NaiveDate::from_ymd_opt(1, 1, 1).unwrap_or(chrono::NaiveDate::MIN),
            end: chrono::NaiveDate::from_ymd_opt(9999, 12, 31).unwrap_or(chrono::NaiveDate::MAX),
        };
        self.saved_appointments_in(account, range)
    }

    pub(crate) fn saved_appointments_in(
        &self,
        account: &mail_core::Account,
        range: DateRange,
    ) -> Result<Vec<Appointment>> {
        if !has_calendar(&account.provider) {
            return self.accepted_mail_appointments(account.id, range);
        }
        Ok(self
            .saved_calendar_range(account.id, &self.calendar_version(account.id)?, range)?
            .map(|agenda| agenda.events)
            .unwrap_or_default())
    }

    pub fn appointments(
        &mut self,
        account: Uuid,
        range: DateRange,
    ) -> Result<Snapshot<Vec<Appointment>>> {
        let agenda = self.calendar_agenda_with_saved(account, range, |_| {})?;
        Ok(Snapshot {
            value: agenda.value.events,
            warning: agenda.warning,
        })
    }

    /// Publish the locally available part of the range before contacting its calendar provider.
    pub fn calendar_agenda_with_saved(
        &mut self,
        account: Uuid,
        range: DateRange,
        publish: impl FnOnce(&CalendarAgenda),
    ) -> Result<Snapshot<CalendarAgenda>> {
        let a = self.account(account)?;
        if !has_calendar(&a.provider) {
            return Ok(Snapshot {
                value: CalendarAgenda {
                    events: self.accepted_mail_appointments(account, range)?,
                    ..Default::default()
                },
                warning: None,
            });
        }
        let resource = format!("{}/{}", range.start, range.end);
        let version = self.calendar_version(account)?;
        let saved = self.saved_calendar_range(account, &version, range);
        if let Ok(Some(agenda)) = &saved {
            publish(agenda);
        }
        let live = self
            .calendar_connection(a, false)
            .and_then(|source| source.agenda(range));
        let key = Key {
            kind: "calendar",
            folder: &version,
            resource: &resource,
        };
        self.resolve_agenda(account, &key, live, saved)
    }

    fn resolve_agenda(
        &mut self,
        account: Uuid,
        key: &Key<'_>,
        live: Result<CalendarAgenda>,
        saved: Result<Option<CalendarAgenda>>,
    ) -> Result<Snapshot<CalendarAgenda>> {
        match live {
            Ok(value) if value.unavailable.is_empty() => {
                let warning = self
                    .cache_store(&account.to_string(), key, &value)
                    .err()
                    .map(|e| e.to_string());
                Ok(Snapshot { value, warning })
            }
            Ok(mut value) => {
                if let Ok(Some(saved)) = saved {
                    value
                        .events
                        .extend(saved.events.into_iter().filter(|event| {
                            event.calendar_id.as_ref().is_some_and(|id| {
                                value.unavailable.iter().any(|(failed, _)| id == failed)
                            })
                        }));
                }
                let warning = value
                    .unavailable
                    .iter()
                    .map(|(id, reason)| {
                        value
                            .collections
                            .iter()
                            .find(|calendar| &calendar.id == id)
                            .map_or_else(
                                || reason.clone(),
                                |calendar| format!("{} · {reason}", calendar.name),
                            )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                Ok(Snapshot {
                    value,
                    warning: Some(warning),
                })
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
                let list_calendars = tokens.can_list_google_calendars();
                Box::new(
                    mail_gmail::GoogleCalendar::new(tokens.access)?
                        .with_calendar_list(list_calendars),
                )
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
pub(crate) fn caldav(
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
            let key = Key {
                kind: "desktop-calendar",
                folder: "",
                resource: "",
            };
            let live = if has_calendar(&account.provider) {
                self.calendar_connection(account.clone(), false)
                    .and_then(|calendar| calendar.agenda(range))
            } else {
                self.accepted_mail_appointments(account.id, range)
                    .map(|events| CalendarAgenda {
                        events,
                        ..Default::default()
                    })
            };
            let saved = self.cached(&account.id.to_string(), &key);
            let cached = self.resolve_agenda(account.id, &key, live, saved);
            match cached {
                Ok(mut result) => {
                    result.value.events.retain(|event| {
                        range.contains(event)
                            && match event.calendar_id.as_deref() {
                                Some(collection) => {
                                    prefs.collection_visible(account.id, Some(collection))
                                }
                                None => !prefs.hidden_collections.contains_key(&account.id),
                            }
                    });
                    sources.insert(Some(account.id), result.value.events);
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
