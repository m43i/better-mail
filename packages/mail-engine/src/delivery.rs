use crate::{Engine, Submission};
use mail_core::{Draft, MailError, Result, Uuid};

/// A provider accepted the message. Failure to remove the local draft cannot make it retryable.
pub struct DeliveryReceipt {
    pub submission: Submission,
    pub cleanup_error: Option<MailError>,
}

impl Engine {
    pub fn send_saved_draft(&mut self, account: Uuid, id: Uuid) -> Result<DeliveryReceipt> {
        self.deliver_saved_draft(account, id, |engine, draft| engine.send(account, draft))
    }

    fn deliver_saved_draft(
        &mut self,
        account: Uuid,
        id: Uuid,
        submit: impl FnOnce(&mut Self, &Draft) -> Result<Submission>,
    ) -> Result<DeliveryReceipt> {
        let draft = self
            .draft(account, id)?
            .ok_or_else(|| MailError::Invalid("Draft was removed.".into()))?;
        let submission = submit(self, &draft)?;
        Ok(DeliveryReceipt {
            submission,
            cleanup_error: self
                .clear_draft(account, id)
                .and_then(|()| self.remove_draft_copies(account, id, None))
                .err(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::{Account, Attachment, Provider};
    #[test]
    fn only_a_confirmed_delivery_removes_the_persisted_message() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(dir.path()).unwrap();
        let account = Account::new("author@example.com", Provider::Gmail).unwrap();
        engine
            .db
            .execute(
                "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
                rusqlite::params![
                    account.id.to_string(),
                    account.email,
                    serde_json::to_string(&account).unwrap()
                ],
            )
            .unwrap();
        let id = Uuid::new_v4();
        let draft = Draft {
            body: "A saved version".into(),
            attachments: vec![Attachment {
                name: "draft.txt".into(),
                bytes: vec![1, 2, 3],
            }],
            ..Default::default()
        };
        engine.save_draft(account.id, id, &draft).unwrap();
        let simulated_failure = |_: &mut Engine, saved: &Draft| {
            assert_eq!(saved.body, "A saved version");
            assert_eq!(saved.attachments[0].bytes, [1, 2, 3]);
            Err(MailError::Invalid("Offline".into()))
        };
        assert!(
            engine
                .deliver_saved_draft(account.id, id, simulated_failure)
                .is_err()
        );
        let mut reopened = Engine::open_at(dir.path()).unwrap();
        assert!(reopened.draft(account.id, id).unwrap().is_some());
        reopened.db.execute_batch("CREATE TRIGGER keep_draft BEFORE DELETE ON drafts BEGIN SELECT RAISE(FAIL,'busy'); END").unwrap();
        let receipt = reopened
            .deliver_saved_draft(account.id, id, |_, _| Ok(Submission::Sent))
            .unwrap();
        assert!(matches!(receipt.submission, Submission::Sent));
        assert!(receipt.cleanup_error.is_some());
        reopened
            .db
            .execute_batch("DROP TRIGGER keep_draft")
            .unwrap();
        let receipt = reopened
            .deliver_saved_draft(account.id, id, |_, _| Ok(Submission::Sent))
            .unwrap();
        assert!(receipt.cleanup_error.is_none());
        assert!(reopened.draft(account.id, id).unwrap().is_none());
        assert!(
            reopened
                .deliver_saved_draft(account.id, id, |_, _| panic!(
                    "missing drafts cannot submit"
                ))
                .is_err()
        );
    }
}
