use crate::{Engine, Snapshot, cache::Key};
use mail_core::{MailError, MailSearch, PAGE_SIZE, Page, Result, Summary, Uuid, service};
use rusqlite::params;
use std::collections::HashSet;

const OFFLINE_CURSOR: &str = "offline-search:";

impl Engine {
    pub fn messages(
        &mut self,
        account: Uuid,
        folder: &str,
        query: &str,
        cursor: Option<&str>,
    ) -> Result<Snapshot<Page>> {
        self.search_messages(account, folder, &MailSearch::parse(query)?, cursor)
    }

    /// Search this folder, narrowing candidates on the provider before applying portable metadata filters.
    /// Each request inspects up to three server pages. The returned cursor continues even when none matched.
    pub fn search_messages(
        &mut self,
        account: Uuid,
        folder: &str,
        query: &MailSearch,
        cursor: Option<&str>,
    ) -> Result<Snapshot<Page>> {
        query.validate()?;
        if !query.account.is_empty() && !query.accepts_account(&self.account(account)?.email) {
            return Ok(Snapshot {
                value: Page::default(),
                warning: None,
            });
        }
        let encoded = query.encode();
        if let Some(offset) = cursor.and_then(|c| c.strip_prefix(OFFLINE_CURSOR)) {
            let start = offset.parse::<usize>().map_err(service("Search page"))?;
            let mut page = self.offline_page(
                account,
                folder,
                query,
                start,
                "Showing saved messages".into(),
            )?;
            // An imported folder continues from its local index as a matter of course.
            if encoded.is_empty() && self.history_imported(account, folder)? {
                page.warning = None;
                self.fill_snippets(account, folder, &mut page.value.messages)?;
            }
            return Ok(page);
        }
        let resource = serde_json::to_string(&(&encoded, cursor)).map_err(service("Page key"))?;
        let live = self.snapshot(
            account,
            Key {
                kind: "list",
                folder,
                resource: &resource,
            },
            |e, id| {
                let mut mailbox = e.mailbox(id)?;
                if encoded.is_empty() {
                    let known = |remote: &str| {
                        let key = crate::threads::MessageKey {
                            account: id,
                            folder: folder.into(),
                            id: remote.into(),
                        };
                        e.indexed_summary(&key).ok().flatten()
                    };
                    return mailbox.list_known(folder, cursor, &known);
                }
                let mut next = cursor.map(str::to_owned);
                for _ in 0..3 {
                    let page = mailbox.search(folder, query, next.as_deref())?;
                    if !page.messages.is_empty() || page.next.is_none() {
                        return Ok(page);
                    }
                    if next == page.next {
                        return Err(MailError::StaleMailbox);
                    }
                    next = page.next;
                }
                Ok(Page {
                    messages: Vec::new(),
                    next,
                })
            },
        );
        let mut snapshot = match live {
            Ok(s)
                if encoded.is_empty()
                    && cursor.is_none()
                    && s.warning.is_some()
                    && self.has_local_messages(account, folder)? =>
            {
                return self.offline_page(account, folder, query, 0, s.warning.unwrap_or_default());
            }
            Ok(s) => s,
            Err(error)
                if cursor.is_none()
                    && (!encoded.is_empty() || self.has_local_messages(account, folder)?) =>
            {
                return self.offline_page(
                    account,
                    folder,
                    query,
                    0,
                    format!("Showing saved messages · {error}"),
                );
            }
            Err(error) => return Err(error),
        };
        let complete_folder = encoded.is_empty()
            && cursor.is_none()
            && snapshot.value.next.is_none()
            && snapshot.warning.is_none();
        self.fill_snippets(account, folder, &mut snapshot.value.messages)?;
        self.index_messages(account, folder, &snapshot.value.messages, complete_folder)?;
        // Older pages of an imported folder read the local index, which now holds every
        // message on this page: an offset can repeat a row but never skip one.
        if encoded.is_empty()
            && cursor.is_none()
            && snapshot.value.next.is_some()
            && snapshot.warning.is_none()
            && self.history_imported(account, folder)?
        {
            snapshot.value.next = Some(format!("{OFFLINE_CURSOR}{PAGE_SIZE}"));
        }
        snapshot
            .value
            .messages
            .retain(|m| query.matches_headers(m, ""));
        if cursor.is_none() && (!query.text.is_empty() || !query.subject.is_empty()) {
            let named = self.indexed_matches(account, folder, query, true)?;
            let mut seen: HashSet<_> = snapshot
                .value
                .messages
                .iter()
                .map(|m| m.id.clone())
                .collect();
            snapshot
                .value
                .messages
                .extend(named.into_iter().filter(|m| seen.insert(m.id.clone())));
        }
        snapshot
            .value
            .messages
            .sort_by_cached_key(|m| std::cmp::Reverse(m.timestamp_ms()));
        Ok(snapshot)
    }
    fn has_local_messages(&self, account: Uuid, folder: &str) -> Result<bool> {
        self.db
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM thread_messages WHERE account=? AND folder=?)",
                params![account.to_string(), folder],
                |r| r.get(0),
            )
            .map_err(service("Saved folder"))
    }
    pub(super) fn offline_page(
        &self,
        account: Uuid,
        folder: &str,
        query: &MailSearch,
        start: usize,
        warning: String,
    ) -> Result<Snapshot<Page>> {
        if query.encode().is_empty() {
            let mut stmt=self.db.prepare_cached("SELECT data FROM thread_messages WHERE account=?1 AND folder=?2 ORDER BY json_extract(data,'$.received_at_ms') DESC,remote LIMIT ?3 OFFSET ?4").map_err(service("Saved folder"))?;
            let mut rows = stmt
                .query(params![
                    account.to_string(),
                    folder,
                    (PAGE_SIZE + 1) as i64,
                    i64::try_from(start).unwrap_or(i64::MAX)
                ])
                .map_err(service("Saved folder"))?;
            let mut messages = vec![];
            while let Some(row) = rows.next().map_err(service("Saved folder"))? {
                messages.push(
                    serde_json::from_slice(
                        row.get_ref(0)
                            .map_err(service("Saved folder"))?
                            .as_bytes()
                            .map_err(service("Saved folder"))?,
                    )
                    .map_err(service("Saved message"))?,
                );
            }
            let next = (messages.len() > PAGE_SIZE)
                .then(|| format!("{OFFLINE_CURSOR}{}", start.saturating_add(PAGE_SIZE)));
            messages.truncate(PAGE_SIZE);
            return Ok(Snapshot {
                value: Page { messages, next },
                warning: Some(warning),
            });
        }
        let matches = self.indexed_matches(account, folder, query, false)?;
        let end = start.saturating_add(PAGE_SIZE);
        let next = (end < matches.len()).then(|| format!("{OFFLINE_CURSOR}{end}"));
        Ok(Snapshot {
            value: Page {
                messages: matches.into_iter().skip(start).take(PAGE_SIZE).collect(),
                next,
            },
            warning: Some(warning),
        })
    }
    pub(super) fn indexed_matches(
        &self,
        account: Uuid,
        folder: &str,
        query: &MailSearch,
        private_only: bool,
    ) -> Result<Vec<Summary>> {
        // Extract just the searchable fields of cached letters; no attachments are deserialized.
        let mut stmt=self.db.prepare(
            "SELECT m.data,t.title,
             CASE WHEN ?4!='' THEN json_extract(c.data,'$.body') ELSE substr(json_extract(c.data,'$.body'),1,640) END,
             json_extract(c.data,'$.to'),json_array_length(c.data,'$.attachments')
             FROM thread_messages m JOIN threads t ON t.id=m.thread
             LEFT JOIN cache c ON c.account=m.account AND c.kind='letter' AND c.folder=m.folder AND c.resource=m.remote
             WHERE m.account=?1 AND m.folder=?2 AND (?3=0 OR t.title!='')"
        ).map_err(service("Search index"))?;
        let mut rows = stmt
            .query(params![
                account.to_string(),
                folder,
                private_only,
                &query.text
            ])
            .map_err(service("Search index"))?;
        let mut matches = Vec::new();
        while let Some(row) = rows.next().map_err(service("Search index"))? {
            let mut m: Summary =
                serde_json::from_slice(&row.get::<_, Vec<u8>>(0).map_err(service("Search index"))?)
                    .map_err(service("Search summary"))?;
            let title: String = row.get(1).map_err(service("Search index"))?;
            let body: Option<String> = row.get(2).map_err(service("Search index"))?;
            if m.snippet.is_empty()
                && let Some(body) = &body
            {
                m.snippet = mail_core::message_snippet(body);
            }
            if let Some(to) = row
                .get::<_, Option<String>>(3)
                .map_err(service("Search index"))?
            {
                m.to = to;
            }
            if let Some(count) = row
                .get::<_, Option<i64>>(4)
                .map_err(service("Search index"))?
            {
                m.has_attachments = Some(count > 0);
            }
            if query.matches_saved(&m, &title, body.as_deref().unwrap_or_default()) {
                matches.push(m);
            }
        }
        matches.sort_by_cached_key(|m| (std::cmp::Reverse(m.timestamp_ms()), m.id.clone()));
        Ok(matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mail_core::{Account, Letter, Provider};
    #[test]
    fn offline_search_uses_indexed_metadata_cached_bodies_and_stable_pages() {
        let dir = tempfile::tempdir().unwrap();
        let mut engine = Engine::open_at(dir.path()).unwrap();
        let account = Account::new("one@example.org", Provider::Gmail).unwrap();
        engine
            .db
            .execute(
                "INSERT INTO accounts(id,email,profile) VALUES(?,?,?)",
                params![
                    account.id.to_string(),
                    account.email,
                    serde_json::to_string(&account).unwrap()
                ],
            )
            .unwrap();
        let messages: Vec<_> = (0..42)
            .map(|i| Summary {
                id: i.to_string(),
                from: "Sender".into(),
                subject: "Receipt".into(),
                received_at_ms: Some(i),
                starred: true,
                ..Default::default()
            })
            .collect();
        engine
            .index_messages(account.id, "INBOX", &messages, true)
            .unwrap();
        let letter = Letter {
            to: "alex@example.org".into(),
            body: "Winter forecast".into(),
            ..Default::default()
        };
        engine.db.execute("INSERT INTO cache(account,kind,folder,resource,data) VALUES(?,'letter','INBOX','0',?)",
            params![account.id.to_string(),serde_json::to_vec(&letter).unwrap()]).unwrap();
        let mut reopened = Engine::open_at(dir.path()).unwrap();
        let saved = reopened.letter(account.id, "INBOX", "0").unwrap();
        assert_eq!(saved.value.body, "Winter forecast");
        assert!(
            saved.warning.is_none(),
            "opening a saved body must not contact the provider"
        );
        let mut legacy = messages[..2].to_vec();
        legacy[1].snippet = "Provider preview".into();
        engine
            .fill_snippets(account.id, "INBOX", &mut legacy)
            .unwrap();
        assert_eq!(legacy[0].snippet, "Winter forecast");
        assert_eq!(legacy[1].snippet, "Provider preview");
        let mut unrelated = messages[..1].to_vec();
        engine
            .fill_snippets(account.id, "Sent", &mut unrelated)
            .unwrap();
        assert!(unrelated[0].snippet.is_empty());
        engine
            .remember_snippet(account.id, "INBOX", "0", "Winter forecast")
            .unwrap();
        assert_eq!(
            engine
                .conversations()
                .unwrap()
                .conversations()
                .flat_map(|t| &t.members)
                .find(|m| m.key.id == "0")
                .unwrap()
                .mail
                .snippet,
            "Winter forecast"
        );
        let q = MailSearch::parse("Winter to:alex is:starred").unwrap();
        let result = engine
            .search_messages(account.id, "INBOX", &q, None)
            .unwrap();
        assert_eq!(result.value.messages.len(), 1);
        assert!(result.warning.is_some());
        assert_eq!(result.value.messages[0].id, "0");
        let q = MailSearch::parse("is:starred").unwrap();
        let first = engine
            .search_messages(account.id, "INBOX", &q, None)
            .unwrap();
        let next = engine
            .search_messages(account.id, "INBOX", &q, first.value.next.as_deref())
            .unwrap();
        assert_eq!(first.value.messages.len(), 40);
        assert_eq!(next.value.messages.len(), 2);
        assert_eq!(next.value.messages[0].id, "1");
        assert!(next.value.next.is_none());
        let mismatch = engine
            .messages(account.id, "INBOX", "account:other@example.org", None)
            .unwrap();
        assert!(mismatch.value.messages.is_empty() && mismatch.warning.is_none());
    }
}
