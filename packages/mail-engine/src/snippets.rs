use crate::Engine;
use mail_core::{Result, Summary, Uuid, message_snippet, service};
use rusqlite::params;
use std::collections::HashMap;

impl Engine {
    /// Load decoded local previews and fill missing provider previews for this page with locally saved body text in one query.
    pub(super) fn fill_snippets(
        &self,
        account: Uuid,
        folder: &str,
        page: &mut [Summary],
    ) -> Result<()> {
        let missing: Vec<_> = page.iter().map(|m| m.id.as_str()).collect();
        if missing.is_empty() {
            return Ok(());
        }
        let ids = serde_json::to_string(&missing).map_err(service("Message previews"))?;
        let mut stmt = self.db.prepare(
            "SELECT w.value, NULLIF(substr(json_extract(c.data,'$.body'),1,640),''), json_extract(t.data,'$.snippet')
             FROM json_each(?3) w
             LEFT JOIN thread_messages t ON t.account=?1 AND t.folder=?2 AND t.remote=w.value
             LEFT JOIN cache c ON c.account=?1 AND c.folder=?2 AND c.kind='letter' AND c.resource=w.value"
        ).map_err(service("Message previews"))?;
        let mut previews = HashMap::new();
        let mut rows = stmt
            .query(params![account.to_string(), folder, ids])
            .map_err(service("Message previews"))?;
        while let Some(row) = rows.next().map_err(service("Message previews"))? {
            if let Some(text) = row
                .get::<_, Option<String>>(1)
                .map_err(service("Message previews"))?
            {
                previews.insert(
                    row.get::<_, String>(0)
                        .map_err(service("Message previews"))?,
                    (message_snippet(&text), true),
                );
            } else if let Some(text) = row
                .get::<_, Option<String>>(2)
                .map_err(service("Message previews"))?
            {
                previews.insert(
                    row.get::<_, String>(0)
                        .map_err(service("Message previews"))?,
                    (text, false),
                );
            }
        }
        for item in page {
            if let Some((preview, decoded)) = previews.remove(&item.id)
                && (decoded || item.snippet.is_empty())
                && !preview.is_empty()
            {
                item.snippet = preview;
            }
        }

        Ok(())
    }
    pub(super) fn remember_snippet(
        &self,
        account: Uuid,
        folder: &str,
        id: &str,
        body: &str,
    ) -> Result<()> {
        let snippet = message_snippet(body);
        if !snippet.is_empty() {
            self.db.execute(
                "UPDATE thread_messages SET data=CAST(json_set(CAST(data AS TEXT),'$.snippet',?4) AS BLOB)
                 WHERE account=?1 AND folder=?2 AND remote=?3 AND coalesce(json_extract(data,'$.snippet'),'')!=?4",
                params![account.to_string(),folder,id,snippet],
            ).map_err(service("Message preview"))?;
        }
        Ok(())
    }
}
