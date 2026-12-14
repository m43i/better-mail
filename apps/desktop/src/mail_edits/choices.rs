use super::*;

impl State {
    pub(crate) fn stage_choice(&mut self, choice: Choice) -> u64 {
        let ticket = self.edits.ticket();
        self.edits.choices.push((ticket, choice));
        ticket
    }
    pub(crate) fn finish_choice(&mut self, ticket: u64, success: bool) {
        let Some(pos) = self.edits.choices.iter().position(|(id, _)| *id == ticket) else {
            return;
        };
        let (_, choice) = self.edits.choices.remove(pos);
        self.edits.changed();
        if success {
            match choice {
                Choice::Pile(id, pile) => {
                    self.book.set_pile(id, pile);
                    if self.unified
                        && self.tags.mail.is_none()
                        && self
                            .current_thread()
                            .is_some_and(|t| t.id == id && !self.keeps_in_view(t))
                    {
                        self.clear_reader();
                    }
                }
                Choice::Rename(id, name) => self.book.set_name(id, name),
                Choice::Tag(target, id, on) => {
                    self.tags.request = self.tags.request.wrapping_add(1);
                    self.tags.book.set(&target, id, on);
                }
            }
        }
    }
    pub(crate) fn shown_name<'a>(
        &'a self,
        thread: &'a mail_engine::threads::Conversation,
    ) -> &'a str {
        self.edits
            .choices
            .iter()
            .rev()
            .find_map(|(_, c)| match c {
                Choice::Rename(id, name) if *id == thread.id => Some(name.as_str()),
                _ => None,
            })
            .unwrap_or(&thread.name)
    }
    pub(crate) fn shown_title<'a>(
        &'a self,
        thread: &'a mail_engine::threads::Conversation,
    ) -> &'a str {
        let name = self.shown_name(thread);
        if name.is_empty() {
            thread
                .members
                .first()
                .map_or("", |m| m.mail.subject.as_str())
        } else {
            name
        }
    }
    pub(crate) fn shown_pile(&self, thread: &mail_engine::threads::Conversation) -> Pile {
        self.edits
            .choices
            .iter()
            .rev()
            .find_map(|(_, c)| match c {
                Choice::Pile(id, pile) if *id == thread.id => Some(*pile),
                _ => None,
            })
            .unwrap_or(thread.pile)
    }
    pub(crate) fn has_tag(&self, target: &TagTarget, tag: Uuid) -> bool {
        self.edits
            .choices
            .iter()
            .rev()
            .find_map(|(_, c)| match c {
                Choice::Tag(t, id, on) if t == target && *id == tag => Some(*on),
                _ => None,
            })
            .unwrap_or_else(|| self.tags.book.has(target, tag))
    }
    pub(crate) fn tag_count(&self, id: Uuid) -> usize {
        if self.edits.choices.is_empty() {
            return self
                .tags
                .book
                .conversations(id)
                .filter(|t| self.book.contains_thread(t))
                .count();
        }
        self.book
            .conversations()
            .filter(|t| self.has_tag(&TagTarget::Conversation(t.id), id))
            .count()
    }
    pub(crate) fn shown_tags(&self, target: &TagTarget) -> Vec<&Tag> {
        if self.edits.choices.is_empty() {
            return self.tags.book.on(target);
        }
        self.tags
            .book
            .tags()
            .iter()
            .filter(|t| self.has_tag(target, t.id))
            .collect()
    }
    pub(crate) fn save_choice(&mut self, choice: Choice) {
        let ticket = self.stage_choice(choice.clone());
        if self.handle.is_none() {
            self.finish_choice(ticket, true);
            return;
        }
        self.write_mail(
            move |e| match choice {
                Choice::Pile(id, pile) => {
                    e.edit_conversation(id, mail_engine::threads::ThreadEdit::File(pile))
                }
                Choice::Rename(id, name) => {
                    e.edit_conversation(id, mail_engine::threads::ThreadEdit::Rename(name))
                }
                Choice::Tag(target, id, on) => e.set_tag(&target, id, on),
            },
            move |s, r| {
                s.finish_choice(ticket, r.is_ok());
                s.reload_book();
                if let Err(e) = r {
                    s.notice = e.to_string();
                }
            },
        );
    }
}
