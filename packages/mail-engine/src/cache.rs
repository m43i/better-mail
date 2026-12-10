use crate::Engine;
use mail_core::{Change, Folder, Letter, Page, Result, Uuid, service};
use rusqlite::{OptionalExtension, params};
use serde::{Serialize, de::DeserializeOwned};

pub struct Snapshot<T> {
    pub value: T,
    pub warning: Option<String>,
}
pub(super) struct Key<'a> {
    pub(super) kind: &'static str,
    pub(super) folder: &'a str,
    pub(super) resource: &'a str,
}
impl Engine {
    pub(super) fn snapshot<T: Serialize + DeserializeOwned>(
        &mut self,
        id: Uuid,
        key: Key<'_>,
        fetch: impl FnOnce(&mut Engine, Uuid) -> Result<T>,
    ) -> Result<Snapshot<T>> {
        let live = fetch(self, id);
        let account = id.to_string();
        match live {
            Ok(value) => {
                let warning = self
                    .cache_store(&account, &key, &value)
                    .err()
                    .map(|e| e.to_string());
                Ok(Snapshot { value, warning })
            }
            Err(error) => {
                let saved:Option<Vec<u8>>=self.db.query_row("SELECT data FROM cache WHERE account=? AND kind=? AND folder=? AND resource=?",params![account,key.kind,key.folder,key.resource],|r|r.get(0)).optional().map_err(service("Offline cache"))?;
                let Some(data) = saved else { return Err(error) };
                let value = serde_json::from_slice(&data).map_err(service("Offline cache"))?;
                Ok(Snapshot {
                    value,
                    warning: Some(format!("Showing the saved copy · {error}")),
                })
            }
        }
    }
    fn cache_store<T: Serialize>(&mut self, account: &str, key: &Key<'_>, value: &T) -> Result<()> {
        let bytes = serde_json::to_vec(value).map_err(service("Offline cache"))?;
        if bytes.len() > 16 * 1024 * 1024 {
            return Ok(());
        }
        let tx = self.db.transaction().map_err(service("Offline cache"))?;
        tx.execute(
            "INSERT OR REPLACE INTO cache(account,kind,folder,resource,data) VALUES(?,?,?,?,?)",
            params![account, key.kind, key.folder, key.resource, bytes],
        )
        .map_err(service("Offline cache"))?;
        tx.execute("DELETE FROM cache WHERE rowid IN (SELECT rowid FROM (SELECT rowid, sum(length(data)) OVER (ORDER BY rowid DESC) AS bytes FROM cache WHERE account=? AND kind!='folders') WHERE bytes>67108864)",[account]).map_err(service("Offline cache"))?;
        tx.commit().map_err(service("Offline cache"))
    }
    pub fn special_folder(&mut self, id: Uuid, role: mail_core::SpecialFolder) -> Result<String> {
        Ok(self
            .snapshot(
                id,
                Key {
                    kind: "special",
                    folder: "",
                    resource: role.exchange_name(),
                },
                |e, id| e.mailbox(id)?.special_folder(role),
            )?
            .value)
    }
    pub fn folders(&mut self, id: Uuid) -> Result<Snapshot<Vec<Folder>>> {
        self.snapshot(
            id,
            Key {
                kind: "folders",
                folder: "",
                resource: "",
            },
            |e, id| e.mailbox(id)?.folders(),
        )
    }
    pub fn letter(&mut self, id: Uuid, folder: &str, message: &str) -> Result<Snapshot<Letter>> {
        let mut result = self.snapshot(
            id,
            Key {
                kind: "letter",
                folder,
                resource: message,
            },
            |e, id| e.mailbox(id)?.read(folder, message),
        )?;
        if let Err(error) = self.remember_snippet(id, folder, message, &result.value.body) {
            result.warning.get_or_insert_with(|| error.to_string());
        }
        Ok(result)
    }
    pub fn change(
        &mut self,
        id: Uuid,
        folder: &str,
        message: &str,
        change: Change<'_>,
    ) -> Result<()> {
        let all_labels = matches!(change, Change::Permanent)
            && matches!(self.account(id)?.provider, mail_core::Provider::Gmail);
        self.mailbox(id)?.change(folder, message, change)?;
        // Keep cached pages and search results for this folder consistent with the server change.
        let account = id.to_string();
        let tx = self.db.transaction().map_err(service("Offline cache"))?;
        let mut stmt = tx
            .prepare(
                "SELECT rowid,data FROM cache WHERE account=? AND kind='list' AND (folder=? OR ?)",
            )
            .map_err(service("Offline cache"))?;
        let rows = stmt
            .query_map(params![account, folder, all_labels], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
            })
            .map_err(service("Offline cache"))?;
        for row in rows {
            let (rowid, data) = row.map_err(service("Offline cache"))?;
            let mut page: Page = serde_json::from_slice(&data).map_err(service("Offline cache"))?;
            let Some(pos) = page.messages.iter().position(|m| m.id == message) else {
                continue;
            };
            match change {
                Change::Read(v) => page.messages[pos].read = v,
                Change::Star(v) => page.messages[pos].starred = v,
                Change::Move(_) | Change::Archive | Change::Trash | Change::Permanent => {
                    page.messages.remove(pos);
                }
            }
            tx.execute(
                "UPDATE cache SET data=? WHERE rowid=?",
                params![
                    serde_json::to_vec(&page).map_err(service("Offline cache"))?,
                    rowid
                ],
            )
            .map_err(service("Offline cache"))?;
        }
        drop(stmt);
        if matches!(change, Change::Permanent) {
            tx.execute(
                "DELETE FROM cache WHERE account=? AND kind='letter' AND (folder=? OR ?4) AND resource=?3",
                params![account, folder, message,all_labels],
            )
            .map_err(service("Offline cache"))?;
        }
        match change {
            Change::Read(v) | Change::Star(v) => {
                let field = if matches!(change, Change::Read(_)) {
                    "$.read"
                } else {
                    "$.starred"
                };
                tx.execute("UPDATE thread_messages SET data=CAST(json_set(CAST(data AS TEXT),?,json(?)) AS BLOB) WHERE account=? AND folder=? AND remote=?",params![field,if v{"true"}else{"false"},account,folder,message]).map_err(service("Conversation message"))?;
            }
            _ => {
                tx.execute(
                    "DELETE FROM thread_messages WHERE account=? AND (folder=? OR ?4) AND remote=?3",
                    params![account, folder, message,all_labels],
                )
                .map_err(service("Conversation message"))?;
            }
        }
        tx.commit().map_err(service("Offline cache"))
    }
}
