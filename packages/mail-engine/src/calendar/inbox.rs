use super::*;
use mail_core::{
    MailError,
    invitations::{Invitation, Rsvp},
    service,
};
use rusqlite::{OptionalExtension, params};

const INBOX_KEY: crate::cache::Key<'static> = crate::cache::Key {
    kind: "calendar-inbox",
    folder: "",
    resource: "pending",
};

impl Engine {
    pub fn calendar_invitations(&mut self, account: Uuid) -> Result<Snapshot<Vec<Invitation>>> {
        let a = self.account(account)?;
        if !has_calendar(&a.provider) {
            return Ok(Snapshot {
                value: self.pending_mail_invitations(account)?,
                warning: None,
            });
        }
        let email = a.email.clone();
        self.snapshot(account, INBOX_KEY, move |engine, _| {
            engine.calendar_connection(a, false)?.invitations(&email)
        })
    }

    /// Respond only to the exact pending revision presented by the calendar inbox.
    pub fn respond_to_invitation(
        &mut self,
        account: Uuid,
        invite: &Invitation,
        response: Rsvp,
    ) -> Result<Snapshot<()>> {
        let a = self.account(account)?;
        if !has_calendar(&a.provider) {
            return self.respond_to_mail_invitation(a, invite, response);
        }
        let owner = account.to_string();
        let data:Option<Vec<u8>>=self.db.query_row("SELECT data FROM cache WHERE account=? AND kind='calendar-inbox' AND folder='' AND resource='pending'",[&owner],|r|r.get(0)).optional().map_err(service("Calendar inbox"))?;
        let mut pending: Vec<Invitation> =
            serde_json::from_slice(data.as_deref().ok_or(MailError::StaleMailbox)?)
                .map_err(service("Calendar inbox"))?;
        let index = pending
            .iter()
            .position(|v| v == invite)
            .ok_or(MailError::StaleMailbox)?;
        self.calendar_connection(a, true)?
            .respond(invite, response)?;
        pending.remove(index);
        let saved = serde_json::to_vec(&pending).map_err(service("Calendar inbox"))?;
        let warning = self
            .db
            .execute(
                "UPDATE cache SET data=? WHERE account=? AND kind='calendar-inbox' AND data=?",
                params![saved, owner, data],
            )
            .err()
            .map(|e| service("Calendar inbox")(e).to_string());
        Ok(Snapshot { value: (), warning })
    }
}
