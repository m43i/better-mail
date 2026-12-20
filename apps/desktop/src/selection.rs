//! Several messages chosen at once in the message list, and filing them together: from the bulk
//! toolbar, the keyboard, or by dragging rows onto sidebar piles, tags and account folders.
//!
//! A row stands for one message, or for its conversation when the list groups conversations.
//! Provider changes (move, archive, delete, read, star) apply to every message the row stands
//! for in the row's own folder; piles and tags apply to the row's conversation. Each item is
//! changed on its own, so a failure leaves the others done and keeps the failed rows selected.
use crate::{
    i18n::Label,
    state::{Action, State},
};
use mail_core::{SpecialFolder, Summary, Uuid};
use mail_engine::{
    DeleteBehavior,
    tags::TagTarget,
    threads::{MessageKey, Pile, ThreadEdit},
};

/// The rows chosen in the open message list.
#[derive(Default)]
pub struct Selection {
    revision: u64,
    keys: Vec<MessageKey>,
    /// Where a Shift range starts.
    anchor: Option<MessageKey>,
    /// Where Shift+arrow keys extend the range to.
    lead: Option<MessageKey>,
    /// Rows waiting for confirmation before they are deleted permanently.
    pub confirm_permanent: Option<Vec<MessageKey>>,
    pub menu: Option<BulkMenu>,
}

impl Selection {
    pub fn contains(&self, key: &MessageKey) -> bool {
        self.keys.contains(key)
    }
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }
    pub fn clear(&mut self) {
        *self = Self {
            revision: self.revision.wrapping_add(1),
            ..Self::default()
        };
    }
    fn toggle(&mut self, key: &MessageKey) {
        if let Some(index) = self.keys.iter().position(|k| k == key) {
            self.keys.remove(index);
        } else {
            self.keys.push(key.clone());
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BulkMenu {
    Move,
    Tag,
}

/// What a set of rows is filed into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Filing {
    Pile(Pile),
    /// A pile, and when the conversations return to the inbox, in Unix milliseconds. Unlike
    /// [`Filing::Pile`], this also changes or ends the return of conversations already there.
    PileUntil(Pile, Option<i64>),
    Tag(Uuid),
    Folder {
        account: Uuid,
        folder: String,
    },
    Archive,
    Trash,
    Read(bool),
    Star(bool),
}

impl Filing {
    fn per_conversation(&self) -> bool {
        matches!(self, Self::Pile(_) | Self::PileUntil(..) | Self::Tag(_))
    }
    /// Whether finished rows leave the list they were chosen in.
    fn removes_rows(&self) -> bool {
        matches!(self, Self::Folder { .. } | Self::Archive | Self::Trash)
    }
    fn action(&self, behavior: DeleteBehavior) -> Action {
        match self {
            Self::Folder { folder, .. } => Action::Move(folder.clone()),
            Self::Archive => Action::Archive,
            Self::Trash => match behavior {
                DeleteBehavior::Trash => Action::Trash,
                DeleteBehavior::Archive => Action::Archive,
                DeleteBehavior::Permanent => Action::Permanent,
            },
            Self::Read(read) => Action::Read(*read),
            Self::Star(starred) => Action::Star(*starred),
            Self::Pile(_) | Self::PileUntil(..) | Self::Tag(_) => Action::Read(true),
        }
    }
}

/// A place in the sidebar that takes dragged rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropTarget {
    Pile(Pile),
    Tag(Uuid),
    Folder {
        account: Uuid,
        folder: String,
    },
    /// A collapsed account opens to show its folders when a drag rests on it.
    Account(Uuid),
}

impl DropTarget {
    pub fn filing(&self) -> Option<Filing> {
        Some(match self {
            Self::Pile(pile) => Filing::Pile(*pile),
            Self::Tag(tag) => Filing::Tag(*tag),
            Self::Folder { account, folder } => Filing::Folder {
                account: *account,
                folder: folder.clone(),
            },
            Self::Account(_) => return None,
        })
    }
}

/// The payload of a row drag: the rows it carries, in list order.
#[derive(Clone, Debug)]
pub struct MailDrag(pub Vec<MessageKey>);

/// A drag of rows in progress, as the view draws it.
#[derive(Default)]
pub struct DragSession {
    pub rows: Vec<MessageKey>,
    /// The pointer in window points, once it has moved.
    pub pointer: Option<[f32; 2]>,
    pub target: Option<DropTarget>,
    /// Over the sidebar: the preview shrinks so the targets under it stay visible.
    pub in_sidebar: bool,
    /// A collapsed account the drag rests on, and when the rest began.
    spring: Option<(Uuid, Option<f64>)>,
}

impl DragSession {
    pub fn new(rows: Vec<MessageKey>) -> Self {
        Self {
            rows,
            ..Default::default()
        }
    }
}

/// How long a drag rests on a collapsed account before its folders open.
pub const SPRING_LOAD: f64 = 0.6;

/// The work one row stands for.
#[derive(Clone, Debug, PartialEq)]
enum Work {
    Messages(Vec<MessageKey>),
    Conversation(Uuid),
}

/// Rows that are left alone, by reason.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    pub other_account: usize,
    pub already: usize,
    pub unfiled: usize,
}

/// The rows a filing changes and the work each one stands for.
#[derive(Clone, Debug)]
pub struct Plan {
    pub filing: Filing,
    rows: Vec<(MessageKey, Work)>,
    pub skipped: Skipped,
}

impl Plan {
    /// Rows the filing changes.
    pub fn eligible(&self) -> usize {
        self.rows.len()
    }
    /// Every message to change on its provider, once.
    fn messages(&self) -> Vec<MessageKey> {
        let mut out: Vec<MessageKey> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (_, work) in &self.rows {
            if let Work::Messages(keys) = work {
                for key in keys {
                    if seen.insert(key) {
                        out.push(key.clone());
                    }
                }
            }
        }
        out
    }
    /// Every conversation to file or tag, once.
    fn conversations(&self) -> Vec<Uuid> {
        let mut out = Vec::new();
        for (_, work) in &self.rows {
            if let Work::Conversation(id) = work
                && !out.contains(id)
            {
                out.push(*id);
            }
        }
        out
    }
}

/// What happened to each item of a plan.
#[derive(Default)]
pub struct Outcome {
    pub messages: Vec<(MessageKey, Result<(), String>)>,
    pub conversations: Vec<(Uuid, Result<(), String>)>,
}

/// Tickets bind each provider result to the precise UI edit it acknowledges.
struct StagedFiling {
    selection_revision: u64,
    messages: Vec<(u64, MessageKey, Action)>,
    conversations: Vec<(u64, Uuid)>,
}

/// One row of the open message list.
pub struct ListRow<'a> {
    pub key: MessageKey,
    pub mail: &'a Summary,
    pub date: Option<i64>,
    /// The receiving account, shown when the list mixes accounts.
    pub address: Option<&'a str>,
}

impl State {
    /// Rows of the open message list in display order. Local drafts are listed separately.
    pub fn list_rows(&self) -> Vec<ListRow<'_>> {
        let mut rows = self.stored_rows();
        self.destination_rows(&mut rows);
        rows
    }
    fn stored_rows(&self) -> Vec<ListRow<'_>> {
        if let Some(tag) = self
            .tags
            .mail
            .filter(|id| self.tags.book.get(*id).is_some())
        {
            return self.member_rows(self.tag_rows(tag));
        }
        if self.collection.role.is_some() {
            let groups = &self.collection.accounts;
            return mail_core::inbox_timeline(
                self.accounts
                    .iter()
                    .filter_map(|a| Some((a, &groups.get(&a.id)?.page))),
            )
            .into_iter()
            .filter_map(|(a, mail, date)| {
                let key = MessageKey {
                    account: a.id,
                    folder: groups[&a.id].folder.clone(),
                    id: mail.id.clone(),
                };
                let mail = self.edits.visible(&key, mail)?;
                if !self.filters.applied.matches_headers(mail, "") {
                    return None;
                }
                Some(ListRow {
                    mail,
                    key,
                    date,
                    address: Some(&a.email),
                })
            })
            .collect();
        }
        if self.unified && self.pile != Pile::Inbox {
            return self.member_rows(self.pile_rows());
        }
        if self.in_focus() {
            return self.focus_rows(self.timeline_limit);
        }
        if self.unified {
            // Returned conversations come first, however old their mail is.
            let back = self.focus();
            let back = back.returned();
            let grouped = self.preferences.group_by_conversation;
            let listed_above = |key: &MessageKey| {
                back.contains(key)
                    || grouped && self.thread_for(key).is_some_and(|t| self.is_back(t))
            };
            return back
                .iter()
                .filter_map(|key| self.book_row(key))
                .chain(
                    self.inbox_rows()
                        .into_iter()
                        .filter(|(.., key)| !listed_above(key))
                        .take(self.timeline_limit)
                        .map(|(a, mail, date, key)| ListRow {
                            key,
                            mail,
                            date,
                            address: Some(&a.email),
                        }),
                )
                .collect();
        }
        let Some(id) = self.active else {
            return Vec::new();
        };
        let mut seen = std::collections::HashSet::new();
        let mut rows: Vec<_> = self.page.messages.iter().collect();
        rows.sort_by_cached_key(|m| (std::cmp::Reverse(m.timestamp_ms()), &m.id));
        rows.into_iter()
            .filter_map(|mail| {
                let key = MessageKey {
                    account: id,
                    folder: self.folder.clone(),
                    id: mail.id.clone(),
                };
                let mail = self.edits.visible(&key, mail)?;
                let thread = self.thread_for(&key);
                (self
                    .filters
                    .applied
                    .matches_headers(mail, thread.map_or("", |t| self.shown_title(t)))
                    && !(self.preferences.group_by_conversation
                        && thread.is_some_and(|t| !seen.insert(t.id))))
                .then(|| ListRow {
                    key,
                    mail,
                    date: mail.timestamp_ms(),
                    address: None,
                })
            })
            .collect()
    }

    fn member_rows<'a>(&'a self, rows: Vec<&'a mail_engine::threads::Member>) -> Vec<ListRow<'a>> {
        rows.into_iter()
            .filter_map(|m| {
                Some(ListRow {
                    key: m.key.clone(),
                    mail: self.edits.visible(&m.key, &m.mail)?,
                    date: m.mail.timestamp_ms(),
                    address: self
                        .accounts
                        .iter()
                        .find(|a| a.id == m.key.account)
                        .map(|a| a.email.as_str()),
                })
            })
            .collect()
    }

    /// Whether rows of the open list can be chosen. Server drafts open the composer instead.
    pub fn rows_selectable(&self) -> bool {
        self.collection.role != Some(SpecialFolder::Drafts)
    }

    /// Chosen rows that are still listed, in list order.
    /// Bulk actions take their rows from here, so while a narrow window shows the reader or
    /// the folders instead of the list, a selection out of view changes nothing.
    pub fn selected_rows(&self) -> Vec<MessageKey> {
        if self.selection.is_empty() || !self.message_list_visible(self.notifications.compact) {
            return Vec::new();
        }
        self.list_rows()
            .into_iter()
            .map(|r| r.key)
            .filter(|k| self.selection.contains(k))
            .collect()
    }

    /// Selection mode tints the chosen rows and shows the bulk toolbar.
    pub fn selecting(&self) -> bool {
        !self.selection.is_empty()
    }

    /// A click on a row. Returns `true` when the click changed the selection instead of
    /// opening the message: Ctrl/Cmd toggles the row and Shift selects the range from the
    /// anchor.
    pub fn click_row(&mut self, key: &MessageKey, mods: rune::Mods) -> bool {
        self.selection.revision = self.selection.revision.wrapping_add(1);
        if !self.rows_selectable() {
            return false;
        }
        if mods.shift {
            let anchor = self
                .selection
                .anchor
                .clone()
                .or_else(|| self.open_row())
                .unwrap_or_else(|| key.clone());
            let before = self.selectable_keys();
            self.start_choosing();
            self.select_range(&before, &anchor, key, mods.primary());
            return true;
        }
        if mods.primary() {
            self.toggle_row(key);
            return true;
        }
        self.selection.keys.clear();
        self.selection.menu = None;
        self.selection.anchor = Some(key.clone());
        self.selection.lead = Some(key.clone());
        false
    }

    /// Adds or removes one row; the open message joins the first toggle so Ctrl/Cmd-click
    /// extends what is already shown.
    pub fn toggle_row(&mut self, key: &MessageKey) {
        self.selection.revision = self.selection.revision.wrapping_add(1);
        self.start_choosing();
        if self.selection.is_empty()
            && let Some(open) = self.open_row().filter(|open| open != key)
        {
            self.selection.keys.push(open);
        }
        self.selection.toggle(key);
        self.selection.anchor = Some(key.clone());
        self.selection.lead = Some(key.clone());
        self.selection.menu = None;
    }

    /// Chosen rows take the reader's place (the summary, or the list in a narrow window), so
    /// Power through ends and a message still opening is dropped: it can neither appear nor be
    /// marked read out of view. A narrow window shows the list with its selection.
    fn start_choosing(&mut self) {
        self.stop_triage();
        if self.reader.pending.is_some() || self.notifications.compact {
            self.clear_reader();
        }
        if self.notifications.compact {
            self.show_folders = false;
        }
    }

    fn selectable_keys(&self) -> Vec<MessageKey> {
        self.list_rows()
            .into_iter()
            .map(|r| r.key)
            .filter(|key| !self.edits.is_arrival(key))
            .collect()
    }
    /// Chooses the rows from `from` to `to` and makes them the anchor and lead. Choosing can
    /// take rows out of the list (a narrow window closes the reader, and a message read on
    /// opening leaves Focus with it), so an endpoint listed `before` falls back to the nearest
    /// row still listed; an anchor listed nowhere makes the range the target alone.
    fn select_range(
        &mut self,
        before: &[MessageKey],
        from: &MessageKey,
        to: &MessageKey,
        add: bool,
    ) {
        let keys = self.selectable_keys();
        let Some(to) = nearest_listed(to, before, &keys) else {
            return;
        };
        let from = nearest_listed(from, before, &keys).unwrap_or_else(|| to.clone());
        let (Some(a), Some(b)) = (
            keys.iter().position(|k| *k == from),
            keys.iter().position(|k| *k == to),
        ) else {
            return;
        };
        if !add {
            self.selection.keys.clear();
        }
        for key in &keys[a.min(b)..=a.max(b)] {
            if !self.selection.contains(key) {
                self.selection.keys.push(key.clone());
            }
        }
        self.selection.anchor = Some(from);
        self.selection.lead = Some(to);
        self.selection.menu = None;
    }

    /// The open message's row in the list, if it is listed. When the list groups
    /// conversations, the row of the open message's conversation stands in for it.
    fn open_row(&self) -> Option<MessageKey> {
        let open = self
            .selected_key
            .as_ref()
            .filter(|_| self.selected.is_some())?;
        let rows: Vec<_> = self.list_rows().into_iter().map(|r| r.key).collect();
        if rows.contains(open) {
            return Some(open.clone());
        }
        if !self.preferences.group_by_conversation {
            return None;
        }
        let thread = self.current_thread()?.id;
        rows.into_iter()
            .find(|k| self.thread_for(k).is_some_and(|t| t.id == thread))
    }

    pub fn select_all(&mut self) {
        self.selection.revision = self.selection.revision.wrapping_add(1);
        if !self.rows_selectable() {
            return;
        }
        self.start_choosing();
        self.selection.keys = self.selectable_keys();
        self.selection.anchor = self.selection.keys.first().cloned();
        self.selection.lead = self.selection.keys.last().cloned();
        self.selection.menu = None;
    }

    pub fn clear_selection(&mut self) {
        self.selection.clear();
    }

    /// Shift+Up or Shift+Down: grows or shrinks the range from the anchor one row at a time.
    pub fn extend_selection(&mut self, down: bool) {
        self.selection.revision = self.selection.revision.wrapping_add(1);
        if !self.rows_selectable() {
            return;
        }
        // Resolve the rows against the list as choosing leaves it, which may drop the open one.
        let before = self.selectable_keys();
        let open = self.open_row();
        self.start_choosing();
        let keys = self.selectable_keys();
        let Some(start) = [self.selection.lead.clone(), open]
            .into_iter()
            .flatten()
            .find_map(|k| nearest_listed(&k, &before, &keys))
            .or_else(|| keys.first().cloned())
        else {
            return;
        };
        let anchor = self
            .selection
            .anchor
            .clone()
            .and_then(|k| nearest_listed(&k, &before, &keys))
            .unwrap_or_else(|| start.clone());
        let Some(at) = keys.iter().position(|k| *k == start) else {
            return;
        };
        // The first press selects the starting row itself.
        let next = if self.selection.is_empty() {
            at
        } else if down {
            (at + 1).min(keys.len() - 1)
        } else {
            at.saturating_sub(1)
        };
        let lead = keys[next].clone();
        self.select_range(&keys, &anchor, &lead, false);
    }

    /// Forgets chosen rows that are no longer listed.
    pub fn prune_selection(&mut self) {
        if self.selection.is_empty() {
            return;
        }
        let listed: Vec<_> = self.selectable_keys();
        self.selection.keys.retain(|k| listed.contains(k));
        if self
            .selection
            .anchor
            .as_ref()
            .is_some_and(|k| !listed.contains(k))
        {
            self.selection.anchor = None;
        }
        if self
            .selection
            .lead
            .as_ref()
            .is_some_and(|k| !listed.contains(k))
        {
            self.selection.lead = None;
        }
    }

    /// The messages a row stands for: its conversation's messages in the same folder when the
    /// list groups conversations, otherwise the message itself.
    fn row_messages(&self, row: &MessageKey) -> Vec<MessageKey> {
        let thread = self
            .thread_for(row)
            .filter(|_| self.preferences.group_by_conversation);
        let mut keys = vec![row.clone()];
        if let Some(thread) = thread {
            for member in &thread.members {
                if member.key.account == row.account
                    && member.key.folder == row.folder
                    && !self.edits.removing(&member.key)
                    && !keys.contains(&member.key)
                {
                    keys.push(member.key.clone());
                }
            }
        }
        keys
    }

    /// What filing `rows` would change, and what it leaves alone.
    pub fn plan(&self, rows: &[MessageKey], filing: &Filing) -> Plan {
        let mut plan = Plan {
            filing: filing.clone(),
            rows: Vec::new(),
            skipped: Skipped::default(),
        };
        for row in rows {
            if self.edits.is_arrival(row) || self.edits.removing(row) {
                plan.skipped.already += 1;
                continue;
            }
            if filing.per_conversation() {
                let Some(thread) = self.thread_for(row) else {
                    plan.skipped.unfiled += 1;
                    continue;
                };
                let already = match filing {
                    Filing::Pile(pile) => self.shown_pile(thread) == *pile && !self.is_back(thread),
                    Filing::PileUntil(pile, at) => {
                        self.shown_pile(thread) == *pile && self.returns_at(thread) == *at
                    }
                    Filing::Tag(tag) => self.has_tag(&TagTarget::Conversation(thread.id), *tag),
                    _ => false,
                };
                if already {
                    plan.skipped.already += 1;
                } else {
                    plan.rows.push((row.clone(), Work::Conversation(thread.id)));
                }
                continue;
            }
            if let Filing::Folder { account, folder } = filing {
                if row.account != *account {
                    plan.skipped.other_account += 1;
                    continue;
                }
                if row.folder == *folder {
                    plan.skipped.already += 1;
                    continue;
                }
            }
            if matches!(filing, Filing::Archive) && self.is_archive(row) {
                plan.skipped.already += 1;
                continue;
            }
            plan.rows
                .push((row.clone(), Work::Messages(self.row_messages(row))));
        }
        plan
    }

    fn is_archive(&self, key: &MessageKey) -> bool {
        self.account_folders(key.account)
            .iter()
            .any(|f| f.id == key.folder && f.effective_role() == mail_core::FolderRole::Archive)
    }

    /// An account's folders, from its inbox section or the open account.
    pub fn account_folders(&self, account: Uuid) -> &[mail_core::Folder] {
        self.sections
            .get(&account)
            .map(|section| section.folders.as_slice())
            .filter(|folders| !folders.is_empty())
            .or_else(|| (self.active == Some(account)).then_some(self.folders.as_slice()))
            .unwrap_or_default()
    }

    /// Rows a drag or a toolbar action carries: the selection when the row is part of it.
    pub fn rows_for(&self, key: &MessageKey) -> Vec<MessageKey> {
        if self.selection.contains(key) {
            let rows = self.selected_rows();
            if !rows.is_empty() {
                return rows;
            }
        }
        vec![key.clone()]
    }

    /// Files the chosen rows, or asks first when the accounts delete permanently.
    pub fn file_selection(&mut self, filing: Filing) {
        let rows = self.selected_rows();
        self.file_rows(rows, filing);
    }

    pub fn file_rows(&mut self, rows: Vec<MessageKey>, filing: Filing) {
        if self.busy.is_some() || rows.is_empty() {
            return;
        }
        self.selection.menu = None;
        if filing == Filing::Trash
            && rows
                .iter()
                .any(|r| self.delete_behavior(r.account) == DeleteBehavior::Permanent)
        {
            self.selection.confirm_permanent = Some(rows);
            return;
        }
        let plan = self.plan(&rows, &filing);
        self.execute(plan);
    }

    pub fn confirm_permanent_delete(&mut self) {
        if let Some(rows) = self.selection.confirm_permanent.take() {
            let plan = self.plan(&rows, &Filing::Trash);
            self.execute(plan);
        }
    }

    fn execute(&mut self, plan: Plan) {
        if plan.eligible() == 0 {
            self.notice = skipped_notice(&plan.skipped, plan.eligible());
            return;
        }
        let staged = self.stage_filing(&plan);
        let messages: Vec<_> = staged
            .messages
            .iter()
            .map(|(_, key, action)| (key.clone(), action.clone()))
            .collect();
        let conversations: Vec<_> = staged.conversations.iter().map(|(_, id)| *id).collect();
        let filing = plan.filing.clone();
        let finish = move |s: &mut State, result: mail_core::Result<Outcome>| {
            let outcome = match result {
                Ok(outcome) => outcome,
                Err(err) => Outcome {
                    messages: staged
                        .messages
                        .iter()
                        .map(|(_, key, _)| (key.clone(), Err(err.to_string())))
                        .collect(),
                    conversations: staged
                        .conversations
                        .iter()
                        .map(|(_, id)| (*id, Err(err.to_string())))
                        .collect(),
                },
            };
            s.finish_filing(&plan, staged, outcome);
        };
        if self.handle.is_none() {
            finish(
                self,
                Ok(Outcome {
                    messages: messages.into_iter().map(|(key, _)| (key, Ok(()))).collect(),
                    conversations: conversations.into_iter().map(|id| (id, Ok(()))).collect(),
                }),
            );
            return;
        }
        self.write_mail(
            move |e| {
                let changes = messages
                    .iter()
                    .map(|(key, action)| (key.clone(), action.change()));
                let mut outcome = Outcome {
                    messages: e
                        .change_messages(changes)
                        .into_iter()
                        .map(|(key, result)| (key, result.map_err(|e| e.to_string())))
                        .collect(),
                    ..Default::default()
                };
                for id in conversations {
                    let result = match &filing {
                        Filing::Pile(pile) => {
                            e.edit_conversation(id, ThreadEdit::File(*pile, None))
                        }
                        Filing::PileUntil(pile, until) => {
                            e.edit_conversation(id, ThreadEdit::File(*pile, *until))
                        }
                        Filing::Tag(tag) => e.set_tag(&TagTarget::Conversation(id), *tag, true),
                        _ => Ok(()),
                    };
                    outcome
                        .conversations
                        .push((id, result.map_err(|err| err.to_string())));
                }
                Ok(outcome)
            },
            finish,
        );
    }
    fn stage_filing(&mut self, plan: &Plan) -> StagedFiling {
        let messages = plan
            .messages()
            .into_iter()
            .map(|key| {
                let action = plan.filing.action(self.delete_behavior(key.account));
                (self.stage_message(&key, &action), key, action)
            })
            .collect();
        let conversations = plan
            .conversations()
            .into_iter()
            .filter_map(|id| {
                let choice = match plan.filing {
                    Filing::Pile(pile) => crate::mail_edits::Choice::Pile(id, pile, None),
                    Filing::PileUntil(pile, until) => {
                        crate::mail_edits::Choice::Pile(id, pile, until)
                    }
                    Filing::Tag(tag) => {
                        crate::mail_edits::Choice::Tag(TagTarget::Conversation(id), tag, true)
                    }
                    _ => return None,
                };
                Some((self.stage_choice(choice), id))
            })
            .collect();
        self.prune_selection();
        StagedFiling {
            selection_revision: self.selection.revision,
            messages,
            conversations,
        }
    }

    fn finish_filing(&mut self, plan: &Plan, staged: StagedFiling, outcome: Outcome) {
        for ((ticket, key, action), (reported, result)) in
            staged.messages.into_iter().zip(&outcome.messages)
        {
            debug_assert_eq!(&key, reported);
            self.finish_message(ticket, &key, &action, result.is_ok());
        }
        for ((ticket, id), (reported, result)) in
            staged.conversations.into_iter().zip(&outcome.conversations)
        {
            debug_assert_eq!(&id, reported);
            self.finish_choice(ticket, result.is_ok());
        }
        self.refresh_after_edits();
        self.finish_selection(plan, &outcome, staged.selection_revision);
    }

    fn finish_selection(&mut self, plan: &Plan, outcome: &Outcome, selection_revision: u64) {
        let mut errors = Vec::new();
        let mut failed_rows = Vec::new();
        for (row, work) in &plan.rows {
            let failure = match work {
                Work::Messages(keys) => outcome
                    .messages
                    .iter()
                    .find_map(|(k, r)| r.as_ref().err().filter(|_| keys.contains(k))),
                Work::Conversation(id) => outcome
                    .conversations
                    .iter()
                    .find_map(|(c, r)| r.as_ref().err().filter(|_| c == id)),
            };
            if let Some(err) = failure {
                failed_rows.push(row.clone());
                errors.push(err.clone());
            }
        }
        let done = plan.eligible() - failed_rows.len();
        self.notice = self.filing_notice(plan, done, failed_rows.len(), errors.first());
        if self.selection.revision != selection_revision {
            return;
        }
        if plan.filing.removes_rows() {
            let finished: Vec<_> = plan
                .rows
                .iter()
                .map(|(row, _)| row)
                .filter(|row| !failed_rows.contains(row))
                .collect();
            self.selection.keys.retain(|k| !finished.contains(&k));
        }
        if !failed_rows.is_empty() {
            for row in &failed_rows {
                if !self.selection.contains(row) {
                    self.selection.keys.push(row.clone());
                }
            }
        }
        self.prune_selection();
    }

    fn filing_notice(
        &self,
        plan: &Plan,
        done: usize,
        failed: usize,
        error: Option<&String>,
    ) -> String {
        let mut parts = Vec::new();
        if done > 0 {
            let headline = match &plan.filing {
                Filing::Pile(pile) | Filing::PileUntil(pile, None) => Some(format!(
                    "{} {}",
                    Label::MovedTo.get(),
                    crate::ui::pile_label(*pile).get()
                )),
                Filing::PileUntil(pile, Some(at)) => Some(format!(
                    "{} {} · {}",
                    Label::MovedTo.get(),
                    crate::ui::pile_label(*pile).get(),
                    crate::comeback::returns(*at)
                )),
                Filing::Tag(tag) => self
                    .tags
                    .book
                    .get(*tag)
                    .map(|t| format!("{} {}", Label::Tagged.get(), t.name)),
                Filing::Folder { account, folder } => Some(format!(
                    "{} {}",
                    Label::MovedTo.get(),
                    self.account_folders(*account)
                        .iter()
                        .find(|f| f.id == *folder)
                        .map_or(folder.as_str(), |f| crate::ui::folder_name(f))
                )),
                Filing::Archive => Some(Label::Archived.get().into()),
                Filing::Trash => Some(Label::Deleted.get().into()),
                Filing::Read(_) | Filing::Star(_) => None,
            };
            if let Some(headline) = headline {
                parts.push(format!("{headline} · {done}"));
            }
        }
        if failed > 0 {
            let mut text = format!("{failed} {}", Label::NotChanged.get());
            if let Some(error) = error {
                text.push_str(": ");
                text.push_str(error);
            }
            parts.push(text);
        }
        let skipped = skipped_notice(&plan.skipped, done + failed);
        if !skipped.is_empty() {
            parts.push(skipped);
        }
        parts.join(" · ")
    }

    /// Starts drawing a row drag.
    pub fn begin_drag(&mut self, payload: &rune::DragPayload) {
        if let Some(MailDrag(rows)) = payload.downcast_ref::<MailDrag>() {
            self.message_menu = None;
            self.selection.menu = None;
            self.drag = Some(DragSession {
                rows: rows.clone(),
                ..Default::default()
            });
        }
    }

    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// The pointer moved over the window, the sidebar or a target. `None` leaves a target.
    pub fn drag_over(&mut self, place: Place, point: Option<[f32; 2]>) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        let Some(point) = point else {
            // Leaving: the next place's enter, which follows, sets it again.
            match place {
                Place::Target(target) if drag.target.as_ref() == Some(&target) => {
                    drag.target = None;
                    drag.spring = None;
                }
                Place::Sidebar => drag.in_sidebar = false,
                _ => {}
            }
            return false;
        };
        drag.pointer = Some(point);
        match place {
            Place::Window => {
                drag.in_sidebar = false;
                drag.target = None;
                drag.spring = None;
            }
            Place::Sidebar => {
                drag.in_sidebar = true;
                drag.target = None;
                drag.spring = None;
            }
            Place::Target(target) => {
                drag.in_sidebar = true;
                if let DropTarget::Account(id) = target {
                    if drag.spring.is_none_or(|(account, _)| account != id) {
                        drag.spring = Some((id, None));
                    }
                } else {
                    drag.spring = None;
                }
                drag.target = Some(target);
            }
        }
        drag.spring.is_some()
    }

    /// Opens an account the drag has rested on long enough. Returns whether anything changed
    /// and, while waiting, how long until the next check.
    pub fn poll_spring_load(&mut self, now: f64) -> (bool, Option<f64>) {
        let Some((account, since)) = self.drag.as_mut().and_then(|d| d.spring.as_mut()) else {
            return (false, None);
        };
        let account = *account;
        let start = *since.get_or_insert(now);
        if now - start < SPRING_LOAD {
            return (false, Some(SPRING_LOAD - (now - start)));
        }
        if let Some(drag) = &mut self.drag {
            drag.spring = None;
        }
        (self.expanded_accounts.insert(account), None)
    }

    /// Drops the dragged rows on a target.
    pub fn drop_rows(&mut self, rows: &[MessageKey], target: &DropTarget) {
        self.drag = None;
        if let Some(filing) = target.filing() {
            self.file_rows(rows.to_vec(), filing);
        }
    }

    /// The plan for the rows being dragged onto a target, for drawing it.
    pub fn drag_plan(&self, target: &DropTarget) -> Option<Plan> {
        let drag = self.drag.as_ref()?;
        Some(self.plan(&drag.rows, &target.filing()?))
    }

    /// Whether a target takes the dragged rows at all.
    pub fn accepts_drop(&self, rows: &[MessageKey], target: &DropTarget) -> bool {
        if self.busy.is_some() {
            return false;
        }
        match target.filing() {
            None => true,
            Some(filing) => self.plan(rows, &filing).eligible() > 0,
        }
    }
}

/// Where a drag is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Window,
    Sidebar,
    Target(DropTarget),
}

fn skipped_notice(skipped: &Skipped, handled: usize) -> String {
    let mut parts = Vec::new();
    if skipped.other_account > 0 {
        parts.push(format!(
            "{} {}",
            skipped.other_account,
            Label::OtherAccountStays.get()
        ));
    }
    if skipped.unfiled > 0 {
        parts.push(format!(
            "{} {}",
            skipped.unfiled,
            Label::NotInConversation.get()
        ));
    }
    if skipped.already > 0 && handled == 0 {
        parts.push(Label::AlreadyThere.get().into());
    }
    parts.join(" · ")
}

impl State {
    /// Selection keys in the mail list: Ctrl/Cmd+A chooses every row, Shift+Up and Shift+Down
    /// grow the range, Delete removes the chosen rows and Escape leaves selection mode.
    pub fn selection_key(&mut self, event: &rune::KeyEvent) -> bool {
        use rune::Key;
        let drafting = self
            .draft_window
            .is_some_and(|w| w.size != crate::state::ComposeSize::Minimized);
        // Choosing rows ends Power through (see `toggle_row`), so its keys work during it.
        if drafting || self.busy.is_some() || !self.rows_selectable() {
            return false;
        }
        match event.key {
            Key::Command('a') => self.select_all(),
            Key::Escape if self.selection.menu.is_some() => self.selection.menu = None,
            Key::Escape if self.selecting() => self.clear_selection(),
            Key::Up | Key::Down if event.mods.shift && !event.mods.cmd => {
                self.extend_selection(event.key == Key::Down)
            }
            Key::Delete | Key::Backspace if !self.selected_rows().is_empty() => {
                self.file_selection(Filing::Trash)
            }
            _ => return false,
        }
        true
    }
}

/// `key` if it is listed `after` choosing started, otherwise the row after it in the list from
/// `before` that is still listed, or failing that the row before it. `None` when `key` was
/// listed at neither time.
fn nearest_listed(
    key: &MessageKey,
    before: &[MessageKey],
    after: &[MessageKey],
) -> Option<MessageKey> {
    if after.contains(key) {
        return Some(key.clone());
    }
    let at = before.iter().position(|k| k == key)?;
    let still = |k: &&MessageKey| after.contains(k);
    before[at + 1..]
        .iter()
        .find(still)
        .or_else(|| before[..at].iter().rev().find(still))
        .cloned()
}

#[cfg(test)]
mod tests;
