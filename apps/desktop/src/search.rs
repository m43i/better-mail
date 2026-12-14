use crate::state::State;
use mail_core::{MailError, MailSearch, Result};
use rune::TextEdit;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DateBound {
    Since,
    Before,
}

#[derive(Default)]
pub struct Filters {
    pub picker: Option<(DateBound, crate::calendar::picker::DatePicker)>,
    pub applied: MailSearch,
    pub open: bool,
    pub from: TextEdit,
    pub to: TextEdit,
    pub subject: TextEdit,
    pub after: TextEdit,
    pub before: TextEdit,
    pub account: String,
    pub unread: bool,
    pub starred: bool,
    pub attachments: bool,
    pub error: String,
}
#[derive(Clone, Copy)]
pub enum Criterion {
    Unread,
    Starred,
    Attachments,
    From,
    To,
    Subject,
    After,
    Before,
    Account,
}

impl State {
    pub(crate) fn query_from_input(&self) -> Result<MailSearch> {
        let input = MailSearch::parse(&self.search.text)?;
        let mut q = if self.screen == crate::state::Screen::Mail {
            self.filters.applied.clone()
        } else {
            MailSearch::default()
        };
        q.text = input.text;
        if !input.from.is_empty() {
            q.from = input.from;
        }
        if !input.to.is_empty() {
            q.to = input.to;
        }
        if !input.subject.is_empty() {
            q.subject = input.subject;
        }
        if !input.account.is_empty() {
            q.account = input.account;
        }
        q.after = input.after.or(q.after);
        q.before = input.before.or(q.before);
        q.unread |= input.unread;
        q.starred |= input.starred;
        q.attachments |= input.attachments;
        q.validate()?;
        Ok(q)
    }
    pub fn pick_search_date(&mut self, field: DateBound) {
        use chrono::{Local, NaiveDate};
        let after = self.filters.after.text.trim().parse::<NaiveDate>().ok();
        let before = self.filters.before.text.trim().parse::<NaiveDate>().ok();
        let (selected, min, max) = match field {
            DateBound::Since => (after, None, before.and_then(|d| d.pred_opt())),
            DateBound::Before => (before, after.and_then(|d| d.succ_opt()), None),
        };
        self.filters.picker = Some((
            field,
            crate::calendar::picker::DatePicker::new(selected, Local::now().date_naive(), min, max),
        ));
    }
    pub fn toggle_filters(&mut self) {
        if self.filters.open {
            self.filters.open = false;
            self.filters.picker = None;
            self.dismiss_search();
            return;
        }
        self.prepare_search();
        let query = match self.query_from_input() {
            Ok(q) => q,
            Err(e) => {
                self.notice = e.to_string();
                return;
            }
        };
        self.universal.session = None;
        self.filters = Filters {
            open: true,
            picker: None,
            from: TextEdit::new(&query.from),
            to: TextEdit::new(&query.to),
            subject: TextEdit::new(&query.subject),
            after: TextEdit::new(query.after.map(|d| d.to_string()).unwrap_or_default()),
            before: TextEdit::new(query.before.map(|d| d.to_string()).unwrap_or_default()),
            account: query.account,
            unread: query.unread,
            starred: query.starred,
            attachments: query.attachments,
            applied: self.filters.applied.clone(),
            error: String::new(),
        };
    }
    pub fn search(&mut self) {
        match self.query_from_input() {
            Ok(q) => self.submit_query(q),
            Err(e) => self.notice = e.to_string(),
        }
    }
    pub fn apply_filters(&mut self) {
        let f = &self.filters;
        let date = |s: &str| {
            if s.trim().is_empty() {
                Ok(None)
            } else {
                s.trim()
                    .parse()
                    .map(Some)
                    .map_err(|_| MailError::Invalid("Use YYYY-MM-DD for dates.".into()))
            }
        };
        let build = || -> Result<MailSearch> {
            let q = MailSearch {
                text: MailSearch::parse(&self.search.text)?.text,
                from: f.from.text.trim().into(),
                to: f.to.text.trim().into(),
                subject: f.subject.text.trim().into(),
                after: date(&f.after.text)?,
                before: date(&f.before.text)?,
                account: f.account.clone(),
                unread: f.unread,
                starred: f.starred,
                attachments: f.attachments,
            };
            q.validate()?;
            Ok(q)
        };
        match build() {
            Ok(q) => self.submit_query(q),
            Err(e) => self.filters.error = e.to_string(),
        }
    }
    pub fn remove_criterion(&mut self, criterion: Criterion) {
        let mut q = self.filters.applied.clone();
        match criterion {
            Criterion::Unread => q.unread = false,
            Criterion::Starred => q.starred = false,
            Criterion::Attachments => q.attachments = false,
            Criterion::From => q.from.clear(),
            Criterion::To => q.to.clear(),
            Criterion::Subject => q.subject.clear(),
            Criterion::Account => q.account.clear(),
            Criterion::After => q.after = None,
            Criterion::Before => q.before = None,
        }
        self.submit_query(q);
    }
    pub fn submit_query(&mut self, q: MailSearch) {
        self.universal.session = None;
        if self.settings.origin.is_some() {
            self.after_settings(move |s| s.submit_query(q));
            return;
        }
        if self.screen != crate::state::Screen::Mail {
            self.show_pile(mail_engine::threads::Pile::Inbox);
        }
        self.show_folders = false;
        self.notice.clear();
        self.query = q.encode();
        self.search = TextEdit::new(&q.text);
        self.filters = Filters {
            applied: q,
            ..Default::default()
        };
        // A search replaces the list Power through was stepping through.
        self.stop_triage();
        self.clear_reader();
        self.timeline_limit = mail_core::PAGE_SIZE;
        if self.unified && self.pile != mail_engine::threads::Pile::Inbox {
            return;
        }
        if self.handle.is_some() {
            if self.unified {
                for group in self.sections.values_mut() {
                    group.page = Default::default();
                    group.loading = None;
                    group.warning.clear();
                }
            }
            self.page = Default::default();
            self.load_page(false);
        }
    }
}
