//! Reminders are shared by the context tabs, universal search and the calendar agenda.
mod editor;
mod view;
use crate::{
    calendar::picker::DatePicker,
    i18n::Label as L,
    state::{Screen, State},
};
use chrono::{Local, NaiveDate};
use mail_core::Uuid;
use mail_engine::{
    reminders::{Edit, Reminder, ReminderBook, ReminderList, Subtask},
    tags::TagColor,
};
use rune::TextEdit;
pub(crate) use view::{agenda, agenda_item, lane, overview, view};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Today,
    Scheduled,
    Flagged,
    Completed,
    List(Option<Uuid>),
}

impl Filter {
    fn accepts(self, r: &Reminder, today: NaiveDate) -> bool {
        if r.completed.is_some() {
            return self == Self::Completed;
        }
        match self {
            Self::All => true,
            Self::Today => r.date.is_some_and(|d| d <= today),
            Self::Scheduled => r.date.is_some(),
            Self::Flagged => r.flagged,
            Self::Completed => false,
            Self::List(id) => r.list == id,
        }
    }
    fn name(self, book: &ReminderBook) -> &str {
        match self {
            Self::All => L::SearchAll.get(),
            Self::Today => L::Today.get(),
            Self::Scheduled => L::Scheduled.get(),
            Self::Flagged => L::Flagged.get(),
            Self::Completed => L::Completed.get(),
            Self::List(id) => book
                .list(id)
                .map_or(L::Reminders.get(), |l| l.name.as_str()),
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Sort {
    #[default]
    Date,
    Priority,
    Title,
}

#[derive(Default)]
pub struct Reminders {
    pub book: ReminderBook,
    filter: Filter,
    sort: Sort,
    quick: TextEdit,
    show_lists: bool,
    editor: Option<Editor>,
    pub query: TextEdit,
}

enum Subject {
    Item(Reminder),
    List(ReminderList),
}
struct Editor {
    subject: Subject,
    title: TextEdit,
    date: TextEdit,
    time: TextEdit,
    notes: TextEdit,
    subtasks: TextEdit,
    picker: Option<DatePicker>,
    confirm: bool,
    trigger: String,
}

impl Editor {
    fn new(subject: Subject, trigger: String) -> Self {
        let mut f = Self {
            subject,
            title: Default::default(),
            date: Default::default(),
            time: Default::default(),
            notes: Default::default(),
            subtasks: Default::default(),
            picker: None,
            confirm: false,
            trigger,
        };
        match &f.subject {
            Subject::List(list) => f.title = TextEdit::new(&list.name),
            Subject::Item(r) => {
                f.title = TextEdit::new(&r.title);
                f.date = TextEdit::new(r.date.map(|d| d.to_string()).unwrap_or_default());
                f.time = TextEdit::new(
                    r.time
                        .map(|t| t.format("%H:%M").to_string())
                        .unwrap_or_default(),
                );
                f.notes = TextEdit::new(&r.notes);
                f.subtasks = TextEdit::new(
                    r.subtasks
                        .iter()
                        .map(|t| t.title.as_str())
                        .collect::<Vec<_>>()
                        .join("\n"),
                );
            }
        }
        f
    }
    fn edit(&self) -> Result<Edit, L> {
        let title = self.title.text.trim().to_owned();
        match &self.subject {
            Subject::List(list) => {
                if title.is_empty() {
                    return Err(L::ListNameNeeded);
                }
                Ok(Edit::SaveList(ReminderList {
                    name: title,
                    ..list.clone()
                }))
            }
            Subject::Item(item) => {
                let mut r = item.clone();
                r.title = title;
                r.notes = self.notes.text.trim().into();
                r.date = match self.date.text.trim() {
                    "" => None,
                    s => Some(s.parse().map_err(|_| L::InvalidReminder)?),
                };
                r.time = match self.time.text.trim() {
                    "" => None,
                    s => Some(
                        chrono::NaiveTime::parse_from_str(s, "%H:%M")
                            .map_err(|_| L::InvalidReminder)?,
                    ),
                };
                if r.title.is_empty()
                    || r.date.is_none() && (r.repeat.is_some() || r.time.is_some())
                {
                    return Err(L::InvalidReminder);
                }
                let mut old = std::mem::take(&mut r.subtasks);
                r.subtasks = self
                    .subtasks
                    .text
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|title| {
                        if let Some(i) = old.iter().position(|t| t.title == title) {
                            old.remove(i)
                        } else {
                            Subtask {
                                id: Uuid::new_v4(),
                                title: title.into(),
                                done: false,
                            }
                        }
                    })
                    .collect();
                Ok(Edit::Save(r))
            }
        }
    }
}

impl Reminders {
    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    pub fn due_today(&self) -> bool {
        let today = Local::now().date_naive();
        self.book
            .items
            .iter()
            .any(|r| Filter::Today.accepts(r, today))
    }

    fn choose(&mut self, filter: Filter) {
        self.filter = filter;
        self.show_lists = false;
        self.query = Default::default();
    }
    fn draft(&self) -> Reminder {
        Reminder {
            id: Uuid::new_v4(),
            list: if let Filter::List(id) = self.filter {
                id
            } else {
                None
            },
            date: matches!(self.filter, Filter::Today | Filter::Scheduled)
                .then(|| Local::now().date_naive()),
            flagged: self.filter == Filter::Flagged,
            ..Default::default()
        }
    }
    fn list_editor(&mut self, id: Option<Uuid>) {
        let list = self.book.list(id).cloned().unwrap_or_else(|| ReminderList {
            id: Uuid::new_v4(),
            name: String::new(),
            color: TagColor::Blue,
        });
        self.editor = Some(Editor::new(
            Subject::List(list),
            if id.is_some() {
                "edit-list"
            } else {
                "new-list"
            }
            .into(),
        ));
    }
    fn saved(&mut self, book: ReminderBook, select: Option<Filter>, quick: bool) {
        self.book = book;
        self.editor = None;
        if let Some(filter) = select {
            self.choose(filter);
        }
        if quick {
            self.quick = Default::default();
        }
    }
}

impl State {
    pub fn visit_reminders(&mut self) {
        self.screen = Screen::Reminders;
        self.notice.clear();
    }
    pub fn remind_mail(&mut self) {
        let (Some(key), Some((mail, _))) = (&self.selected_key, &self.selected) else {
            return;
        };
        let item = Reminder {
            id: Uuid::new_v4(),
            title: if mail.subject.trim().is_empty() {
                L::NoSubject.get().into()
            } else {
                mail.subject.clone()
            },
            message: Some(Box::new(mail_engine::threads::MessageLink {
                key: key.clone(),
                internet_id: mail.internet_id.clone(),
            })),
            ..Default::default()
        };
        self.reminders.editor = Some(Editor::new(Subject::Item(item), "more-mail-actions".into()));
        self.notice.clear();
    }

    fn open_reminder_mail(&mut self, link: mail_engine::threads::MessageLink) {
        self.run(
            L::Working,
            move |e| e.linked_message(&link),
            |s, result| {
                if let Some(member) = result {
                    s.screen = Screen::Mail;
                    s.account_folder(member.key.account, member.key.folder.clone());
                    s.open_mail_at(member.key, member.mail);
                } else {
                    s.notice = L::LinkedMailMissing.get().into();
                }
            },
        );
    }
    pub fn new_reminder(&mut self) {
        let mut r = self.reminders.draft();
        let trigger = if self.screen == Screen::Calendar {
            r.date = Some(self.calendar.date);
            r.list = None;
            r.flagged = false;
            "agenda-add-reminder"
        } else if self.screen == Screen::Mail {
            r.date = Some(Local::now().date_naive());
            r.list = None;
            r.flagged = false;
            "overview-add-reminder"
        } else {
            "new-reminder"
        };
        self.reminders.editor = Some(Editor::new(Subject::Item(r), trigger.into()));
        self.notice.clear();
    }
    pub fn edit_reminder(&mut self, id: Uuid) {
        if let Some(r) = self
            .reminders
            .book
            .items
            .iter()
            .find(|r| r.id == id)
            .cloned()
        {
            if self.screen != Screen::Calendar {
                self.visit_reminders();
                if !self.reminders.filter.accepts(&r, Local::now().date_naive())
                    || !self.reminders.query.text.is_empty()
                {
                    self.reminders.choose(if r.completed.is_some() {
                        Filter::Completed
                    } else {
                        Filter::List(r.list)
                    });
                }
            }
            self.open_reminder_editor(id);
        }
    }
    /// Edits a reminder over the page that shows it.
    fn open_reminder_editor(&mut self, id: Uuid) {
        let item = self.reminders.book.items.iter().find(|r| r.id == id);
        if let Some(r) = item.cloned() {
            self.reminders.editor = Some(Editor::new(Subject::Item(r), format!("reminder-{id}")));
            self.notice.clear();
        }
    }
    fn quick_add(&mut self) {
        let mut item = self.reminders.draft();
        item.title = self.reminders.quick.text.trim().into();
        if !item.title.is_empty() {
            self.change_reminder(Edit::Save(item), true);
        }
    }
    fn change_reminder(&mut self, edit: Edit, quick: bool) {
        let select = match &edit {
            Edit::SaveList(list) => Some(Filter::List(Some(list.id))),
            Edit::RemoveList(_) => Some(Filter::List(None)),
            Edit::Save(item)
                if self.screen == Screen::Reminders
                    && item.completed.is_none()
                    && (!self
                        .reminders
                        .filter
                        .accepts(item, Local::now().date_naive())
                        || !self.reminders.query.text.is_empty()) =>
            {
                Some(Filter::List(item.list))
            }
            _ => None,
        };
        self.notice.clear();
        if self.handle.is_none() {
            let mut book = self.reminders.book.clone();
            match book.change(edit) {
                Ok(()) => self.reminders.saved(book, select, quick),
                Err(e) => self.notice = e.to_string(),
            }
            return;
        }
        if matches!(&edit,Edit::Save(r) if r.date.is_some()) {
            crate::notifications::request_permission();
        }
        self.run(
            L::Working,
            move |e| e.edit_reminders(edit),
            move |s, book| s.reminders.saved(book, select, quick),
        );
    }
}

pub(crate) use editor::overlay;

impl Reminders {
    pub fn list_name(&self, item: &Reminder) -> &str {
        Filter::List(item.list).name(&self.book)
    }
    pub fn search_text(&self, item: &Reminder) -> String {
        let mut text = format!("{}\n{}\n{}", item.title, item.notes, self.list_name(item));
        for t in &item.subtasks {
            text.push('\n');
            text.push_str(&t.title);
        }
        text
    }
    pub fn search(&mut self, text: String) {
        self.choose(Filter::All);
        self.query = TextEdit::new(text);
    }
}

pub(crate) fn scene(s: &mut State) {
    crate::scenes::mailbox(s);
    s.visit_reminders();
    let today = Local::now().date_naive();
    let lists = ["Studio", "Personal", "Groceries"].map(|name| ReminderList {
        id: Uuid::new_v4(),
        name: name.into(),
        color: match name {
            "Studio" => TagColor::Purple,
            "Personal" => TagColor::Teal,
            _ => TagColor::Orange,
        },
    });
    for (i, (name, list, d, flagged)) in [
        ("Review the launch brief", 0, Some(0), true),
        ("Pick up the prints", 1, Some(0), false),
        ("Send the revised timeline", 0, Some(1), true),
        ("Book the train to Hamburg", 1, Some(1), false),
        ("Prepare the studio handoff", 0, Some(4), false),
        ("Fresh basil and tomatoes", 2, None, false),
        ("Share the moodboard", 0, None, false),
    ]
    .into_iter()
    .enumerate()
    {
        s.reminders.book.items.push(Reminder {
            id: Uuid::new_v4(),
            title: name.into(),
            list: Some(lists[list].id),
            date: d.map(|n| today + chrono::Days::new(n)),
            time: if i < 2 {
                chrono::NaiveTime::from_hms_opt(11 + i as u32 * 4, 30, 0)
            } else {
                None
            },
            flagged,
            completed: (i == 6).then(chrono::Utc::now),
            priority: if i == 0 { 3 } else { 0 },
            notes: if i == 0 {
                "Check dates with Mira before the call.".into()
            } else {
                String::new()
            },
            subtasks: if i == 0 {
                ["Confirm the venue", "Review the guest list"]
                    .map(|title| Subtask {
                        id: Uuid::new_v4(),
                        title: title.into(),
                        done: title.starts_with("Confirm"),
                    })
                    .into()
            } else {
                vec![]
            },
            ..Default::default()
        });
    }
    s.reminders.book.lists = lists.into();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    fn runtime(width: f32) -> Runtime<State> {
        let mut state = State::default();
        crate::scenes::mailbox(&mut state);
        let mut rt = Runtime::new(state, crate::ui::view, (width, 820.), Env::new(true, 1.));
        rt.frame(0.);
        click(&mut rt, "context-reminders");
        rt
    }
    fn type_text(rt: &mut Runtime<State>, text: &str) {
        rt.key(rune::KeyEvent {
            key: rune::Key::Text(text.into()),
            mods: Default::default(),
        });
        for _ in 0..10 {
            rt.frame(1. / 60.);
        }
    }

    fn click(rt: &mut Runtime<State>, key: &str) {
        rt.frame(0.);
        let (x, y) = rt.find(key).expect(key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        for _ in 0..5 {
            rt.frame(1. / 60.);
        }
    }

    #[test]
    fn a_new_list_should_receive_quick_entries_and_keep_them_after_removal() {
        let mut rt = runtime(1100.);
        click(&mut rt, "new-list");
        rt.state.reminders.editor.as_mut().unwrap().title = TextEdit::new("Studio");
        click(&mut rt, "list-color-teal");
        click(&mut rt, "save-reminder");
        let list = &rt.state.reminders.book.lists[0];
        let id = list.id;
        assert_eq!(list.color, TagColor::Teal);
        click(&mut rt, "quick-reminder");
        type_text(&mut rt, "Book studio");
        click(&mut rt, "quick-save");
        assert_eq!(rt.state.reminders.book.items[0].list, Some(id));
        click(&mut rt, "edit-list");
        click(&mut rt, "remove-reminder");
        click(&mut rt, "confirm-removal");
        assert_eq!(rt.state.reminders.book.items[0].list, None);
    }

    #[test]
    fn a_narrow_window_should_let_you_flag_complete_and_restore_a_reminder() {
        let mut rt = runtime(375.);
        click(&mut rt, "show-lists");
        click(&mut rt, "reminders-today");
        click(&mut rt, "new-reminder");
        let f = rt.state.reminders.editor.as_mut().unwrap();
        f.title = TextEdit::new("Print proofs");
        f.subtasks = TextEdit::new("Call Drew\nPick up");
        click(&mut rt, "reminder-flag");
        click(&mut rt, "save-reminder");
        let r = &rt.state.reminders.book.items[0];
        let id = r.id;
        let sub = r.subtasks[0].id;
        assert!(r.flagged && r.date == Some(Local::now().date_naive()));
        click(&mut rt, &format!("subtask-{id}-{sub}"));
        assert!(rt.state.reminders.book.items[0].subtasks[0].done);
        click(&mut rt, &format!("complete-{id}"));
        assert!(rt.find(&format!("reminder-{id}")).is_none());
        click(&mut rt, "show-lists");
        click(&mut rt, "reminders-completed");
        click(&mut rt, &format!("complete-{id}"));
        assert!(rt.state.reminders.book.items[0].completed.is_none());
    }

    #[test]
    fn calendar_reminders_should_follow_the_selected_day_and_be_searchable() {
        let mut rt = runtime(1180.);
        click(&mut rt, "context-calendar");
        click(&mut rt, "agenda-add-reminder");
        let f = rt.state.reminders.editor.as_mut().unwrap();
        f.title = TextEdit::new("Send print order");
        click(&mut rt, "save-reminder");
        let r = &rt.state.reminders.book.items[0];
        let id = r.id;
        assert_eq!(r.date, Some(rt.state.calendar.date));
        assert!(rt.find(&format!("reminder-{id}")).is_some());
        click(&mut rt, "view-day");
        assert!(rt.find("timeline-reminders").is_some());
        click(&mut rt, "search");
        type_text(&mut rt, "print order");
        click(&mut rt, "scope-reminders");
        click(&mut rt, &format!("found-reminder-{id}"));
        assert!(rt.state.screen == Screen::Reminders && rt.find("reminder-editor").is_some());
    }

    #[test]
    fn a_follow_up_should_keep_a_link_to_the_message_and_leave_the_reader_open() {
        let mut state = State::default();
        crate::scenes::mailbox(&mut state);
        let mut rt = Runtime::new(state, crate::ui::view, (1280., 890.), Env::new(true, 1.));
        rt.frame(0.);
        click(&mut rt, "more-mail-actions");
        click(&mut rt, "remind-mail");
        click(&mut rt, "save-reminder");
        assert!(rt.state.screen == Screen::Mail);
        let item = &rt.state.reminders.book.items[0];
        let id = item.id;
        assert_eq!(item.title, rt.state.selected.as_ref().unwrap().0.subject);
        assert_eq!(
            &item.message.as_ref().unwrap().key,
            rt.state.selected_key.as_ref().unwrap()
        );
        click(&mut rt, "context-reminders");
        assert!(rt.find(&format!("reminder-mail-{id}")).is_some());
    }
}
