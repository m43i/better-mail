use super::{Field, FilingRule, conditions, for_inbox};
use crate::Engine;
use mail_core::{Letter, Result, Summary, Uuid, service};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::collections::HashMap;

enum Decision<'a> {
    NoMatch,
    NeedsBody,
    Match(&'a FilingRule),
}

fn decide<'a>(rules: &'a [FilingRule], mail: &Summary, body: Option<&str>) -> Decision<'a> {
    for rule in rules {
        match conditions::evaluate(&rule.groups, mail, body) {
            Some(true) => return Decision::Match(rule),
            None => return Decision::NeedsBody,
            Some(false) => {}
        }
    }
    Decision::NoMatch
}

fn identity(folder: &str, mail: &Summary) -> Result<String> {
    match mail.internet_id.as_deref().filter(|id| !id.is_empty()) {
        Some(id) => Ok(format!("mid:{id}")),
        None => serde_json::to_string(&(folder, &mail.id)).map_err(service("Mail identifier")),
    }
}

fn cached_body(db: &Connection, account: &str, folder: &str, id: &str) -> Result<Option<String>> {
    let data: Option<Vec<u8>> = db
        .query_row(
            "SELECT data FROM cache WHERE account=? AND kind='letter' AND folder=? AND resource=?",
            params![account, folder, id],
            |r| r.get(0),
        )
        .optional()
        .map_err(service("Saved message"))?;
    data.map(|bytes| {
        serde_json::from_slice::<Letter>(&bytes)
            .map(|l| l.body)
            .map_err(service("Saved message"))
    })
    .transpose()
}

/// Resolve only bodies that can affect the first matching rule, before taking SQLite's write lock.
pub(crate) fn prepare_bodies(
    engine: &mut Engine,
    account: Uuid,
    folder: &str,
    items: &[Summary],
) -> Result<HashMap<String, String>> {
    let mut bodies = HashMap::new();
    let rules = for_inbox(&engine.db, account, folder)?;
    if !rules
        .iter()
        .any(|r| r.groups.iter().flatten().any(|t| t.field == Field::Body))
    {
        return Ok(bodies);
    }
    let owner = account.to_string();
    let mut mailbox = None;
    for mail in items {
        if !matches!(decide(&rules, mail, None), Decision::NeedsBody) {
            continue;
        }
        let eligible: bool = engine.db.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM rule_receipts WHERE account=?1 AND identity=?4)
                AND (NOT EXISTS(SELECT 1 FROM thread_messages WHERE account=?1 AND folder=?2 AND remote=?3)
                    OR EXISTS(SELECT 1 FROM pending_filing WHERE account=?1 AND folder=?2 AND remote=?3))",
            params![owner, folder, mail.id, identity(folder, mail)?],
            |r| r.get(0),
        ).map_err(service("Filing rules"))?;
        if !eligible {
            continue;
        }
        let body = match cached_body(&engine.db, &owner, folder, &mail.id)? {
            Some(text) => Some(text),
            None => mailbox
                .get_or_insert_with(|| engine.mailbox(account).ok())
                .as_mut()
                .and_then(|m| m.read(folder, &mail.id).ok())
                .map(|letter| letter.body),
        };
        if let Some(text) = body {
            bodies.insert(mail.id.clone(), text);
        }
    }
    Ok(bodies)
}

pub(crate) struct Incoming<'a> {
    pub account: &'a str,
    pub folder: &'a str,
    pub mail: &'a Summary,
    pub thread: &'a str,
}
/// False leaves the rule pending. In particular NOT(body contains X) cannot run from a snippet.
pub(crate) fn apply(
    tx: &Transaction<'_>,
    rules: &[FilingRule],
    incoming: Incoming<'_>,
    body: Option<&str>,
    initial_pile: Option<&str>,
) -> Result<bool> {
    let Incoming {
        account,
        folder,
        mail,
        thread,
    } = incoming;
    if rules.is_empty() {
        return Ok(true);
    }
    let key = identity(folder, mail)?;
    let done: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM rule_receipts WHERE account=? AND identity=?)",
            params![account, key],
            |r| r.get(0),
        )
        .map_err(service("Filing rules"))?;
    if done {
        return Ok(true);
    }
    match decide(rules, mail, body) {
        Decision::NeedsBody => return Ok(false),
        Decision::NoMatch => {}
        Decision::Match(rule) => {
            if !rule.tag_only {
                tx.execute(
                    "UPDATE threads SET pile=? WHERE id=? AND (pile='inbox' OR pile=?)
                    AND NOT EXISTS(SELECT 1 FROM manually_filed_threads WHERE thread=?)",
                    params![rule.destination.key(), thread, initial_pile, thread],
                )
                .map_err(service("Apply filing rule"))?;
            }
            tx.execute("INSERT OR IGNORE INTO conversation_tags(thread,tag) SELECT ?,tag FROM filing_tags WHERE rule=?",
                params![thread,rule.id.to_string()]).map_err(service("Apply filing tags"))?;
        }
    }
    tx.execute(
        "INSERT OR IGNORE INTO rule_receipts(account,identity) VALUES(?,?)",
        params![account, key],
    )
    .map_err(service("Filing rules"))?;
    Ok(true)
}
