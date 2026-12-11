//! Compact, account-scoped recipient history. The receipt is shared by all folder copies
//! of an internet message, so refreshing a page never increases a sender's frequency.
use super::*;
use mail_core::{Draft, FolderRole, Summary};
use rusqlite::{Connection, OptionalExtension};
use std::collections::HashMap;
use std::ops::Deref;

pub(crate) const SCHEMA:&str="
CREATE TABLE IF NOT EXISTS recipient_receipts(account TEXT REFERENCES accounts(id) ON DELETE CASCADE, identity TEXT, PRIMARY KEY(account,identity)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS recipient_activity(account TEXT REFERENCES accounts(id) ON DELETE CASCADE,email TEXT COLLATE NOCASE,name TEXT NOT NULL,received INTEGER NOT NULL,sent INTEGER NOT NULL,submitted INTEGER NOT NULL,latest INTEGER NOT NULL, PRIMARY KEY(email,account)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS recipient_backfill(id INTEGER PRIMARY KEY CHECK(id=1), last_row INTEGER NOT NULL,done INTEGER NOT NULL);
INSERT OR IGNORE INTO recipient_backfill SELECT 1,0,NOT EXISTS(SELECT 1 FROM thread_messages);";

fn db(e: rusqlite::Error) -> MailError {
    service("Recipient history")(e)
}
fn observe(
    conn: &Connection,
    account: &str,
    headers: &str,
    counts: [i64; 3],
    time: i64,
) -> Result<()> {
    let Ok(boxes) = headers.parse::<Mailboxes>() else {
        return Ok(());
    };
    let mut seen = HashSet::new();
    let mut write=conn.prepare_cached("INSERT INTO recipient_activity VALUES(?1,?2,?3,?4,?5,?6,?7)
        ON CONFLICT(email,account) DO UPDATE SET received=received+excluded.received,sent=sent+excluded.sent,
        submitted=submitted+excluded.submitted,latest=max(latest,excluded.latest),name=CASE WHEN excluded.name!='' AND (name='' OR excluded.latest>=latest) THEN excluded.name ELSE name END").map_err(db)?;
    for m in boxes.iter() {
        let email = m.email.to_string().to_ascii_lowercase();
        if seen.insert(email.clone()) {
            write
                .execute(params![
                    account,
                    email,
                    m.name.as_deref().unwrap_or(""),
                    counts[0],
                    counts[1],
                    counts[2],
                    time
                ])
                .map_err(db)?;
        }
    }
    Ok(())
}
pub(crate) fn tracks_folder(conn: &Connection, account: &str, folder: &str) -> Result<bool> {
    let data:Option<String>=conn.query_row(
        "SELECT f.value FROM cache c,json_each(c.data) f WHERE c.account=?1 AND c.kind='folders' AND c.folder='' AND c.resource='' AND json_extract(f.value,'$.id')=?2 LIMIT 1",
        params![account,folder],|row|row.get(0)).optional().map_err(db)?;
    let role = match data {
        Some(data) => serde_json::from_str::<mail_core::Folder>(&data)
            .map_err(service("Saved folder"))?
            .effective_role(),
        None => FolderRole::from_mailbox_name(folder),
    };
    Ok(!matches!(
        role,
        FolderRole::Drafts | FolderRole::Outbox | FolderRole::Spam | FolderRole::Trash
    ))
}
pub(crate) fn index(
    conn: &Connection,
    account: &str,
    own: &str,
    folder: &str,
    item: &Summary,
) -> Result<()> {
    let identity = match item.internet_id.as_deref().filter(|s| !s.is_empty()) {
        Some(mid) => format!("mid:{mid}"),
        None => {
            serde_json::to_string(&(folder, &item.id)).map_err(service("Recipient identity"))?
        }
    };
    if conn
        .prepare_cached("INSERT OR IGNORE INTO recipient_receipts VALUES(?,?)")
        .map_err(db)?
        .execute(params![account, identity])
        .map_err(db)?
        == 0
    {
        return Ok(());
    }
    let sent = contains_address(&item.from, own);
    observe(
        conn,
        account,
        if sent { &item.to } else { &item.from },
        if sent { [0, 1, 0] } else { [1, 0, 0] },
        item.timestamp_ms().unwrap_or(0),
    )
}
pub(crate) fn submitted(conn: &Connection, account: Uuid, draft: &Draft) -> Result<()> {
    let headers = [draft.to.as_str(), draft.cc.as_str(), draft.bcc.as_str()]
        .into_iter()
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let tx = conn.unchecked_transaction().map_err(db)?;
    observe(
        &tx,
        &account.to_string(),
        &headers,
        [0, 0, 1],
        chrono::Utc::now().timestamp_millis(),
    )?;
    tx.commit().map_err(db)
}

#[derive(Default)]
pub struct ContactDirectory {
    people: Vec<Contact>,
    search: Vec<SearchEntry>,
    last: std::cell::RefCell<Option<Lookup>>,
}
struct Lookup {
    query: String,
    account: Option<Uuid>,
    excluded: HashSet<String>,
    day: i64,
    indices: Vec<usize>,
}
#[derive(Default)]
struct SearchEntry {
    name: String,
    email: String,
    history: Vec<Activity>,
}
struct Activity {
    account: Uuid,
    received: u32,
    sent: u32,
    latest: i64,
}
impl Deref for ContactDirectory {
    type Target = [Contact];
    fn deref(&self) -> &Self::Target {
        &self.people
    }
}
impl FromIterator<Contact> for ContactDirectory {
    fn from_iter<I: IntoIterator<Item = Contact>>(items: I) -> Self {
        let people: Vec<_> = items.into_iter().collect();
        let search = people
            .iter()
            .map(|p| SearchEntry {
                // A contact without a name goes by its organization, as it is listed.
                name: if p.name.is_empty() {
                    &p.card.organization
                } else {
                    &p.name
                }
                .to_lowercase(),
                email: p.email.to_lowercase(),
                history: vec![],
            })
            .collect();
        Self {
            people,
            search,
            last: Default::default(),
        }
    }
}
impl ContactDirectory {
    /// Return the best five matches. Rank exact and prefix matches first, then saved contacts,
    /// recent exchanges and frequency. The active sender's history carries the most weight.
    pub fn suggest(
        &self,
        query: &str,
        account: Option<Uuid>,
        excluded: &HashSet<String>,
        now: i64,
    ) -> Vec<&Contact> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return vec![];
        }
        let day = now / 86_400_000;
        if let Some(last) = self.last.borrow().as_ref()
            && last.query == query
            && last.account == account
            && last.excluded == *excluded
            && last.day == day
        {
            return last.indices.iter().map(|i| &self.people[*i]).collect();
        }
        let words: Vec<_> = query.split_whitespace().collect();
        let mut best: Vec<((u8, u64), usize)> = Vec::with_capacity(6);
        for (i, (entry, p)) in self.search.iter().zip(&self.people).enumerate() {
            if entry.email.is_empty()
                || excluded.contains(&entry.email)
                || !words
                    .iter()
                    .all(|w| entry.name.contains(w) || entry.email.contains(w))
            {
                continue;
            }
            let exact = entry.email == query || entry.name == query;
            let prefix = entry.email.starts_with(&query)
                || entry.name.split_whitespace().any(|w| w.starts_with(&query));
            let mut weight = u64::from(p.is_saved()) * 48;
            for h in &entry.history {
                let days = now.saturating_sub(h.latest).max(0) as u64 / 86_400_000;
                let interactions =
                    u64::from(h.sent.min(32)) * 8 + u64::from(h.received.min(16)) * 2;
                let recency = if h.latest > 0 {
                    120 / (1 + days / 7)
                } else {
                    0
                };
                weight += (interactions + recency) * if Some(h.account) == account { 3 } else { 1 };
            }
            let score = (if exact { 2 } else { u8::from(prefix) }, weight);
            let pos = best.partition_point(|(s, _)| *s >= score);
            if pos < 5 {
                best.insert(pos, (score, i));
                best.truncate(5);
            }
        }
        let indices: Vec<_> = best.into_iter().map(|(_, i)| i).collect();
        let results = indices.iter().map(|i| &self.people[*i]).collect();
        self.last.replace(Some(Lookup {
            query,
            account,
            excluded: excluded.clone(),
            day,
            indices,
        }));
        results
    }
}
impl Engine {
    fn backfill_recipients(&self) -> Result<()> {
        let mut tracked = HashMap::new();
        while !self
            .db
            .query_row("SELECT done FROM recipient_backfill WHERE id=1", [], |r| {
                r.get::<_, bool>(0)
            })
            .map_err(db)?
        {
            let tx = rusqlite::Transaction::new_unchecked(
                &self.db,
                rusqlite::TransactionBehavior::Immediate,
            )
            .map_err(db)?;
            let mut last = None;
            {
                let mut stmt=tx.prepare("SELECT m.account,a.email,m.folder,m.data,m.rowid FROM thread_messages m JOIN accounts a ON m.account=a.id WHERE m.rowid>(SELECT last_row FROM recipient_backfill WHERE id=1) ORDER BY m.rowid LIMIT 256").map_err(db)?;
                let mut rows = stmt.query([]).map_err(db)?;
                while let Some(row) = rows.next().map_err(db)? {
                    let data = row
                        .get_ref(3)
                        .map_err(db)?
                        .as_bytes()
                        .map_err(service("Recipient history"))?;
                    let item: Summary =
                        serde_json::from_slice(data).map_err(service("Indexed message"))?;
                    let key = (
                        row.get::<_, String>(0).map_err(db)?,
                        row.get::<_, String>(2).map_err(db)?,
                    );
                    let include = match tracked.entry(key.clone()) {
                        std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            *e.insert(tracks_folder(&tx, &key.0, &key.1)?)
                        }
                    };
                    if include {
                        index(
                            &tx,
                            &key.0,
                            &row.get::<_, String>(1).map_err(db)?,
                            &key.1,
                            &item,
                        )?;
                    }
                    last = Some(row.get::<_, i64>(4).map_err(db)?);
                }
            }
            tx.execute("UPDATE recipient_backfill SET last_row=coalesce(?1,last_row),done=?1 IS NULL WHERE id=1",[last]).map_err(db)?;
            tx.commit().map_err(db)?;
        }
        Ok(())
    }

    pub fn contact_directory(&self) -> Result<ContactDirectory> {
        self.backfill_recipients()?;
        let mut people: BTreeMap<String, Contact> = BTreeMap::new();
        let mut saved = self
            .db
            .prepare("SELECT id,name,coalesce(email,''),card FROM contacts LEFT JOIN contact_addresses ON contact=id")
            .map_err(db)?;
        let mut rows = saved.query([]).map_err(db)?;
        // Contacts saved with a card keep it as it is; older ones gain the address books'.
        let mut own_cards = HashSet::new();
        while let Some(r) = rows.next().map_err(db)? {
            let email: String = r.get(2).map_err(db)?;
            let card: Option<String> = r.get(3).map_err(db)?;
            let card = match card {
                Some(card) => {
                    own_cards.insert(email.to_ascii_lowercase());
                    serde_json::from_str(&card).map_err(service("Saved contact"))?
                }
                None => ContactCard {
                    emails: vec![mail_core::CardField::new("", &email)],
                    ..Default::default()
                },
            };
            let id = Uuid::parse_str(&r.get::<_, String>(0).map_err(db)?)
                .map_err(service("Contact ID"))?;
            let contact = Contact {
                id: Some(id),
                provider_key: email.is_empty().then(|| format!("local:{id}")),
                name: r.get(1).map_err(db)?,
                email,
                card,
                ..Default::default()
            };
            people.insert(contact.key().to_ascii_lowercase(), contact);
        }
        for (account, contacts) in self.saved_address_books()? {
            for entry in contacts {
                let card = entry.card.trimmed();
                let mut emails: Vec<_> = card
                    .emails
                    .iter()
                    .filter_map(|e| e.value.parse::<lettre::Address>().ok())
                    .map(|s| s.to_string().to_ascii_lowercase())
                    .collect();
                emails.sort_unstable();
                emails.dedup();
                if emails.is_empty() && (!entry.name.is_empty() || card != ContactCard::default()) {
                    let key = format!("address-book:{account}:{}", entry.id);
                    people.insert(
                        key.clone(),
                        Contact {
                            name: entry.name,
                            accounts: vec![account],
                            address_books: vec![account],
                            provider_key: Some(key),
                            card,
                            ..Default::default()
                        },
                    );
                    continue;
                }
                for email in emails {
                    let own_card = own_cards.contains(&email);
                    let person = people.entry(email.clone()).or_insert_with(|| Contact {
                        email,
                        ..Default::default()
                    });
                    if person.id.is_none() && person.name.is_empty() {
                        person.name.clone_from(&entry.name);
                    }
                    if !person.address_books.contains(&account) {
                        person.address_books.push(account);
                        person.accounts.push(account);
                    }
                    if !own_card {
                        person.card.merge(&card);
                    }
                }
            }
        }
        let mut history: HashMap<String, Vec<Activity>> = HashMap::new();
        let mut stmt=self.db.prepare("SELECT account,email,name,received,max(sent,submitted),latest FROM recipient_activity r WHERE NOT EXISTS(SELECT 1 FROM accounts WHERE email=r.email) AND NOT EXISTS(SELECT 1 FROM hidden_correspondents WHERE email=r.email) ORDER BY email,latest DESC,account").map_err(db)?;
        let mut rows = stmt.query([]).map_err(db)?;
        while let Some(r) = rows.next().map_err(db)? {
            let email: String = r.get(1).map_err(db)?;
            let account = Uuid::parse_str(&r.get::<_, String>(0).map_err(db)?)
                .map_err(service("Contact account"))?;
            let person = people.entry(email.clone()).or_insert_with(|| Contact {
                email: email.clone(),
                ..Default::default()
            });
            if person.id.is_none() && person.name.is_empty() {
                person.name = r.get(2).map_err(db)?;
            }
            if !person.accounts.contains(&account) {
                person.accounts.push(account);
            }
            history.entry(email).or_default().push(Activity {
                account,
                received: r.get(3).map_err(db)?,
                sent: r.get(4).map_err(db)?,
                latest: r.get(5).map_err(db)?,
            });
        }
        let mut people: Vec<_> = people.into_values().collect();
        people.sort_by_cached_key(|c| {
            (
                !c.is_saved(),
                c.display_name().to_lowercase(),
                c.email.to_ascii_lowercase(),
            )
        });
        let mut directory: ContactDirectory = people.into_iter().collect();
        for entry in &mut directory.search {
            entry.history = history.remove(&entry.email).unwrap_or_default();
        }
        Ok(directory)
    }

    pub fn contacts(&self) -> Result<Vec<Contact>> {
        Ok(self.contact_directory()?.people)
    }
}
