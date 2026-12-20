//! Reusable account management and authenticated provider routing. Run blocking operations on a worker.
mod draft_storage;
pub use draft_storage::{DeleteBehavior, DraftDestination};
mod delivery;
pub use delivery::DeliveryReceipt;
mod cache;
mod calendar;
pub mod comeback;
pub mod history;
mod local_calendar;
mod search;
mod sessions;
mod snippets;
pub mod universal;
pub use calendar::{has_calendar, writable_calendar};
pub use local_calendar::{
    CalendarZone, Frequency, LocalAgenda, LocalAppointment, Recurrence, system_calendar_zone,
};
mod calendar_preferences;
pub mod contacts;
pub use calendar_preferences::{CalendarPreferences, WeekStart};
mod credentials;
pub mod places;
mod preferences;
pub use preferences::{MailPreferences, MailboxOptions, SyncInterval};
pub mod reminders;
pub mod rules;
pub mod screener;
mod store;
pub mod tags;
#[cfg(test)]
mod thread_tests;
pub mod threads;
pub use cache::Snapshot;
use mail_core::{
    Account, Draft, Endpoint, MailError, Mailbox, Outbox, Provider, Result, Uuid, service,
};
pub use mail_discovery as discovery;
use mail_exchange::{Exchange, ExchangeServer};
use mail_gmail::Gmail;
use mail_imap::Imap;
pub use mail_oauth::{ClientConfig, Cloud};
use mail_oauth::{Registration, Tokens};
use mail_smtp::Smtp;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

pub struct Engine {
    db: Connection,
}
#[derive(Serialize, Deserialize)]
enum Credentials {
    Passwords {
        incoming: String,
        outgoing: String,
    },
    OAuth {
        tokens: Tokens,
        client: ClientConfig,
    },
    Ews(String),
}

pub struct ServerLogin {
    pub endpoint: Endpoint,
    pub username: String,
    pub password: String,
}
pub enum Submission {
    Sent,
    SentWithoutCopy(MailError),
}

impl Engine {
    pub fn add_imap(
        &mut self,
        email: &str,
        incoming: ServerLogin,
        outgoing: ServerLogin,
    ) -> Result<Account> {
        let provider = Provider::Imap {
            incoming: incoming.endpoint.clone(),
            outgoing: outgoing.endpoint.clone(),
            username: incoming.username.clone(),
            smtp_username: outgoing.username.clone(),
        };
        let account = Account::new(email, provider)?;
        Imap::connect(&incoming.endpoint, &incoming.username, &incoming.password)?.folders()?;
        Smtp::new(&outgoing.endpoint, &outgoing.username, &outgoing.password)?.verify()?;
        self.insert(
            &account,
            &Credentials::Passwords {
                incoming: incoming.password,
                outgoing: outgoing.password,
            },
        )?;
        Ok(account)
    }
    pub fn add_exchange_server(
        &mut self,
        email: &str,
        endpoint: String,
        username: String,
        password: String,
    ) -> Result<Account> {
        let mut ews = ExchangeServer::new(&endpoint, username.clone(), password.clone())?;
        let account = Account::new(email, Provider::ExchangeServer { endpoint, username })?;
        ews.folders()?;
        self.insert(&account, &Credentials::Ews(password))?;
        Ok(account)
    }
    pub fn add_cloud(&mut self, cloud: Cloud, client: ClientConfig) -> Result<Account> {
        self.add_cloud_for(cloud, client, None)
    }
    pub fn add_cloud_for(
        &mut self,
        cloud: Cloud,
        client: ClientConfig,
        email: Option<&str>,
    ) -> Result<Account> {
        let (email, provider, tokens) = Self::sign_in(cloud, &client, email, false)?;
        let account = Account::new(&email, provider)?;
        self.insert(&account, &Credentials::OAuth { tokens, client })?;
        Ok(account)
    }
    fn sign_in(
        cloud: Cloud,
        client: &ClientConfig,
        email: Option<&str>,
        permanent_delete: bool,
    ) -> Result<(String, Provider, Tokens)> {
        let tokens = Registration::new(cloud, client)?
            .with_permanent_delete(permanent_delete)
            .authorize_for(email)?;
        if permanent_delete && cloud == Cloud::Google && !tokens.full_google_mail() {
            return Err(MailError::Invalid(
                "Google did not grant permission to permanently delete mail.".into(),
            ));
        }
        let (email, provider) = match cloud {
            Cloud::Google => (Gmail::new(tokens.access.clone())?.email()?, Provider::Gmail),
            Cloud::Microsoft => (
                Exchange::new(tokens.access.clone())?.email()?,
                Provider::Exchange,
            ),
        };
        Ok((email, provider, tokens))
    }
    /// Renew consent in place so private organization, drafts and cached mail keep their account ID.
    pub fn reconnect(&mut self, id: Uuid) -> Result<()> {
        self.reconnect_with_delete(id, false)
    }
    pub fn reconnect_with_delete(&mut self, id: Uuid, request_delete: bool) -> Result<()> {
        let account = self.account(id)?;
        let cloud = match account.provider {
            Provider::Gmail => Cloud::Google,
            Provider::Exchange => Cloud::Microsoft,
            _ => return Err(mismatch()),
        };
        let key = store::account_key(id)?;
        let Credentials::OAuth { client, tokens } = credentials::read(&self.db, id, &key)? else {
            return Err(mismatch());
        };
        if request_delete && tokens.full_google_mail() {
            return Ok(());
        }
        let full = request_delete || tokens.full_google_mail();
        let (email, _, tokens) = Self::sign_in(cloud, &client, Some(&account.email), full)?;
        if !account.email.eq_ignore_ascii_case(&email) {
            return Err(MailError::Invalid(format!(
                "Sign in as {} to reconnect this mailbox.",
                account.email
            )));
        }
        credentials::write(&self.db, id, &key, &Credentials::OAuth { tokens, client })
    }
    fn credentials(&mut self, account: &Account) -> Result<Credentials> {
        // Serialize rotating refresh tokens with removal and other running clients.
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(service("Account store"))?;
        let key = store::account_key(account.id)?;
        let mut credentials = credentials::read(&tx, account.id, &key)?;
        if let Credentials::OAuth { tokens, client } = &mut credentials
            && tokens.expires_soon()
        {
            let cloud = match account.provider {
                Provider::Gmail => Cloud::Google,
                Provider::Exchange => Cloud::Microsoft,
                _ => return Err(mismatch()),
            };
            *tokens = Registration::new(cloud, client)?.refresh(tokens)?;
            credentials::write(&tx, account.id, &key, &credentials)?;
        }
        tx.commit().map_err(service("Account store"))?;
        Ok(credentials)
    }
    pub fn mailbox(&mut self, id: Uuid) -> Result<Box<dyn Mailbox>> {
        let account = self.account(id)?;
        if matches!(account.provider, Provider::Imap { .. })
            && let Some(session) = sessions::checkout(id)
        {
            return Ok(Box::new(session));
        }
        match (&account.provider, self.credentials(&account)?) {
            (
                Provider::Imap {
                    incoming, username, ..
                },
                Credentials::Passwords {
                    incoming: password, ..
                },
            ) => Ok(Box::new(sessions::Session::new(
                id,
                Imap::connect(incoming, username, &password)?,
            ))),
            (Provider::ExchangeServer { endpoint, username }, Credentials::Ews(p)) => Ok(Box::new(
                ExchangeServer::new(endpoint, username.clone(), p)?,
            )),
            (Provider::Gmail, Credentials::OAuth { tokens: t, .. }) => {
                Ok(Box::new(Gmail::new(t.access)?))
            }
            (Provider::Exchange, Credentials::OAuth { tokens: t, .. }) => {
                Ok(Box::new(Exchange::new(t.access)?))
            }
            _ => Err(mismatch()),
        }
    }
    pub fn send(&mut self, id: Uuid, draft: &Draft) -> Result<Submission> {
        let account = self.account(id)?;
        let outgoing = if self.mail_preferences()?.bcc_self {
            draft.with_bcc_to_sender(&account.email)?
        } else {
            std::borrow::Cow::Borrowed(draft)
        };
        let draft = outgoing.as_ref();
        match (&account.provider, self.credentials(&account)?) {
            (
                Provider::Imap {
                    incoming,
                    outgoing,
                    username,
                    smtp_username,
                },
                Credentials::Passwords {
                    incoming: password,
                    outgoing: smtp_password,
                },
            ) => {
                let raw = Smtp::new(outgoing, smtp_username, &smtp_password)?
                    .submit(&account.email, draft)?;
                if let Err(e) = Imap::connect(incoming, username, &password)
                    .and_then(|mut inbox| inbox.file_sent(&raw))
                {
                    let _ = crate::contacts::recipients::submitted(&self.db, id, draft);
                    return Ok(Submission::SentWithoutCopy(e));
                }
            }
            (Provider::ExchangeServer { endpoint, username }, Credentials::Ews(p)) => {
                ExchangeServer::new(endpoint, username.clone(), p)?.send(&account.email, draft)?
            }
            (Provider::Gmail, Credentials::OAuth { tokens: t, .. }) => {
                Gmail::new(t.access)?.send(&account.email, draft)?
            }
            (Provider::Exchange, Credentials::OAuth { tokens: t, .. }) => {
                Exchange::new(t.access)?.send(&account.email, draft)?
            }
            _ => return Err(mismatch()),
        }
        // Delivery has already succeeded. An address-history failure must never retry the message.
        let _ = crate::contacts::recipients::submitted(&self.db, id, draft);
        Ok(Submission::Sent)
    }
}
fn mismatch() -> MailError {
    MailError::Invalid("Saved credentials do not match this account.".into())
}
