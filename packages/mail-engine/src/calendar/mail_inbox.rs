use crate::{Credentials, Engine, Snapshot, has_calendar};
use mail_core::{
    Account, Letter, MailError, Provider, Result, Uuid,
    calendar::{Appointment, DateRange},
    invitations::{Invitation, MeetingRequest, Rsvp},
    service,
};
use rusqlite::{Connection, OptionalExtension, params};

fn db(e: rusqlite::Error) -> MailError {
    service("Calendar inbox")(e)
}
fn store(conn: &Connection, account: &str, request: &MeetingRequest) -> Result<()> {
    let id = serde_json::to_string(&(&request.organizer, &request.uid, &request.occurrence))
        .map_err(service("Meeting identity"))?;
    let data = serde_json::to_vec(request).map_err(service("Meeting request"))?;
    conn.execute("INSERT INTO meeting_requests(account,id,sequence,stamp,cancelled,request) VALUES(?1,?2,?3,?4,?5,?6)
        ON CONFLICT(account,id) DO UPDATE SET sequence=excluded.sequence,stamp=excluded.stamp,cancelled=excluded.cancelled,request=excluded.request,
        decision=CASE WHEN excluded.sequence>meeting_requests.sequence THEN NULL ELSE meeting_requests.decision END, sending=NULL
        WHERE excluded.sequence>meeting_requests.sequence OR (excluded.sequence=meeting_requests.sequence AND
        (excluded.cancelled>meeting_requests.cancelled OR (excluded.cancelled=meeting_requests.cancelled AND excluded.stamp>meeting_requests.stamp)))",
        params![account,id,request.sequence,request.stamp,request.cancelled,data]).map_err(db)?;
    Ok(())
}
pub(crate) fn index_mail(
    conn: &Connection,
    account: Uuid,
    folder: &str,
    letter: &Letter,
) -> Result<()> {
    if !folder.eq_ignore_ascii_case("INBOX") {
        return Ok(());
    }
    let candidates: Vec<_> = letter
        .attachments
        .iter()
        .filter(|a| {
            a.bytes.len() <= 2 * 1024 * 1024
                && (a.name.to_ascii_lowercase().ends_with(".ics")
                    || a.bytes.starts_with(b"BEGIN:VCALENDAR"))
        })
        .collect();
    if candidates.is_empty() {
        return Ok(());
    }
    let owner = account.to_string();
    let email: String = conn
        .query_row("SELECT email FROM accounts WHERE id=?", [&owner], |r| {
            r.get(0)
        })
        .map_err(db)?;
    for item in candidates {
        if let Ok(text) = std::str::from_utf8(&item.bytes) {
            for request in MeetingRequest::parse(text, &email) {
                store(conn, &owner, &request)?;
            }
        }
    }
    Ok(())
}
fn invitation(id: &str, request: &MeetingRequest) -> Option<Invitation> {
    let mut event = request.appointment.clone()?;
    event.id = id.into();
    Some(Invitation {
        event,
        attendee: request.attendee.clone(),
        organizer: request.organizer.clone(),
        revision: format!("{}/{}", request.sequence, request.stamp),
    })
}
impl Engine {
    // Older builds stored ICS files before the calendar index existed. Index just those
    // payloads on demand, leaving all unrelated message bodies and attachments on disk.
    fn discover_saved_meetings(&self, account: Uuid) -> Result<()> {
        let a = self.account(account)?;
        if has_calendar(&a.provider) {
            return Ok(());
        }
        let owner = account.to_string();
        let tx = self.db.unchecked_transaction().map_err(db)?;
        if tx
            .execute(
                "INSERT OR IGNORE INTO meeting_indexed_accounts(account) VALUES(?)",
                [&owner],
            )
            .map_err(db)?
            == 0
        {
            return Ok(());
        }
        {
            let mut query=tx.prepare("SELECT bytes FROM letter_files WHERE account=? AND folder='INBOX' COLLATE NOCASE AND length(bytes)<=2097152 AND substr(bytes,1,15)=CAST('BEGIN:VCALENDAR' AS BLOB)").map_err(db)?;
            let rows = query
                .query_map([&owner], |r| r.get::<_, Vec<u8>>(0))
                .map_err(db)?;
            for data in rows {
                let data = data.map_err(db)?;
                if let Ok(text) = std::str::from_utf8(&data) {
                    for request in MeetingRequest::parse(text, &a.email) {
                        store(&tx, &owner, &request)?;
                    }
                }
            }
        }
        tx.commit().map_err(db)
    }
    fn mail_meetings(&self, account: Uuid, answered: bool) -> Result<Vec<Invitation>> {
        let condition = if answered {
            "decision IN ('ACCEPTED','TENTATIVE')"
        } else {
            "decision IS NULL"
        };
        let mut query=self.db.prepare(&format!("SELECT id,request,decision FROM meeting_requests WHERE account=? AND cancelled=0 AND {condition}")).map_err(db)?;
        let rows = query
            .query_map([account.to_string()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            })
            .map_err(db)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, bytes, decision) = row.map_err(db)?;
            let request = serde_json::from_slice(&bytes).map_err(service("Meeting request"))?;
            if let Some(mut invite) = invitation(&id, &request) {
                if let Some(decision) = decision
                    && let Some(guest) = invite
                        .event
                        .scheduling
                        .guests
                        .iter_mut()
                        .find(|g| g.email.eq_ignore_ascii_case(&invite.attendee))
                {
                    guest.reply = match decision.as_str() {
                        "ACCEPTED" => Some(Rsvp::Accept),
                        "TENTATIVE" => Some(Rsvp::Tentative),
                        _ => guest.reply,
                    };
                }
                out.push(invite);
            }
        }
        Ok(out)
    }
    pub(super) fn pending_mail_invitations(&self, account: Uuid) -> Result<Vec<Invitation>> {
        self.discover_saved_meetings(account)?;
        self.mail_meetings(account, false)
    }
    pub(super) fn accepted_mail_appointments(
        &self,
        account: Uuid,
        range: DateRange,
    ) -> Result<Vec<Appointment>> {
        Ok(self
            .mail_meetings(account, true)?
            .into_iter()
            .map(|i| i.event)
            .filter(|e| range.contains(e))
            .collect())
    }

    pub(super) fn respond_to_mail_invitation(
        &mut self,
        account: Account,
        invite: &Invitation,
        response: Rsvp,
    ) -> Result<Snapshot<()>> {
        let Provider::Imap {
            outgoing,
            smtp_username,
            incoming,
            username,
        } = &account.provider
        else {
            return Err(crate::mismatch());
        };
        let Credentials::Passwords {
            outgoing: pass,
            incoming: imap_pass,
        } = self.credentials(&account)?
        else {
            return Err(crate::mismatch());
        };
        let smtp = mail_smtp::Smtp::new(outgoing, smtp_username, &pass)?;
        let owner = account.id.to_string();
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(db)?;
        let bytes:Vec<u8>=tx.query_row("SELECT request FROM meeting_requests WHERE account=? AND id=? AND cancelled=0 AND decision IS NULL AND (sending IS NULL OR sending<unixepoch()-300)",params![owner,invite.event.id],|r|r.get(0)).optional().map_err(db)?.ok_or(MailError::StaleMailbox)?;
        let request: MeetingRequest =
            serde_json::from_slice(&bytes).map_err(service("Meeting request"))?;
        if invitation(&invite.event.id, &request).as_ref() != Some(invite) {
            return Err(MailError::StaleMailbox);
        }
        let mail = request.reply(response)?;
        tx.execute(
            "UPDATE meeting_requests SET sending=unixepoch() WHERE account=? AND id=?",
            params![owner, invite.event.id],
        )
        .map_err(db)?;
        tx.commit().map_err(db)?;
        let sent = smtp.submit_message(&mail);
        let decision = sent.as_ref().ok().map(|_| response.partstat());
        let mark=self.db.execute("UPDATE meeting_requests SET sending=NULL,decision=? WHERE account=? AND id=? AND request=?",params![decision,owner,invite.event.id,bytes]);
        let raw = sent?;
        let copy = mail_imap::Imap::connect(incoming, username, &imap_pass)
            .and_then(|mut imap| imap.file_sent(&raw));
        Ok(Snapshot {
            value: (),
            warning: mark
                .err()
                .map(db)
                .or_else(|| copy.err())
                .map(|e| e.to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellations_and_revisions_stay_scoped_to_the_recipient_and_organizer() {
        let home = tempfile::tempdir().unwrap();
        let db = Engine::open_at(home.path()).unwrap();
        let owner = Uuid::new_v4();
        let other = Uuid::new_v4();
        for (id, email) in [(owner, "team@example.org"), (other, "personal@example.org")] {
            db.db
                .execute(
                    "INSERT INTO accounts(id,email,profile) VALUES(?,?,'{}')",
                    params![id.to_string(), email],
                )
                .unwrap();
        }
        let source = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nBEGIN:VEVENT\r\nUID:design\r\nSEQUENCE:2\r\nDTSTAMP:20261210T090000Z\r\nDTSTART:20261211T090000Z\r\nORGANIZER:mailto:host@example.org\r\nATTENDEE:mailto:team@example.org\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let save = |account: Uuid, ics: &str| {
            let item = &MeetingRequest::parse(ics, "team@example.org")[0];
            store(&db.db, &account.to_string(), item).unwrap();
        };
        save(owner, source);
        save(other, source);
        save(
            owner,
            &source
                .replace("METHOD:REQUEST", "METHOD:CANCEL")
                .replace("host@example.org", "another@example.org"),
        );
        assert_eq!(db.mail_meetings(owner, false).unwrap().len(), 1);
        let cancel = source.replace("METHOD:REQUEST", "METHOD:CANCEL");
        save(owner, &cancel);
        save(owner, source);
        save(owner, &source.replace("SEQUENCE:2", "SEQUENCE:1"));
        assert!(db.mail_meetings(owner, false).unwrap().is_empty());
        assert_eq!(db.mail_meetings(other, false).unwrap().len(), 1);
        save(owner, &source.replace("SEQUENCE:2", "SEQUENCE:3"));
        assert_eq!(db.mail_meetings(owner, false).unwrap().len(), 1);
    }
}
