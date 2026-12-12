//! Folder roles are independent of opaque provider IDs and user-visible translations.
use crate::Folder;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
pub enum FolderRole {
    #[default]
    Unknown,
    Custom,
    Inbox,
    Sent,
    Drafts,
    Archive,
    Spam,
    Trash,
    AllMail,
    Starred,
    Important,
    Outbox,
    Unread,
}

impl FolderRole {
    /// Fallback for providers without role metadata, restricted to standard mailbox names.
    pub fn from_mailbox_name(name: &str) -> Self {
        match name.trim().to_lowercase().as_str() {
            "inbox" | "posteingang" | "boîte de réception" => Self::Inbox,
            "sent"
            | "sent items"
            | "sent messages"
            | "sent mail"
            | "gesendet"
            | "gesendete elemente"
            | "envoyés"
            | "éléments envoyés"
            | "messages envoyés" => Self::Sent,
            "drafts" | "draft" | "entwürfe" | "brouillons" => Self::Drafts,
            "archive" | "archives" | "archiv" => Self::Archive,
            "junk"
            | "junk e-mail"
            | "junk email"
            | "junk-e-mail"
            | "spam"
            | "bulk mail"
            | "courrier indésirable"
            | "indésirables" => Self::Spam,
            "trash"
            | "bin"
            | "deleted items"
            | "deleted messages"
            | "papierkorb"
            | "gelöschte elemente"
            | "corbeille"
            | "éléments supprimés" => Self::Trash,
            "all mail" | "alle nachrichten" | "tous les messages" => Self::AllMail,
            "starred" | "flagged" => Self::Starred,
            "outbox" | "postausgang" | "boîte d’envoi" => Self::Outbox,
            _ => Self::Custom,
        }
    }
}

impl Folder {
    pub fn custom(id: String, name: String) -> Self {
        Self {
            id,
            name,
            role: FolderRole::Custom,
            inbox: false,
        }
    }

    pub fn valid_name(name: &str) -> bool {
        !name.trim().is_empty() && !name.contains(char::is_control)
    }

    pub fn effective_role(&self) -> FolderRole {
        if self.inbox {
            FolderRole::Inbox
        } else if self.role == FolderRole::Unknown {
            FolderRole::from_mailbox_name(&self.name)
        } else {
            self.role
        }
    }
}
