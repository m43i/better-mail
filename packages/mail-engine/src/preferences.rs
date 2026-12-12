//! Mail defaults on this device. Signature and default-sender keys are account UUID strings.
use crate::{DeleteBehavior, DraftDestination, Engine};
use mail_core::{MailError, Result, service};
use rusqlite::{OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncInterval {
    Manual,
    #[default]
    OneMinute,
    FiveMinutes,
    FifteenMinutes,
    ThirtyMinutes,
}
impl SyncInterval {
    /// Automatic refresh cadence in minutes. Manual sync remains available for every setting.
    pub fn minutes(self) -> Option<u32> {
        match self {
            Self::Manual => None,
            Self::OneMinute => Some(1),
            Self::FiveMinutes => Some(5),
            Self::FifteenMinutes => Some(15),
            Self::ThirtyMinutes => Some(30),
        }
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailboxOptions {
    pub drafts: DraftDestination,
    pub delete: DeleteBehavior,
    /// Exact sender addresses permitted to load hosted images when their message is opened.
    pub allowed_image_senders: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailPreferences {
    pub mailboxes: BTreeMap<String, MailboxOptions>,
    pub signatures: BTreeMap<String, String>,
    pub default_sender: Option<String>,
    pub mark_read_on_open: bool,
    pub notify_new_mail: bool,
    pub notify_in_app: bool,
    pub notify_preview: bool,
    pub notify_badge: bool,
    pub notify_attention: bool,
    pub compact_list: bool,
    pub show_snippets: bool,
    pub group_by_conversation: bool,
    pub reply_all_by_default: bool,
    pub quote_replies: bool,
    pub bcc_self: bool,
    pub confirm_external_links: bool,
    pub sync_interval: SyncInterval,
    pub undo_send_seconds: u8,
}

// Account-dependent settings stay in foreign-keyed tables so removing a mailbox
// also removes its signature and default-sender selection from disk.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct StoredOptions {
    notify_new_mail: bool,
    notify_in_app: bool,
    notify_preview: bool,
    notify_badge: bool,
    notify_attention: bool,
    compact_list: bool,
    show_snippets: bool,
    group_by_conversation: bool,
    reply_all_by_default: bool,
    quote_replies: bool,
    bcc_self: bool,
    confirm_external_links: bool,
    sync_interval: SyncInterval,
    undo_send_seconds: u8,
}

impl Default for StoredOptions {
    fn default() -> Self {
        Self {
            notify_new_mail: false,
            notify_in_app: true,
            notify_preview: false,
            notify_badge: true,
            notify_attention: true,
            compact_list: false,
            show_snippets: true,
            group_by_conversation: true,
            reply_all_by_default: false,
            quote_replies: true,
            bcc_self: false,
            confirm_external_links: true,
            sync_interval: SyncInterval::OneMinute,
            undo_send_seconds: 0,
        }
    }
}

impl StoredOptions {
    fn into_preferences(self) -> MailPreferences {
        MailPreferences {
            mailboxes: BTreeMap::new(),
            signatures: BTreeMap::new(),
            default_sender: None,
            mark_read_on_open: true,
            notify_new_mail: self.notify_new_mail,
            notify_in_app: self.notify_in_app,
            notify_preview: self.notify_preview,
            notify_badge: self.notify_badge,
            notify_attention: self.notify_attention,
            compact_list: self.compact_list,
            show_snippets: self.show_snippets,
            group_by_conversation: self.group_by_conversation,
            reply_all_by_default: self.reply_all_by_default,
            quote_replies: self.quote_replies,
            bcc_self: self.bcc_self,
            confirm_external_links: self.confirm_external_links,
            sync_interval: self.sync_interval,
            undo_send_seconds: self.undo_send_seconds,
        }
    }
}

impl From<&MailPreferences> for StoredOptions {
    fn from(p: &MailPreferences) -> Self {
        Self {
            notify_new_mail: p.notify_new_mail,
            notify_in_app: p.notify_in_app,
            notify_preview: p.notify_preview,
            notify_badge: p.notify_badge,
            notify_attention: p.notify_attention,
            compact_list: p.compact_list,
            show_snippets: p.show_snippets,
            group_by_conversation: p.group_by_conversation,
            reply_all_by_default: p.reply_all_by_default,
            quote_replies: p.quote_replies,
            bcc_self: p.bcc_self,
            confirm_external_links: p.confirm_external_links,
            sync_interval: p.sync_interval,
            undo_send_seconds: p.undo_send_seconds,
        }
    }
}

impl MailPreferences {
    pub fn watches_new_mail(&self) -> bool {
        self.notify_new_mail || self.notify_in_app
    }
}

impl Default for MailPreferences {
    fn default() -> Self {
        StoredOptions::default().into_preferences()
    }
}

impl Engine {
    pub fn mail_preferences(&self) -> Result<MailPreferences> {
        let tx = self
            .db
            .unchecked_transaction()
            .map_err(service("Mail preferences"))?;
        let (default_sender, mark_read_on_open, data) = tx
            .query_row(
                "SELECT p.default_sender,p.mark_read_on_open,o.data FROM mail_preferences p LEFT JOIN mail_options o ON p.id=o.id WHERE p.id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get::<_,Option<Vec<u8>>>(2)?)),
            )
            .optional()
            .map_err(service("Mail preferences"))?
            .unwrap_or((None, true, None));
        let options = data
            .as_deref()
            .map(serde_json::from_slice::<StoredOptions>)
            .transpose()
            .map_err(service("Mail options"))?
            .unwrap_or_default();
        let signatures = {
            let mut rows = tx
                .prepare("SELECT account, signature FROM mail_signatures")
                .map_err(service("Signatures"))?;
            rows.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
                .map_err(service("Signatures"))?
                .collect::<rusqlite::Result<BTreeMap<_, _>>>()
                .map_err(service("Signatures"))?
        };
        let mut mailboxes = BTreeMap::new();
        {
            let mut query = tx
                .prepare("SELECT account,data FROM mailbox_options")
                .map_err(service("Mailbox settings"))?;
            let rows = query
                .query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
                })
                .map_err(service("Mailbox settings"))?;
            for row in rows {
                let (account, data) = row.map_err(service("Mailbox settings"))?;
                mailboxes.insert(
                    account,
                    serde_json::from_slice(&data).map_err(service("Mailbox settings"))?,
                );
            }
        }
        tx.commit().map_err(service("Mail preferences"))?;
        Ok(MailPreferences {
            mailboxes,
            signatures,
            default_sender,
            mark_read_on_open,
            ..options.into_preferences()
        })
    }

    /// Save a complete snapshot atomically. An account removed while its editor was open
    /// stays removed, and its stale settings do not prevent saving the other preferences.
    pub fn save_mail_preferences(&self, preferences: &MailPreferences) -> Result<()> {
        if !matches!(preferences.undo_send_seconds, 0 | 5 | 10 | 30) {
            return Err(MailError::Invalid(
                "Undo Send must be off or set to 5, 10 or 30 seconds.".into(),
            ));
        }
        let options = serde_json::to_vec(&StoredOptions::from(preferences))
            .map_err(service("Mail options"))?;
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)
            .map_err(service("Save mail preferences"))?;
        tx.execute(
            "INSERT INTO mail_preferences(id, default_sender, mark_read_on_open)
             VALUES(1, (SELECT id FROM accounts WHERE id=?1), ?2)
             ON CONFLICT(id) DO UPDATE SET default_sender=excluded.default_sender,
             mark_read_on_open=excluded.mark_read_on_open",
            params![preferences.default_sender, preferences.mark_read_on_open],
        )
        .map_err(service("Save mail preferences"))?;
        tx.execute("INSERT INTO mail_options(id,data) VALUES(1,?) ON CONFLICT(id) DO UPDATE SET data=excluded.data", [options]).map_err(service("Save mail options"))?;
        tx.execute("DELETE FROM mailbox_options", [])
            .map_err(service("Mailbox settings"))?;
        for (account, options) in &preferences.mailboxes {
            tx.execute(
                "INSERT INTO mailbox_options(account,data) SELECT id,?2 FROM accounts WHERE id=?1",
                params![
                    account,
                    serde_json::to_vec(options).map_err(service("Mailbox settings"))?
                ],
            )
            .map_err(service("Mailbox settings"))?;
        }
        tx.execute("DELETE FROM mail_signatures", [])
            .map_err(service("Save signatures"))?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO mail_signatures(account,signature) SELECT id,?2 FROM accounts WHERE id=?1",
            ).map_err(service("Save signatures"))?;
            for (account, signature) in &preferences.signatures {
                insert
                    .execute(params![account, signature])
                    .map_err(service("Save signature"))?;
            }
        }
        tx.commit().map_err(service("Save mail preferences"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::{Account, Provider};
    #[test]
    fn legacy_rows_and_partial_options_preserve_existing_choices_and_receive_new_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let db = Engine::open_at(directory.path()).unwrap();
        // Recreate the schema from the release before separate options existed.
        db.db
            .execute_batch("DROP TABLE mail_options; PRAGMA user_version=0;")
            .unwrap();
        db.db
            .execute(
                "INSERT INTO mail_preferences(id,mark_read_on_open) VALUES(1,0)",
                [],
            )
            .unwrap();
        drop(db);
        let db = Engine::open_at(directory.path()).unwrap();
        let legacy = MailPreferences {
            mark_read_on_open: false,
            ..Default::default()
        };
        assert_eq!(db.mail_preferences().unwrap(), legacy);
        db.db
            .execute(
                "INSERT INTO mail_options(id,data) VALUES(1,?)",
                [br#"{"compact_list":true,"group_by_conversation":false}"#.as_slice()],
            )
            .unwrap();
        let partial = MailPreferences {
            compact_list: true,
            group_by_conversation: false,
            ..legacy.clone()
        };
        assert_eq!(db.mail_preferences().unwrap(), partial);
        let preferences = MailPreferences {
            notify_new_mail: true,
            notify_in_app: false,
            notify_preview: true,
            notify_badge: false,
            notify_attention: false,
            compact_list: true,
            show_snippets: false,
            group_by_conversation: false,
            reply_all_by_default: true,
            quote_replies: false,
            bcc_self: true,
            confirm_external_links: false,
            sync_interval: SyncInterval::Manual,
            undo_send_seconds: 10,
            ..legacy
        };
        db.save_mail_preferences(&preferences).unwrap();
        let invalid = MailPreferences {
            undo_send_seconds: 11,
            mark_read_on_open: true,
            ..preferences.clone()
        };
        assert!(db.save_mail_preferences(&invalid).is_err());
        drop(db);
        let db = Engine::open_at(directory.path()).unwrap();
        assert_eq!(db.mail_preferences().unwrap(), preferences);
        for (interval, minutes) in [
            (SyncInterval::OneMinute, Some(1)),
            (SyncInterval::FiveMinutes, Some(5)),
            (SyncInterval::FifteenMinutes, Some(15)),
            (SyncInterval::ThirtyMinutes, Some(30)),
            (SyncInterval::Manual, None),
        ] {
            let option = MailPreferences {
                sync_interval: interval,
                ..preferences.clone()
            };
            db.save_mail_preferences(&option).unwrap();
            assert_eq!(
                db.mail_preferences().unwrap().sync_interval.minutes(),
                minutes
            );
        }
    }

    #[test]
    fn preferences_keep_surviving_signatures_when_an_account_is_deleted_and_store_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let db = Engine::open_at(dir.path()).unwrap();
        assert_eq!(db.mail_preferences().unwrap(), MailPreferences::default());
        let make_account = |address| {
            let account = Account::new(address, Provider::Gmail).unwrap();
            let id = account.id.to_string();
            db.db
                .execute(
                    "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
                    params![id, address, serde_json::to_string(&account).unwrap()],
                )
                .unwrap();
            id
        };
        let work = make_account("team@example.org");
        let home = make_account("home@example.org");
        db.db
            .execute(
                "INSERT INTO mailbox_options VALUES(?,?)",
                params![home, br#"{"drafts":"Device","delete":"Trash"}"#.as_slice()],
            )
            .unwrap();
        assert!(
            db.mail_preferences().unwrap().mailboxes[&home]
                .allowed_image_senders
                .is_empty()
        );

        let prefs = MailPreferences {
            mailboxes: [(
                work.clone(),
                crate::MailboxOptions {
                    allowed_image_senders: ["news@example.org".into()].into(),
                    ..Default::default()
                },
            )]
            .into(),
            signatures: [
                (work.clone(), "Alex\nAccounts team".into()),
                (home.clone(), "Alex".into()),
            ]
            .into_iter()
            .collect(),
            default_sender: Some(work.clone()),
            mark_read_on_open: false,
            ..Default::default()
        };
        db.save_mail_preferences(&prefs).unwrap();
        drop(db);
        let db = Engine::open_at(dir.path()).unwrap();
        assert_eq!(db.mail_preferences().unwrap(), prefs);
        db.db
            .execute("DELETE FROM accounts WHERE id=?", [work])
            .unwrap();
        drop(db);
        let db = Engine::open_at(dir.path()).unwrap();
        let retained = MailPreferences {
            signatures: [(home, "Alex".into())].into_iter().collect(),
            default_sender: None,
            mark_read_on_open: false,
            ..Default::default()
        };
        assert_eq!(db.mail_preferences().unwrap(), retained);
        db.save_mail_preferences(&prefs).unwrap();
        assert_eq!(db.mail_preferences().unwrap(), retained);
        db.save_mail_preferences(&MailPreferences::default())
            .unwrap();
        assert_eq!(db.mail_preferences().unwrap(), MailPreferences::default());
    }
}
