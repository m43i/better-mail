use crate::{Credentials, Engine, mismatch};
use mail_core::{AddressBookContact, MailError, Provider, Result, Uuid, service};
use mail_oauth::Cloud;
use rusqlite::params;

pub(crate) const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS address_books(
    account TEXT PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE, data BLOB NOT NULL);";

pub fn has_address_book(provider: &Provider) -> bool {
    match provider {
        Provider::Imap { incoming, .. } => {
            mail_caldav::Service::from_imap(&incoming.host).is_some()
        }
        Provider::Gmail | Provider::Exchange | Provider::ExchangeServer { .. } => true,
    }
}

impl Engine {
    /// Replace the saved copy only after all pages of the provider's address books arrive.
    pub fn sync_address_book(&mut self, account: Uuid) -> Result<()> {
        let a = self.account(account)?;
        if !has_address_book(&a.provider) {
            return Ok(());
        }
        let credentials = self.credentials(&a)?;
        let contacts = match (a.provider, credentials) {
            (Provider::Gmail, Credentials::OAuth { tokens, .. }) => {
                if !tokens.can_read_contacts(Cloud::Google) {
                    return Err(MailError::ContactConsent);
                }
                mail_gmail::address_book_contacts(tokens.access)?
            }
            (Provider::Exchange, Credentials::OAuth { tokens, .. }) => {
                if !tokens.can_read_contacts(Cloud::Microsoft) {
                    return Err(MailError::ContactConsent);
                }
                mail_exchange::Exchange::new(tokens.access)?.address_book_contacts()?
            }
            (Provider::ExchangeServer { endpoint, username }, Credentials::Ews(password)) => {
                mail_exchange::ExchangeServer::new(&endpoint, username, password)?
                    .address_book_contacts()?
            }
            (
                Provider::Imap {
                    incoming, username, ..
                },
                Credentials::Passwords {
                    incoming: password, ..
                },
            ) => crate::calendar::caldav(&incoming.host, a.email, username, password)?
                .address_book_contacts()?,
            _ => return Err(mismatch()),
        };
        self.store_address_book(account, &contacts)
    }

    pub(super) fn store_address_book(
        &self,
        account: Uuid,
        contacts: &[AddressBookContact],
    ) -> Result<()> {
        self.db.execute(
            "INSERT INTO address_books(account,data) VALUES(?,?) ON CONFLICT(account) DO UPDATE SET data=excluded.data",
            params![account.to_string(), serde_json::to_vec(contacts).map_err(service("Address book"))?],
        ).map_err(service("Address book"))?;
        Ok(())
    }

    pub(super) fn saved_address_books(&self) -> Result<Vec<(Uuid, Vec<AddressBookContact>)>> {
        let err = |error| service("Address book")(error);
        let mut stmt = self
            .db
            .prepare_cached("SELECT account,data FROM address_books ORDER BY account")
            .map_err(err)?;
        let mut rows = stmt.query([]).map_err(err)?;
        let mut books = Vec::new();
        while let Some(row) = rows.next().map_err(err)? {
            let id: String = row.get(0).map_err(err)?;
            let bytes: Vec<u8> = row.get(1).map_err(err)?;
            books.push((
                Uuid::parse_str(&id).map_err(service("Address book account"))?,
                serde_json::from_slice(&bytes).map_err(service("Saved address book"))?,
            ));
        }
        Ok(books)
    }
}
