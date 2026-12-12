//! Colored tags that organize conversations and appointments on this device.
//!
//! Tags never change a provider message, label, category or calendar. Appointments are keyed by
//! their calendar source (`None` for the on-device calendar) and identifier. Every occurrence of
//! an on-device series shares its master's tags.
use crate::{Engine, LocalAppointment};
use mail_core::{MailError, Result, Uuid, service};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::{BTreeSet, HashMap};

/// The maximum number of characters in a tag name.
pub const NAME_LIMIT: usize = 40;

/// A named hue. Interfaces choose the exact shade for their light or dark surface.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum TagColor {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    #[default]
    Blue,
    Purple,
    Pink,
    Gray,
}

impl TagColor {
    pub const ALL: [Self; 9] = [
        Self::Red,
        Self::Orange,
        Self::Yellow,
        Self::Green,
        Self::Teal,
        Self::Blue,
        Self::Purple,
        Self::Pink,
        Self::Gray,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Self::Red => "red",
            Self::Orange => "orange",
            Self::Yellow => "yellow",
            Self::Green => "green",
            Self::Teal => "teal",
            Self::Blue => "blue",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Gray => "gray",
        }
    }
    /// Unknown keys from a newer client fall back to gray so the tag stays usable.
    pub fn from_key(key: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|c| c.key() == key)
            .unwrap_or(Self::Gray)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub id: Uuid,
    pub name: String,
    pub color: TagColor,
}

/// The item a tag is attached to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum TagTarget {
    /// A private conversation from [`crate::threads::ThreadBook`].
    Conversation(Uuid),
    /// An appointment in a provider calendar (`Some(account)`) or the on-device calendar (`None`).
    Appointment { source: Option<Uuid>, id: String },
}

impl TagTarget {
    /// On-device occurrences of a series resolve to the series so they share its tags.
    pub fn appointment(source: Option<Uuid>, id: &str) -> Self {
        let id = match source {
            None => LocalAppointment::master_id(id),
            Some(_) => id,
        };
        Self::Appointment {
            source,
            id: id.to_owned(),
        }
    }
}

/// All tags, in name order, and their assignments.
#[derive(Clone, Debug, Default)]
pub struct TagBook {
    tags: Vec<Tag>,
    assigned: HashMap<TagTarget, BTreeSet<Uuid>>,
}

impl TagBook {
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }
    pub fn get(&self, id: Uuid) -> Option<&Tag> {
        self.tags.iter().find(|t| t.id == id)
    }
    /// Tags on an item, in name order.
    pub fn on(&self, target: &TagTarget) -> Vec<&Tag> {
        let Some(ids) = self.assigned.get(&self.normalize(target)) else {
            return vec![];
        };
        self.tags.iter().filter(|t| ids.contains(&t.id)).collect()
    }
    pub fn has(&self, target: &TagTarget, tag: Uuid) -> bool {
        self.assigned
            .get(&self.normalize(target))
            .is_some_and(|ids| ids.contains(&tag))
    }
    /// Number of conversations and appointments carrying a tag.
    pub fn count(&self, tag: Uuid) -> usize {
        self.assigned.values().filter(|s| s.contains(&tag)).count()
    }
    /// Conversations carrying a tag.
    pub fn conversations(&self, tag: Uuid) -> impl Iterator<Item = Uuid> + '_ {
        self.assigned
            .iter()
            .filter_map(move |(target, ids)| match target {
                TagTarget::Conversation(id) if ids.contains(&tag) => Some(*id),
                _ => None,
            })
    }
    fn normalize(&self, target: &TagTarget) -> TagTarget {
        match target {
            TagTarget::Appointment { source, id } => TagTarget::appointment(*source, id),
            other => other.clone(),
        }
    }
    /// Adds or replaces a tag in memory, keeping name order. Engines persist the same change.
    pub fn upsert(&mut self, tag: Tag) {
        self.tags.retain(|t| t.id != tag.id);
        self.tags.push(tag);
        self.tags
            .sort_by_cached_key(|t| (t.name.to_lowercase(), t.id));
    }
    pub fn remove(&mut self, id: Uuid) {
        self.tags.retain(|t| t.id != id);
        for ids in self.assigned.values_mut() {
            ids.remove(&id);
        }
        self.assigned.retain(|_, ids| !ids.is_empty());
    }
    pub fn set(&mut self, target: &TagTarget, tag: Uuid, on: bool) {
        let target = self.normalize(target);
        if on {
            if self.get(tag).is_some() {
                self.assigned.entry(target).or_default().insert(tag);
            }
        } else if let Some(ids) = self.assigned.get_mut(&target) {
            ids.remove(&tag);
            if ids.is_empty() {
                self.assigned.remove(&target);
            }
        }
    }
    /// Validates a proposed name against the other tags.
    pub fn check_name(&self, id: Option<Uuid>, name: &str) -> Result<String> {
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Err(MailError::Invalid("Enter a tag name.".into()));
        }
        if name.chars().count() > NAME_LIMIT {
            return Err(MailError::Invalid(format!(
                "Use at most {NAME_LIMIT} characters."
            )));
        }
        if self
            .tags
            .iter()
            .any(|t| Some(t.id) != id && t.name.to_lowercase() == name.to_lowercase())
        {
            return Err(MailError::Invalid("A tag with this name exists.".into()));
        }
        Ok(name)
    }
}

pub(crate) fn migrate(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS tags(id TEXT PRIMARY KEY, name TEXT NOT NULL COLLATE NOCASE UNIQUE,
            color TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS conversation_tags(
            thread TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
            tag TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE, PRIMARY KEY(thread,tag));
        CREATE TABLE IF NOT EXISTS appointment_tags(
            account TEXT REFERENCES accounts(id) ON DELETE CASCADE, event TEXT NOT NULL,
            tag TEXT NOT NULL REFERENCES tags(id) ON DELETE CASCADE);
        CREATE UNIQUE INDEX IF NOT EXISTS appointment_tags_unique
            ON appointment_tags(ifnull(account,''),event,tag);",
    )
    .map_err(db_error)
}

fn db_error(err: rusqlite::Error) -> MailError {
    service("Tags")(err)
}

fn uuid(value: String) -> Result<Uuid> {
    Uuid::parse_str(&value).map_err(service("Tag ID"))
}

/// Moves the tags of a conversation that is about to disappear onto its destination.
pub(crate) fn carry_conversation(
    tx: &rusqlite::Transaction<'_>,
    from: &str,
    to: &str,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO conversation_tags(thread,tag)
         SELECT ?2,tag FROM conversation_tags WHERE thread=?1",
        params![from, to],
    )?;
    Ok(())
}

/// Removes an appointment's tags after the appointment itself was deleted.
pub(crate) fn forget_appointment(db: &Connection, source: Option<Uuid>, id: &str) -> Result<()> {
    let TagTarget::Appointment { id, .. } = TagTarget::appointment(source, id) else {
        return Ok(());
    };
    db.execute(
        "DELETE FROM appointment_tags WHERE ifnull(account,'')=? AND event=?",
        params![source.map(|s| s.to_string()).unwrap_or_default(), id],
    )
    .map(|_| ())
    .map_err(db_error)
}

impl Engine {
    pub fn tag_book(&self) -> Result<TagBook> {
        let mut book = TagBook::default();
        let mut stmt = self
            .db
            .prepare("SELECT id,name,color FROM tags")
            .map_err(db_error)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(db_error)?;
        for row in rows {
            let (id, name, color) = row.map_err(db_error)?;
            book.upsert(Tag {
                id: uuid(id)?,
                name,
                color: TagColor::from_key(&color),
            });
        }
        let mut stmt = self
            .db
            .prepare("SELECT thread,tag FROM conversation_tags")
            .map_err(db_error)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map_err(db_error)?;
        for row in rows {
            let (thread, tag) = row.map_err(db_error)?;
            book.set(&TagTarget::Conversation(uuid(thread)?), uuid(tag)?, true);
        }
        let mut stmt = self
            .db
            .prepare("SELECT account,event,tag FROM appointment_tags")
            .map_err(db_error)?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
            .map_err(db_error)?;
        for row in rows {
            let (account, event, tag) = row.map_err(db_error)?;
            let source = account.map(uuid).transpose()?;
            book.set(&TagTarget::appointment(source, &event), uuid(tag)?, true);
        }
        Ok(book)
    }

    /// Creates a tag, or renames and recolors an existing one when `id` names it.
    pub fn save_tag(&mut self, id: Option<Uuid>, name: &str, color: TagColor) -> Result<Tag> {
        let book = self.tag_book()?;
        if let Some(id) = id
            && book.get(id).is_none()
        {
            return Err(MailError::Invalid("This tag has been removed.".into()));
        }
        let tag = Tag {
            id: id.unwrap_or_else(Uuid::new_v4),
            name: book.check_name(id, name)?,
            color,
        };
        self.db
            .execute(
                "INSERT INTO tags(id,name,color) VALUES(?,?,?)
                 ON CONFLICT(id) DO UPDATE SET name=excluded.name,color=excluded.color",
                params![tag.id.to_string(), tag.name, tag.color.key()],
            )
            .map_err(db_error)?;
        Ok(tag)
    }

    /// Deletes a tag and removes it from every item. The tagged items stay unchanged.
    pub fn delete_tag(&mut self, id: Uuid) -> Result<()> {
        self.db
            .execute("DELETE FROM tags WHERE id=?", [id.to_string()])
            .map_err(db_error)?;
        Ok(())
    }

    /// Adds (`on`) or removes a tag from an item.
    pub fn set_tag(&mut self, target: &TagTarget, tag: Uuid, on: bool) -> Result<()> {
        let tag_id = tag.to_string();
        let exists = |sql: &str, id: &str| -> Result<bool> {
            Ok(self
                .db
                .query_row(sql, [id], |_| Ok(()))
                .optional()
                .map_err(db_error)?
                .is_some())
        };
        if on && !exists("SELECT 1 FROM tags WHERE id=?", &tag_id)? {
            return Err(MailError::Invalid("This tag has been removed.".into()));
        }
        match TagTarget::clone(target) {
            TagTarget::Conversation(thread) => {
                let thread = thread.to_string();
                if on && !exists("SELECT 1 FROM threads WHERE id=?", &thread)? {
                    return Err(MailError::StaleMailbox);
                }
                let sql = if on {
                    "INSERT OR IGNORE INTO conversation_tags(thread,tag) VALUES(?,?)"
                } else {
                    "DELETE FROM conversation_tags WHERE thread=? AND tag=?"
                };
                self.db.execute(sql, params![thread, tag_id])
            }
            TagTarget::Appointment { source, id } => {
                let id = match source {
                    None => LocalAppointment::master_id(&id),
                    Some(_) => &id,
                };
                let account = source.map(|s| s.to_string());
                if on {
                    self.db.execute(
                        "INSERT OR IGNORE INTO appointment_tags(account,event,tag) VALUES(?,?,?)",
                        params![account, id, tag_id],
                    )
                } else {
                    self.db.execute(
                        "DELETE FROM appointment_tags WHERE ifnull(account,'')=? AND event=? AND tag=?",
                        params![account.unwrap_or_default(), id, tag_id],
                    )
                }
            }
        }
        .map_err(db_error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
