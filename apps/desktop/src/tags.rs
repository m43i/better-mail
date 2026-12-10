//! Device-local tags shared by conversations and appointments.
use crate::{i18n::Label, state::State};
use mail_core::Uuid;
use mail_engine::{
    Engine,
    tags::{Tag, TagBook, TagColor, TagTarget},
    threads::{Member, MessageKey},
};
use rune::TextEdit;

#[derive(Default)]
pub struct TagEditor {
    /// `None` creates a new tag.
    pub id: Option<Uuid>,
    pub name: TextEdit,
    pub color: TagColor,
    /// A new tag is added to this item after it is saved.
    pub assign: Option<TagTarget>,
    pub confirm_delete: bool,
    pub error: String,
    pub return_to: String,
}

#[derive(Default)]
pub struct Tags {
    pub book: TagBook,
    pub editor: Option<TagEditor>,
    /// The tag whose conversations the mail list shows.
    pub mail: Option<Uuid>,
    /// The item whose full tag list is expanded for choosing.
    pub picker: Option<TagTarget>,
    /// A sidebar tag's context menu.
    pub menu: Option<TagMenu>,
    pub(crate) request: u64,
}

/// The context menu of a tag in the mail sidebar.
pub struct TagMenu {
    pub id: Uuid,
    pub point: rune::PointerPress,
    /// The row that takes focus back when the menu closes.
    pub return_to: String,
}

impl State {
    pub fn reload_tags(&mut self) {
        let Some(handle) = self.handle.clone() else {
            return;
        };
        self.tags.request = self.tags.request.wrapping_add(1);
        let request = self.tags.request;
        std::thread::spawn(move || {
            let result = Engine::open().and_then(|e| e.tag_book());
            handle.update(move |s, _| {
                if s.tags.request != request {
                    return;
                }
                match result {
                    Ok(book) => s.tags.book = book,
                    Err(err) => s.notice = err.to_string(),
                }
            });
        });
    }

    /// The conversation a message belongs to, as a tag target.
    pub fn conversation_target(&self, key: &MessageKey) -> Option<TagTarget> {
        self.thread_for(key).map(|t| TagTarget::Conversation(t.id))
    }

    pub fn set_tag(&mut self, target: TagTarget, tag: Uuid, on: bool) {
        self.save_choice(crate::mail_edits::Choice::Tag(target, tag, on));
    }

    pub fn toggle_tag(&mut self, target: TagTarget, tag: Uuid) {
        let on = !self.has_tag(&target, tag);
        self.set_tag(target, tag, on);
    }

    pub fn new_tag(&mut self, assign: Option<TagTarget>, return_to: &str) {
        let used: Vec<_> = self.tags.book.tags().iter().map(|t| t.color).collect();
        let color = TagColor::ALL
            .into_iter()
            .find(|c| !used.contains(c))
            .unwrap_or_default();
        self.tags.editor = Some(TagEditor {
            id: None,
            name: TextEdit::default(),
            color,
            assign,
            confirm_delete: false,
            error: String::new(),
            return_to: return_to.into(),
        });
    }

    /// Opens the editor of the tag whose context menu is open, asking to delete it if `delete`.
    pub fn edit_tag_from_menu(&mut self, delete: bool) {
        let Some(menu) = self.tags.menu.take() else {
            return;
        };
        self.edit_tag(menu.id, &menu.return_to);
        if let Some(editor) = &mut self.tags.editor {
            editor.confirm_delete = delete;
        }
    }

    pub fn edit_tag(&mut self, id: Uuid, return_to: &str) {
        let Some(tag) = self.tags.book.get(id) else {
            return;
        };
        self.tags.editor = Some(TagEditor {
            id: Some(id),
            name: TextEdit::new(&tag.name),
            color: tag.color,
            assign: None,
            confirm_delete: false,
            error: String::new(),
            return_to: return_to.into(),
        });
    }

    pub fn save_tag_editor(&mut self) {
        let Some(editor) = &mut self.tags.editor else {
            return;
        };
        let (id, color, assign) = (editor.id, editor.color, editor.assign.clone());
        let name = match self.tags.book.check_name(id, &editor.name.text) {
            Ok(name) => name,
            Err(err) => {
                editor.error = err.to_string();
                return;
            }
        };
        let rule_id = (editor.return_to == "rule-new-tag")
            .then(|| self.rules.editor.as_ref().map(|form| form.rule.id))
            .flatten();
        let finish = move |s: &mut State, id| {
            if let Some(form) = &mut s.rules.editor
                && Some(form.rule.id) == rule_id
                && !form.rule.tags.contains(&id)
            {
                form.rule.tags.push(id);
            }
            s.tags.editor = None;
        };
        if self.handle.is_none() {
            let tag = Tag {
                id: id.unwrap_or_else(Uuid::new_v4),
                name,
                color,
            };
            self.tags.book.upsert(tag.clone());
            if let Some(target) = assign {
                self.tags.book.set(&target, tag.id, true);
            }
            finish(self, tag.id);
            return;
        }
        self.run_with_result(
            Label::Working,
            move |e| {
                let tag = e.save_tag(id, &name, color)?;
                if let Some(target) = &assign {
                    e.set_tag(target, tag.id, true)?;
                }
                Ok((e.tag_book()?, tag.id))
            },
            move |s, result| match result {
                Ok((book, id)) => {
                    s.tags.book = book;
                    finish(s, id);
                }
                Err(err) => {
                    if let Some(editor) = &mut s.tags.editor {
                        editor.error = err.to_string();
                    }
                }
            },
        );
    }

    pub fn delete_tag_editor(&mut self) {
        let Some(id) = self.tags.editor.as_ref().and_then(|e| e.id) else {
            return;
        };
        let forget = move |s: &mut State| {
            s.tags.editor = None;
            if s.tags.mail == Some(id) {
                s.all_inboxes();
            }
            if s.calendar.preferences.hidden_tags.remove(&id) {
                let prefs = s.calendar.preferences.clone();
                if let Some(handle) = s.handle.clone() {
                    std::thread::spawn(move || {
                        let saved = Engine::open().and_then(|e| e.set_calendar_preferences(&prefs));
                        if let Err(err) = saved {
                            handle.update(move |s, _| s.notice = err.to_string());
                        }
                    });
                }
            }
        };
        if self.handle.is_none() {
            self.tags.book.remove(id);
            forget(self);
            return;
        }
        self.run(
            Label::Working,
            move |e| {
                e.delete_tag(id)?;
                e.tag_book()
            },
            move |s, book| {
                s.tags.book = book;
                forget(s);
            },
        );
    }

    /// Shows the conversations carrying a tag, from every pile and account.
    pub fn show_tag(&mut self, tag: Uuid) {
        self.show_pile(mail_engine::threads::Pile::Inbox);
        self.tags.mail = Some(tag);
        self.reload_tags();
    }

    /// Rows of the open tag view, newest first, after search filters and grouping.
    pub fn tag_rows(&self, tag: Uuid) -> Vec<&Member> {
        self.conversation_rows(|t| self.has_tag(&TagTarget::Conversation(t.id), tag))
    }
}
