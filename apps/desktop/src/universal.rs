//! One search session shared by all workspaces. Loaded rows answer immediately,
//! a single worker adds saved mail and appointments outside the current view.
use crate::{
    i18n::Label as L,
    state::{ComposeSize, Screen, State},
};
use mail_core::{MailSearch, Uuid, calendar::Appointment};
use mail_engine::{
    Engine,
    threads::Member,
    universal::{Match, Query},
};
use rune::{Key, KeyEvent, TextEdit, Tx};
use std::sync::{Arc, Weak, mpsc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Section {
    Contacts,
    Mail,
    Calendar,
    Reminders,
    Folders,
    Tags,
}
impl Section {
    pub const ALL: [Self; 6] = [
        Self::Contacts,
        Self::Mail,
        Self::Calendar,
        Self::Reminders,
        Self::Folders,
        Self::Tags,
    ];
    pub fn label(self) -> L {
        match self {
            Self::Contacts => L::Contacts,
            Self::Mail => L::Mail,
            Self::Calendar => L::Calendar,
            Self::Reminders => L::Reminders,
            Self::Folders => L::Folders,
            Self::Tags => L::Tags,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Contacts => "contacts",
            Self::Mail => "mail",
            Self::Calendar => "calendar",
            Self::Reminders => "reminders",
            Self::Folders => "folders",
            Self::Tags => "tags",
        }
    }
}

#[derive(Clone)]
pub enum Target {
    Contact(String),
    Reminder(Uuid),
    Message(Box<Member>),
    Event(Option<Uuid>, Appointment),
    Folder(Uuid, String),
    Tag(Uuid),
}

#[derive(Clone)]
pub struct Hit {
    pub rank: Match,
    pub target: Target,
    pub title: String,
    pub detail: String,
}

impl Hit {
    pub fn section(&self) -> Section {
        match self.target {
            Target::Reminder(_) => Section::Reminders,
            Target::Contact(_) => Section::Contacts,
            Target::Message(_) => Section::Mail,
            Target::Event(..) => Section::Calendar,
            Target::Folder(..) => Section::Folders,
            Target::Tag(_) => Section::Tags,
        }
    }
    pub fn key(&self) -> String {
        match &self.target {
            Target::Reminder(id) => format!("found-reminder-{id}"),
            Target::Contact(id) => format!("found-contact-{id}"),
            Target::Message(m) => {
                format!("found-mail-{}-{}-{}", m.key.account, m.key.folder, m.key.id)
            }
            Target::Event(id, e) => format!("found-event-{}-{}", id.unwrap_or_default(), e.id),
            Target::Folder(id, f) => format!("found-folder-{id}-{f}"),
            Target::Tag(id) => format!("found-tag-{id}"),
        }
    }
    fn order(&self) -> (bool, Section, Match, std::cmp::Reverse<i64>) {
        let date = match &self.target {
            Target::Message(m) => m.mail.timestamp_ms().unwrap_or_default(),
            Target::Event(_, e) => -e
                .when
                .days()
                .0
                .signed_duration_since(chrono::Local::now().date_naive())
                .num_days()
                .abs(),
            _ => 0,
        };
        (
            self.rank == Match::Fuzzy,
            self.section(),
            self.rank,
            std::cmp::Reverse(date),
        )
    }
}

#[derive(Default)]
struct Results {
    rows: Vec<Hit>,
    scope: Option<Section>,
}

impl Results {
    fn accepts(&self, section: Section) -> bool {
        self.scope.is_none_or(|s| s == section)
    }

    fn add(&mut self, hit: Hit) {
        let section = hit.section();
        let limit = if self.scope.is_some() { 50 } else { 6 };
        let order = hit.order();
        let pos = self.rows.partition_point(|h| h.order() <= order);
        if self.rows[..pos]
            .iter()
            .filter(|h| h.section() == section)
            .count()
            >= limit
        {
            return;
        }
        let same = |h: &Hit| match (&h.target, &hit.target) {
            (Target::Message(a), Target::Message(b)) => {
                a.key == b.key
                    || (a.key.account == b.key.account
                        && a.mail.internet_id.as_ref().is_some_and(|id| {
                            !id.is_empty() && Some(id) == b.mail.internet_id.as_ref()
                        }))
            }
            (Target::Event(a, x), Target::Event(b, y)) => a == b && x.id == y.id,
            _ => false,
        };
        if let Some(i) = self.rows.iter().position(same) {
            if i < pos {
                return;
            }
            self.rows.remove(i);
        }
        self.rows.insert(pos, hit);
        if let Some((i, _)) = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, h)| h.section() == section)
            .nth(limit)
        {
            self.rows.remove(i);
        }
    }
    fn message(&mut self, rank: Match, member: Member, title: &str, detail: String) {
        let m = &member.mail;
        let title = if title.is_empty() {
            m.subject.clone()
        } else {
            format!("{title} · {}", m.subject)
        };
        self.add(Hit {
            rank,
            title,
            detail,
            target: Target::Message(Box::new(member)),
        });
    }
    fn appointment(&mut self, rank: Match, source: Option<Uuid>, e: Appointment) {
        let mut detail = e.when.days().0.to_string();
        if !e.location.is_empty() {
            detail.push_str(" · ");
            detail.push_str(&e.location);
        }
        self.add(Hit {
            rank,
            title: e.title.clone(),
            detail,
            target: Target::Event(source, e),
        });
    }
}

struct Request {
    token: Weak<()>,
    text: String,
    scope: Option<Section>,
    filters: MailSearch,
    preferences: mail_engine::CalendarPreferences,
    tags: mail_engine::tags::TagBook,
}

impl Request {
    fn run(&self, publish: impl FnOnce(Vec<Hit>)) -> mail_core::Result<Vec<Hit>> {
        let engine = Engine::open()?;
        let q = Query::new(&self.text);
        let mut hits = Results {
            scope: self.scope,
            ..Default::default()
        };
        if hits.accepts(Section::Calendar) {
            engine.search_saved_calendar(&q, |rank, source, event| {
                if crate::calendar::visible_in(&self.preferences, &self.tags, source, &event) {
                    hits.appointment(rank, source, event);
                }
            })?;
        }
        if hits.accepts(Section::Mail) {
            if !hits.rows.is_empty() {
                publish(std::mem::take(&mut hits.rows));
            }
            let accounts = engine.accounts()?;
            engine.search_saved_mail(
                &q,
                || self.token.strong_count() == 0,
                |rank, member, title, detail| {
                    if accounts.iter().any(|a| {
                        a.id == member.key.account && self.filters.accepts_account(&a.email)
                    }) && self.filters.matches_headers(&member.mail, &title)
                    {
                        hits.message(rank, member, &title, detail);
                    }
                },
            )?;
        }
        Ok(hits.rows)
    }
}

#[derive(Default)]
pub struct Universal {
    pub session: Option<Session>,
    sender: Option<mpsc::Sender<Request>>,
}

#[derive(Default)]
pub struct Session {
    results: Results,
    pub selected: Option<usize>,
    pub chosen_scope: Option<Section>,
    pending: Option<Arc<()>>,
    pub failed: bool,
}

impl Session {
    fn merge(&mut self, result: mail_core::Result<Vec<Hit>>, done: bool) {
        if done {
            self.pending = None;
        }
        let selected = self.selected.and_then(|i| self.rows().get(i)).map(Hit::key);
        match result {
            Ok(hits) => {
                for h in hits {
                    self.results.add(h);
                }
            }
            Err(_) => self.failed = true,
        }
        self.selected = selected.and_then(|key| self.rows().iter().position(|h| h.key() == key));
    }

    pub fn rows(&self) -> &[Hit] {
        &self.results.rows
    }
    pub fn scope(&self) -> Option<Section> {
        self.results.scope
    }
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }
}

impl State {
    pub fn search_field(&self) -> &TextEdit {
        if self.universal.session.is_some() || self.filters.open {
            return &self.search;
        }
        match self.screen {
            Screen::Calendar => &self.calendar.filter,
            Screen::Contacts => &self.contacts.query,
            Screen::Reminders => &self.reminders.query,
            _ => &self.search,
        }
    }

    pub fn prepare_search(&mut self) {
        if self.universal.session.is_none() && self.screen != Screen::Mail {
            self.search = TextEdit::new(&self.search_field().text);
        }
    }

    pub fn begin_search(&mut self) {
        if self.universal.session.is_none() && self.busy.is_none() {
            self.prepare_search();
            self.composer.recipient_picker = None;
            self.universal.session = Some(Session::default());
            self.update_search(None);
        }
    }

    pub fn dismiss_search(&mut self) {
        self.universal.session = None;
        self.search = TextEdit::new(&self.filters.applied.text);
    }

    pub fn update_search(&mut self, scope: Option<Section>) {
        let mut results = Results {
            scope,
            ..Default::default()
        };
        let mut filters = MailSearch::parse(&self.search.text).unwrap_or_else(|_| MailSearch {
            text: self.search.text.clone(),
            ..Default::default()
        });
        let text = std::mem::take(&mut filters.text);
        if filters != MailSearch::default() {
            results.scope = Some(Section::Mail);
        }
        let query = Query::new(&text);
        if !text.is_empty() && results.accepts(Section::Contacts) {
            for c in self.contacts.people.iter().filter(|c| c.is_saved()) {
                let mut fields = vec![
                    c.name.as_str(),
                    &c.email,
                    &c.card.nickname,
                    &c.card.organization,
                    &c.card.title,
                ];
                fields.extend(c.card.phones.iter().map(|p| p.value.as_str()));
                if let Some(rank) = query.rank(&fields.join("\n")) {
                    let detail = [
                        &c.email,
                        &c.card.organization,
                        &c.card.nickname,
                        &c.card.title,
                    ]
                    .into_iter()
                    .map(String::as_str)
                    .chain(c.card.phones.iter().map(|p| p.value.as_str()))
                    .filter(|v| !v.is_empty() && *v != c.display_name())
                    .min_by_key(|v| query.rank(v).is_none())
                    .unwrap_or_default();
                    results.add(Hit {
                        rank,
                        title: c.display_name().into(),
                        detail: detail.into(),
                        target: Target::Contact(c.key().to_owned()),
                    });
                }
            }
        }
        if !text.is_empty() && results.accepts(Section::Reminders) {
            for item in &self.reminders.book.items {
                if let Some(rank) = query.rank(&self.reminders.search_text(item)) {
                    results.add(Hit {
                        rank,
                        title: item.title.clone(),
                        detail: self.reminders.list_name(item).into(),
                        target: Target::Reminder(item.id),
                    });
                }
            }
        }
        if !text.is_empty() && results.accepts(Section::Folders) {
            for a in &self.accounts {
                for f in self.account_folders(a.id) {
                    let name = crate::ui::folder_name(f);
                    if let Some(rank) = query.rank(&format!("{name}\n{}", f.name)) {
                        results.add(Hit {
                            rank,
                            title: name.into(),
                            detail: a.email.clone(),
                            target: Target::Folder(a.id, f.id.clone()),
                        });
                    }
                }
            }
        }
        if results.accepts(Section::Tags) {
            for t in self.tags.book.tags() {
                if let Some(rank) = query.rank(&t.name) {
                    results.add(Hit {
                        rank,
                        title: t.name.clone(),
                        detail: String::new(),
                        target: Target::Tag(t.id),
                    });
                }
            }
        }
        let searching = !text.is_empty() || filters != MailSearch::default();
        if searching && results.accepts(Section::Mail) {
            for thread in self.book.conversations() {
                for m in &thread.members {
                    if self
                        .accounts
                        .iter()
                        .any(|a| a.id == m.key.account && filters.accepts_account(&a.email))
                        && filters.matches_headers(&m.mail, &thread.name)
                        && let Some((rank, detail)) = query.message(&m.mail, &thread.name, "")
                    {
                        results.message(rank, m.clone(), &thread.name, detail);
                    }
                }
            }
        }
        if !text.is_empty() && results.accepts(Section::Calendar) {
            for (source, e) in &self.calendar.events {
                if crate::calendar::visible_in(
                    &self.calendar.preferences,
                    &self.tags.book,
                    *source,
                    e,
                ) && let Some(rank) = query.appointment(e, "")
                {
                    results.appointment(rank, *source, e.clone());
                }
            }
        }
        let mut session = Session {
            chosen_scope: scope,
            results,
            ..Default::default()
        };
        if searching
            && (session.results.accepts(Section::Mail)
                || session.results.accepts(Section::Calendar))
            && let Some(handle) = self.handle.clone()
        {
            let sender = self.universal.sender.get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel::<Request>();
                std::thread::spawn(move || {
                    while let Ok(mut request) = rx.recv() {
                        while let Ok(next) = rx.recv_timeout(std::time::Duration::from_millis(100))
                        {
                            request = next;
                        }
                        if request.token.strong_count() == 0 {
                            continue;
                        }
                        let publish = |result: mail_core::Result<Vec<Hit>>, done: bool| {
                            let token = request.token.clone();
                            handle.update(move |s, _| {
                                if token.strong_count() > 0
                                    && let Some(session) = &mut s.universal.session
                                {
                                    session.merge(result, done);
                                }
                            });
                        };
                        let result = request.run(|rows| publish(Ok(rows), false));
                        publish(result, true);
                    }
                });
                tx
            });
            let token = Arc::new(());
            let request = Request {
                token: Arc::downgrade(&token),
                text,
                scope: session.scope(),
                filters,
                preferences: self.calendar.preferences.clone(),
                tags: self.tags.book.clone(),
            };
            if sender.send(request).is_ok() {
                session.pending = Some(token);
            } else {
                session.failed = true;
            }
        }
        self.universal.session = Some(session);
    }

    pub fn search_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(session) = &mut self.universal.session else {
            return false;
        };
        let len = session.rows().len();
        match event.key {
            Key::Down | Key::Up if len > 0 => {
                let i = if event.key == Key::Down {
                    session.selected.map_or(0, |i| (i + 1) % len)
                } else {
                    session.selected.map_or(len - 1, |i| (i + len - 1) % len)
                };
                session.selected = Some(i);
                tx.scroll_center_unless_visible_in_instant(
                    "universal-results",
                    session.rows()[i].key(),
                );
            }
            Key::Enter if len > 0 => {
                let target = session.rows()[session.selected.unwrap_or(0)].target.clone();
                tx.blur();
                self.open_result(target);
            }
            Key::Escape => {
                self.dismiss_search();
                tx.blur();
            }
            _ => return false,
        }
        true
    }

    pub fn search_in_view(&mut self, scope: Option<Section>) {
        let text = self.search.text.clone();
        match scope {
            Some(Section::Contacts) => {
                self.dismiss_search();
                self.after_settings(move |s| {
                    s.visit_contacts();
                    s.contacts.query = TextEdit::new(text);
                    s.contacts.limit = mail_core::PAGE_SIZE;
                    s.contacts.selected = None;
                });
            }
            Some(Section::Calendar) => {
                self.dismiss_search();
                self.after_settings(move |s| {
                    s.visit_calendar(s.calendar.date, s.calendar.period);
                    s.calendar.filter = TextEdit::new(text);
                });
            }
            Some(Section::Reminders) => {
                self.dismiss_search();
                self.after_settings(move |s| {
                    s.visit_reminders();
                    s.reminders.search(text);
                });
            }
            Some(Section::Folders | Section::Tags) => {}
            _ => self.search(),
        }
    }

    pub fn open_result(&mut self, target: Target) {
        self.dismiss_search();
        self.after_settings(move |s| {
            s.calendar.detail = None;
            s.size_composer(ComposeSize::Minimized);
            match target {
                Target::Reminder(id) => {
                    s.visit_reminders();
                    s.edit_reminder(id);
                }
                Target::Contact(key) => {
                    s.visit_contacts();
                    s.contacts.query = TextEdit::default();
                    s.select_contact(key);
                }
                Target::Event(source, e) => {
                    s.calendar.filter = TextEdit::default();
                    s.visit_calendar(e.when.days().0, s.calendar.period);
                    s.calendar.show_sidebar = false;
                    s.calendar.detail = Some((source, e));
                }
                Target::Message(m) => {
                    s.screen = Screen::Mail;
                    s.account_folder(m.key.account, m.key.folder.clone());
                    s.open_mail_at(m.key, m.mail);
                }
                Target::Folder(account, id) => {
                    s.screen = Screen::Mail;
                    s.account_folder(account, id);
                }
                Target::Tag(id) => s.show_tag(id),
            }
        });
    }
}
