//! Deterministic fixtures for Rune's headless desktop checks.
use crate::state::{Screen, State};
use mail_core::{Account, Draft, Folder, Letter, Provider, Summary, Uuid};
pub fn servers(s: &mut State) {
    s.screen = Screen::Servers;
}
pub fn compose(s: &mut State) {
    mailbox(s);
    s.compose(Draft {
        to: "Avery Chen <avery@example.org>".into(),
        subject: "Re: Field notes from the coast".into(),
        ..Default::default()
    });
}
pub fn compose_rich(s: &mut State) {
    use mail_core::{DraftSpan, InlineStyle};

    mailbox(s);
    let intro = "Winter issue";
    let link = "the page proofs";
    let prefix = format!("{intro}\n\nHi Avery,\n\nI’ve uploaded ");
    let body = format!("{prefix}{link} for Thursday. The captions are on pages 6–8.\n\nAlex");
    let link_start = prefix.len();
    s.compose(Draft {
        to: "Avery Chen <avery@example.org>".into(),
        subject: "Re: Field notes from the coast".into(),
        formatting: vec![
            DraftSpan {
                range: 0..intro.len(),
                style: InlineStyle::Bold,
            },
            DraftSpan {
                range: link_start..link_start + link.len(),
                style: InlineStyle::Link("https://example.org/proofs".into()),
            },
        ],
        body,
        ..Default::default()
    });
}

/// Two inboxes refreshing, one of them finished.
pub fn syncing(s: &mut State) {
    mailbox(s);
    s.sync_batch = 2;
    let id = s.accounts[1].id;
    s.sections.entry(id).or_default().loading = Some(Uuid::from_u128(9));
}

pub fn mailbox(s: &mut State) {
    let id = Uuid::from_u128(1);
    s.accounts = vec![
        Account {
            id,
            email: "alex@example.org".into(),
            provider: Provider::Gmail,
        },
        Account {
            id: Uuid::from_u128(0x70000000000000000000000000000002),
            email: "studio@example.com".into(),
            provider: Provider::Exchange,
        },
    ];
    s.active = Some(id);
    s.screen = Screen::Mail;
    s.last_synced =
        chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 12, 10, 9, 41, 0).single();
    s.folders = ["Inbox", "Starred", "Sent", "Drafts", "Archive", "Trash"]
        .into_iter()
        .map(|name| Folder {
            role: Default::default(),
            id: name.into(),
            name: name.into(),
            inbox: name == "Inbox",
        })
        .collect();
    s.folder = "Inbox".into();
    for (i, (from, subject)) in [
        (
            "Avery Chen <avery@example.org>",
            "Field notes from the coast",
        ),
        (
            "Morgan Ellis <morgan@example.org>",
            "Revised proofs for the winter issue",
        ),
        ("Studio North <hello@example.com>", "Friday studio visit"),
        (
            "Lea Park <lea@example.org>",
            "Re: Your interview transcript",
        ),
        (
            "Sam Rivera <sam@example.org>",
            "Print samples are on their way",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        s.page.messages.push(Summary {
            to: if i < 3 {
                "alex@example.org".into()
            } else {
                "studio@example.com".into()
            },
            has_attachments: Some(i == 1 || i == 4),
            thread_keys: vec![],
            internet_id: None,
            id: i.to_string(),
            subject: subject.into(),
            snippet: [
                "Hi Alex, the light along the seawall held longer than we expected.",
                "The revised proofs are ready. I have attached the new cover layout.",
                "Would Friday morning work for a visit to the studio?",
                "Thanks for sending the transcript. My edits are below.",
                "The printer sent the samples this morning. They should arrive tomorrow.",
            ][i]
                .into(),
            from: from.into(),
            date: [
                "2026-12-09T10:42:00Z",
                "2026-12-08T15:15:00Z",
                "2026-12-06T09:10:00Z",
                "Tue, 8 Dec 2026 19:25:00 +0100",
                "2026-12-07T08:30:00Z",
            ][i]
                .into(),
            received_at_ms: None,
            read: i == 0 || i > 2,
            starred: i == 1,
        });
    }
    s.unified = true;
    s.inbox_view = crate::focus::InboxView::Inboxes;
    s.timeline_limit = mail_core::PAGE_SIZE;
    for (index, account) in s.accounts.iter().enumerate() {
        let group = s.sections.entry(account.id).or_default();
        group.folders = s.folders.clone();
        group.inbox = s.folder.clone();
        group.page.messages = s
            .page
            .messages
            .iter()
            .skip(if index == 0 { 0 } else { 3 })
            .take(if index == 0 { 3 } else { 2 })
            .cloned()
            .collect();
    }
    use mail_engine::threads::{Conversation, Member, MessageKey, Pile};
    s.book = s
        .accounts
        .iter()
        .flat_map(|account| {
            let inbox = &s.sections[&account.id];
            inbox.page.messages.iter().map(move |message| {
                let key = MessageKey {
                    account: account.id,
                    folder: inbox.inbox.clone(),
                    id: message.id.clone(),
                };
                let mut members = vec![Member {
                    key: key.clone(),
                    mail: message.clone(),
                    other_copies: Vec::new(),
                }];
                if message.id == "0" {
                    members.push(Member {
                        key: MessageKey {
                            id: "5".into(),
                            ..key
                        },
                        mail: Summary {
                            id: "5".into(),
                            from: "Alex".into(),
                            date: "2026-12-05T13:00:00Z".into(),
                            subject: message.subject.clone(),
                            read: true,
                            ..Default::default()
                        },
                        other_copies: Vec::new(),
                    });
                }
                Conversation {
                    id: Uuid::from_u128(10 + u128::from(message.id.as_bytes()[0])),
                    name: String::new(),
                    pile: Pile::Inbox,
                    comeback: Default::default(),
                    members,
                }
            })
        })
        .collect();
    s.book_ready = true;
    s.indexed_accounts = s.accounts.iter().map(|a| a.id).collect();
    if let Some(item) = s.page.messages.first() {
        s.selected_key = Some(MessageKey {
            account: id,
            folder: s.folder.clone(),
            id: item.id.clone(),
        });
        let proof = include_bytes!("../assets/scenes/coast-proof.eml");
        if let Ok(letter) = Letter::parse(proof) {
            s.reader_images = crate::ui::inline_media::ReaderImages::from_letter(&letter);
            s.selected = Some((item.clone(), letter));
        }
    }
}

/// A personal email inside a white, full-width table produced by a mail editor.
pub fn themed_mail(s: &mut State) {
    mailbox(s);
    let Some((_, letter)) = &mut s.selected else {
        return;
    };
    let raw = br##"From: Avery Chen <avery@example.org>
To: Alex <alex@example.org>
Subject: Field notes from the coast
Content-Type: text/html; charset=utf-8

<style>html, body { height:100%; width:100%; background:#fff } table {border-collapse:collapse}</style>
<table width="100%" border="0" bgcolor="white"><tr><td>
<p>Hi Alex,</p>
<p>The light along the seawall held. I think we have our <b>opening photograph</b> for the winter issue.</p>
<p>Could you check the captions in the <a href="https://example.org/coast/proof">page proofs</a> before Thursday?</p>
<p>Thanks,<br>Avery</p>
<div class="gmail_quote" style="border-left:1px solid grey">Please send the final captions this week.</div>
</td></tr></table>"##;
    if let Ok(parsed) = Letter::parse(raw) {
        *letter = parsed;
        s.reader_images = crate::ui::inline_media::ReaderImages::from_letter(letter);
        s.reader.document = letter
            .html_for_layout()
            .and_then(|html| crate::ui::html_mail::Document::parse(html, &mut s.reader_images));
    }
}

/// A styled multipart newsletter with an embedded proof and an optional hosted image.
pub fn html_mail(s: &mut State) {
    mailbox(s);
    let Some((_, letter)) = &mut s.selected else {
        return;
    };
    let template = r##"<html><head><style>.masthead {background-color:#244943;color:#ffffff;padding:20px}
        .copy {padding:18px;color:#21332d} .button {background-color:#24534a;color:#ffffff;padding:8px 14px;border-radius:4px;letter-spacing:1px;word-spacing:2px;text-decoration:none}</style></head>
        <body bgcolor="#f8f6ee"><table width="100%" cellspacing="0" cellpadding="0"><tr><td class="masthead">
        <b>Coast Journal</b></td><td class="masthead" align="right">December edition</td></tr></table>
        <div class="copy"><h2>Winter print proof</h2><p>Hi Alex,</p>
        <p>These are the <strong>six inks</strong> for our winter issue.</p>
        <img src="cid:coast-inks@example.org" alt="Six ink swatches">
        <p>Please check the <a href="https://example.org/captions" style="color:#21332d;text-decoration:underline">captions</a> before Thursday.</p>
        <a class="button" href="https://example.org/proofs">View page proofs</a>
        <p><img src="https://example.org/winter-cover.jpg" alt="Winter cover"></p></div></body></html>"##;
    letter.html = Some(template.to_string());
    letter.themed_html_version = 0;
    s.reader.document = crate::ui::html_mail::Document::parse(template, &mut s.reader_images);
}

/// Rounded call-to-action buttons, cards and images as newsletters write them.
pub const ROUNDED_LETTER: &str = r##"<html><body bgcolor="#f1f3f4" style="margin:0;font-family:Arial,sans-serif;color:#202124">
<table width="100%" cellpadding="0" cellspacing="0" border="0"><tr><td style="padding:20px">
<table cellpadding="0" cellspacing="0" border="0"><tr><td align="center" bgcolor="#1a73e8" style="border-radius:6px"><a href="https://example.org/confirm" style="display:inline-block;padding:12px 24px;background:#1a73e8;color:#ffffff;border-radius:6px;text-decoration:none;font-weight:bold">Confirm address</a></td></tr></table>
<p><a href="https://example.org/outline" style="display:inline-block;padding:10px 20px;border:2px solid #1a73e8;border-radius:8px;color:#1a73e8;text-decoration:none">Outlined</a>
<a href="https://example.org/filled" style="display:inline-block;padding:10px 20px;background:#e8f0fe;border:1px solid #1a73e8;border-radius:8px;color:#1a73e8;text-decoration:none">Filled with border</a></p>
<p><a href="https://example.org/pill" style="display:inline-block;padding:10px 28px;background:#0b8043;color:#ffffff;border-radius:999px;text-decoration:none">Pill</a>
<a href="https://example.org/ellipse" style="display:inline-block;padding:10px 28px;background:#a142f4;color:#ffffff;border-radius:50%;text-decoration:none">Half</a>
<a href="https://example.org/inline" style="padding:6px 12px;background:#d93025;color:#ffffff;border-radius:6px;text-decoration:none">Inline link</a></p>
<div style="background:#ffffff;border:1px solid #dadce0;border-radius:12px;padding:16px;margin:12px 0">A card with a border.</div>
<p><img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAABgAAAAYCAMAAADXqc3KAAAASFBMVEX0tADzrwLyqgXxpQfwoQrvnAztlw7skhHrjRPqiBbpgxjofhrneh3mdR/lcCHkayTjZibiYSngXCvfVy3eUzDdTjLcSTXbRDe4Q+jOAAAAQElEQVQoz3XBhwGAIADAsIqAAyci/v+pFzQBMwiCYBREQRJkwSSYBYtgFRTBJtgFh+AUXIJbUAWPoAleQRd84gfOpRnhSFu5EwAAAABJRU5ErkJggg==" width="64" height="64" alt="Avatar" style="border-radius:50%">
<span style="display:inline-block;width:96px;height:48px;background:#e8710a;border-radius:24px 0 24px 0"></span>
<span style="display:inline-block;width:96px;height:48px;background:#188038;border:4px solid #0d652d;border-radius:30px 6px"></span></p>
<table cellpadding="0" cellspacing="0" border="0"><tr><td style="border:1px solid #1a73e8;border-radius:4px;background:#e8f0fe;padding:8px 16px"><a href="https://example.org/cell" style="color:#1a73e8;text-decoration:none">Cell with a border</a></td></tr></table>
<p><a href="https://example.org/raised" style="display:inline-block;padding:10px 20px;background:#f9ab00;border:1px solid #f9ab00;border-bottom:4px solid #b06000;border-radius:10px;color:#202124;text-decoration:none">Raised</a>
<span style="display:inline-block;padding:10px 20px;background:#fef7e0;border:2px dashed #e37400;border-radius:12px">SAVE20</span></p>
<p><span style="display:inline-block;padding:10px 20px;border:2px solid #1a73e8;border-bottom-color:transparent;border-radius:12px">Open tab</span>
<span style="display:inline-block;padding:10px 20px;border-top:3px dashed #d93025;border-radius:12px">Dashed top</span>
<span style="display:inline-block;padding:10px 20px;border-style:dashed;border-color:#188038;border-width:2px 6px;border-radius:12px">Wide sides</span></p>
</td></tr></table></body></html>"##;

/// A designed letter made of rounded buttons, cards and images.
pub fn rounded_mail(s: &mut State) {
    mailbox(s);
    let Some((_, letter)) = &mut s.selected else {
        return;
    };
    letter.html = Some(ROUNDED_LETTER.to_string());
    letter.themed_html_version = 0;
    s.reader.document = crate::ui::html_mail::Document::parse(ROUNDED_LETTER, &mut s.reader_images);
}

pub fn maximized(s: &mut State) {
    compose(s);
    s.size_composer(crate::state::ComposeSize::Maximized);
}
pub fn minimized(s: &mut State) {
    compose(s);
    s.size_composer(crate::state::ComposeSize::Minimized);
}

/// Device-local tags: Editorial, Production and Clients are visible; Personal is hidden.
pub fn tags(s: &mut State) -> [Uuid; 4] {
    use mail_engine::tags::{Tag, TagColor};
    let ids = [41, 42, 43, 44].map(Uuid::from_u128);
    for (id, name, color) in [
        (ids[0], "Editorial", TagColor::Purple),
        (ids[1], "Production", TagColor::Orange),
        (ids[2], "Clients", TagColor::Teal),
        (ids[3], "Personal", TagColor::Pink),
    ] {
        s.tags.book.upsert(Tag {
            id,
            name: name.into(),
            color,
        });
    }
    ids
}

/// A week with tagged, overlapping, long, all-day and hidden appointments around today.
pub fn calendar(s: &mut State) {
    use chrono::{Datelike, Days, Local, TimeZone};
    use mail_core::calendar::{Appointment, CalendarCollection, When};
    use mail_engine::tags::TagTarget;
    mailbox(s);
    s.screen = Screen::Calendar;
    let [editorial, production, clients, personal] = tags(s);
    let d = s.calendar.date;
    let monday = d - Days::new(u64::from(d.weekday().num_days_from_monday()));
    let accounts = [Some(s.accounts[0].id), Some(s.accounts[1].id), None];
    s.calendar.collections.insert(
        s.accounts[1].id,
        vec![
            CalendarCollection {
                id: "client-work".into(),
                name: "Client work".into(),
                color: Some("#956CCF".into()),
                writable: true,
                creatable: Some(true),
            },
            CalendarCollection {
                id: "travel".into(),
                name: "Travel".into(),
                color: Some("#29887D".into()),
                writable: true,
                creatable: Some(true),
            },
            CalendarCollection {
                id: "personal".into(),
                name: "Personal".into(),
                color: Some("#C46237".into()),
                writable: true,
                creatable: Some(true),
            },
        ],
    );
    let timed = [
        (
            0,
            (9, 0),
            45,
            "Editorial stand-up",
            "Studio",
            0,
            Some(editorial),
        ),
        (
            0,
            (14, 0),
            90,
            "Winter issue proofs",
            "https://meet.google.com/rju-wrdr-oeo",
            1,
            Some(production),
        ),
        (0, (14, 30), 45, "Caption pass with Morgan", "", 2, None),
        (1, (11, 0), 45, "Photo review", "Video call", 0, None),
        (
            4,
            (10, 0),
            60,
            "Coastal archive visit",
            "Harbor library",
            1,
            None,
        ),
        (
            7,
            (15, 0),
            45,
            "Interview with Avery",
            "Studio",
            0,
            Some(editorial),
        ),
    ];
    let relative = [
        (
            1,
            (10, 0),
            90,
            "Client pitch: Harbor Weekly redesign and spring subscription campaign",
            "Harbor Weekly offices",
            1,
            Some(clients),
        ),
        (
            2,
            (13, 0),
            60,
            "Sync with the print studio",
            "",
            2,
            Some(production),
        ),
        (4, (8, 0), 60, "Dentist", "", 2, Some(personal)),
    ];
    let events =
        timed
            .into_iter()
            .map(|(offset, time, minutes, title, place, source, tag)| {
                // This week's appointments stay in it when today is late in the week.
                let late = offset < 7 && d + Days::new(offset) >= monday + Days::new(7);
                let day = if late { monday } else { d } + Days::new(offset);
                (day, time, minutes, title, place, source, tag)
            })
            .chain(relative.into_iter().map(
                |(offset, time, minutes, title, place, source, tag)| {
                    (
                        monday + Days::new(offset),
                        time,
                        minutes,
                        title,
                        place,
                        source,
                        tag,
                    )
                },
            ));
    for (i, (day, (hour, minute), minutes, title, place, source, tag)) in events.enumerate() {
        let Some(start) = day
            .and_hms_opt(hour, minute, 0)
            .and_then(|v| Local.from_local_datetime(&v).earliest())
        else {
            continue;
        };
        let calendar_id = (source == 1).then(|| {
            if title == "Coastal archive visit" {
                "travel".into()
            } else {
                "client-work".into()
            }
        });
        let source = accounts[source];
        let id = i.to_string();
        if let Some(tag) = tag {
            s.tags
                .book
                .set(&TagTarget::appointment(source, &id), tag, true);
        }
        s.calendar.events.push((
            source,
            Appointment {
                calendar_id,
                id,
                title: title.into(),
                location: place.into(),
                scheduling: Default::default(),
                meeting: None,
                when: When::Timed {
                    start: start.to_utc(),
                    end: start.to_utc() + chrono::Duration::minutes(minutes),
                },
            },
        ));
    }
    let print_run = Appointment {
        calendar_id: None,
        id: "print-run".into(),
        title: "Winter issue print run".into(),
        location: "Lumen Prints".into(),
        scheduling: Default::default(),
        meeting: None,
        when: When::AllDay {
            start: monday,
            end: monday + Days::new(2),
        },
    };
    s.tags.book.set(
        &TagTarget::appointment(Some(s.accounts[1].id), &print_run.id),
        production,
        true,
    );
    s.calendar.events.push((Some(s.accounts[1].id), print_run));
    s.calendar.events.push((
        None,
        Appointment {
            calendar_id: None,
            id: "market".into(),
            title: "Winter market".into(),
            location: String::new(),
            scheduling: Default::default(),
            meeting: None,
            when: When::AllDay {
                start: monday + Days::new(5),
                end: monday + Days::new(6),
            },
        },
    ));
    s.calendar.preferences.hidden_tags.insert(personal);
}

/// Conversations tagged on this device, with the Editorial tag view open.
pub fn mail_tags(s: &mut State) {
    use mail_engine::tags::TagTarget;
    mailbox(s);
    let [editorial, production, clients, _] = tags(s);
    let threads: Vec<_> = {
        let mut list: Vec<_> = s.book.conversations().map(|t| t.id).collect();
        list.sort();
        list
    };
    for (thread, tag) in threads
        .iter()
        .zip([editorial, production, editorial, clients])
    {
        s.tags
            .book
            .set(&TagTarget::Conversation(*thread), tag, true);
    }
    if let Some(first) = threads.first() {
        s.tags
            .book
            .set(&TagTarget::Conversation(*first), production, true);
    }
    s.show_tag(editorial);
    let first = s
        .tag_rows(editorial)
        .first()
        .map(|m| (m.key.clone(), m.mail.clone()));
    if let Some((key, mail)) = first {
        s.selected = letter(
            &mail.from,
            &mail.subject,
            "Hi Alex, the light along the seawall held longer than we expected.\r\n\r\nAvery",
        )
        .map(|l| (mail, l));
        s.selected_key = Some(key);
    }
}
pub fn icloud(s: &mut State) {
    s.login.email = rune::TextEdit::new("alex@icloud.com");
    s.discover();
}

pub fn contacts(s: &mut State) {
    use mail_engine::contacts::Contact;
    mailbox(s);
    s.screen = Screen::Contacts;
    s.contacts.people = [
        ("Avery Chen", "avery@example.org", true),
        ("Lea Park", "lea@example.org", true),
        ("Morgan Ellis", "morgan@example.org", false),
        ("Studio North", "hello@example.com", false),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, email, saved))| Contact {
        id: saved.then(|| Uuid::from_u128(42 + i as u128)),
        name: name.into(),
        email: email.into(),
        accounts: vec![s.accounts[i % s.accounts.len()].id],
        address_books: (email == "hello@example.com")
            .then(|| s.accounts[1].id)
            .into_iter()
            .collect(),
        ..Default::default()
    })
    .collect();
    let mut people = std::mem::take(&mut s.contacts.people).to_vec();
    if let Some(avery) = people.first_mut() {
        use mail_core::CardField;
        avery.card = mail_core::ContactCard {
            nickname: "Ave".into(),
            organization: "Coastal Review".into(),
            title: "Field editor".into(),
            birthday: "--04-12".into(),
            emails: vec![
                CardField::new("work", "avery@example.org"),
                CardField::new("home", "avery.chen@example.net"),
            ],
            phones: vec![CardField::new("mobile", "+49 151 5550 1234")],
            addresses: vec![CardField::new(
                "work",
                "Hafenstraße 12\n20457 Hamburg\nGermany",
            )],
            urls: vec![CardField::new("", "coastal-review.example")],
            note: "Prefers calls before noon.".into(),
        };
    }
    s.contacts.people = people.into_iter().collect();
    s.select_contact("avery@example.org".into());
}

pub fn settings(s: &mut State, tab: crate::settings::Tab) {
    mailbox(s);
    s.open_settings();
    s.settings_tab(tab);
}

pub(crate) fn letter(from: &str, subject: &str, body: &str) -> Option<Letter> {
    let raw = format!(
        "From: {from}\r\nTo: alex@example.org\r\nSubject: {subject}\r\nDate: Wed, 9 Dec 2026 08:12:00 +0000\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{body}\r\n"
    );
    Letter::parse(raw.as_bytes()).ok()
}

/// First-time senders awaiting a decision and a screened-out sender.
pub fn screener(s: &mut State) {
    use mail_engine::threads::{Conversation, Member, MessageKey, Pile};
    mailbox(s);
    let account = s.accounts[0].id;
    s.screening.accounts.insert(account);
    let mut book: Vec<Conversation> = s.book.conversations().cloned().collect();
    for (n, (from, subject, snippet, pile)) in [
        (
            "Harbor Weekly <news@harbor.example>",
            "This week on the waterfront",
            "Ferry timetables, the winter market and a walk along the old pier.",
            Pile::Screener,
        ),
        (
            "Lumen Prints <hello@lumen.example>",
            "Your quote for 400 copies",
            "Thanks for your enquiry. Here is the quote for the winter issue.",
            Pile::Screener,
        ),
        (
            "Coupons Daily <deals@coupons.example>",
            "48 hours only",
            "Save on everything this weekend.",
            Pile::ScreenedOut,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("s{n}");
        let mail = Summary {
            id: id.clone(),
            from: from.into(),
            to: "alex@example.org".into(),
            subject: subject.into(),
            snippet: snippet.into(),
            date: format!("2026-12-10T0{}:30:00Z", 8 - n),
            ..Default::default()
        };
        book.push(Conversation {
            id: Uuid::from_u128(200 + n as u128),
            name: String::new(),
            pile,
            comeback: Default::default(),
            members: vec![Member {
                key: MessageKey {
                    account,
                    folder: "Inbox".into(),
                    id,
                },
                mail,
                other_copies: Vec::new(),
            }],
        });
    }
    s.book = book.into_iter().collect();
    s.pile = Pile::Screener;
    let first = s
        .pile_rows()
        .first()
        .map(|m| (m.key.clone(), m.mail.clone()));
    if let Some((key, mail)) = first {
        s.selected = letter(
            &mail.from,
            &mail.subject,
            "Ferry timetables, the winter market and a walk along the old pier.\r\n\r\nRead the full issue on our website.",
        )
        .map(|l| (mail, l));
        s.selected_key = Some(key);
    }
}

/// Focus with the mailbox scene's two unread messages (one of them starred), a Set aside
/// conversation and a starred message filed in Archive; the starred unread message is open.
pub fn focus(s: &mut State) {
    use mail_engine::threads::{Conversation, Member, MessageKey, Pile};
    mailbox(s);
    s.inbox_view = crate::focus::InboxView::Focus;
    let (first, second) = (s.accounts[0].id, s.accounts[1].id);
    for (account, id, from, subject, snippet, date, starred, pile) in [
        (
            first,
            "7",
            "Mira Novak <mira@example.org>",
            "Typeface licences for the spring issue",
            "Here are the licence terms we discussed. Nothing is due until March.",
            "2026-12-04T11:20:00Z",
            false,
            Pile::SetAside,
        ),
        (
            second,
            "8",
            "Northwind Print <billing@example.com>",
            "Invoice 2041 for the winter issue",
            "Payment is due within 30 days of delivery.",
            "2026-12-03T08:05:00Z",
            true,
            Pile::Inbox,
        ),
    ] {
        let key = MessageKey {
            account,
            folder: "Archive".into(),
            id: id.into(),
        };
        let mail = Summary {
            id: id.into(),
            from: from.into(),
            to: s
                .accounts
                .iter()
                .find(|a| a.id == account)
                .map(|a| a.email.clone())
                .unwrap_or_default(),
            subject: subject.into(),
            snippet: snippet.into(),
            date: date.into(),
            read: true,
            starred,
            ..Default::default()
        };
        s.book = s
            .book
            .conversations()
            .cloned()
            .chain([Conversation {
                id: Uuid::from_u128(100 + u128::from(id.as_bytes()[0])),
                name: String::new(),
                pile,
                comeback: Default::default(),
                members: vec![Member::new(key, mail)],
            }])
            .collect();
    }
    open_unread(s);
}

/// Focus with a conversation that returned to the inbox and two that will return, one of them
/// tomorrow morning.
pub fn focus_returns(s: &mut State) {
    use mail_engine::{
        comeback::Comeback,
        threads::{Conversation, Member, MessageKey, Pile},
    };
    focus(s);
    let account = s.accounts[0].id;
    let tomorrow = crate::comeback::choices()
        .into_iter()
        .find(|(name, _)| matches!(name, crate::i18n::Label::Tomorrow));
    let Some((_, next)) = tomorrow else {
        return;
    };
    let last = next + 3 * 24 * 60 * 60 * 1000;
    let mut book: Vec<Conversation> = s.book.conversations().cloned().collect();
    for (n, (from, subject, snippet, pile, comeback)) in [
        (
            "Jonas Weber <jonas@example.org>",
            "Contract for the exhibition space",
            "Could you send the signed copy back by Friday?",
            Pile::Inbox,
            Comeback::Back,
        ),
        (
            "Lea Park <lea@example.org>",
            "Train tickets for Lisbon",
            "The prices drop again at the start of the week.",
            Pile::SetAside,
            Comeback::At(next),
        ),
        (
            "Coastal Review <desk@example.org>",
            "Questions about the interview",
            "Here are the three questions we still have for you.",
            Pile::ReplyLater,
            Comeback::At(last),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = format!("r{n}");
        let key = MessageKey {
            account,
            folder: "Inbox".into(),
            id: id.clone(),
        };
        let mail = Summary {
            id,
            from: from.into(),
            to: "alex@example.org".into(),
            subject: subject.into(),
            snippet: snippet.into(),
            date: format!("2026-12-0{}T09:15:00Z", 3 - n),
            read: true,
            ..Default::default()
        };
        book.push(Conversation {
            id: Uuid::from_u128(300 + n as u128),
            name: String::new(),
            pile,
            comeback,
            members: vec![Member::new(key, mail)],
        });
    }
    s.book = book.into_iter().collect();
    open_unread(s);
}

/// Power through asking when the open conversation should return.
pub fn return_menu(s: &mut State) {
    focus_returns(s);
    s.triage = Some(crate::triage::Triage::new(s.power_through_queue()));
    s.file_open_message(mail_engine::threads::Pile::SetAside);
}

/// An order confirmation whose line items put a small picture beside text that takes the rest.
pub fn order_mail(s: &mut State) {
    mailbox(s);
    let Some((_, letter)) = &mut s.selected else {
        return;
    };
    let item = |name: &str, price: &str| {
        format!(
            r##"<tr style="width:100%"><td style="padding-bottom:15px"><table style="border-spacing:0;border-collapse:collapse"><tr>
            <td><img src="cid:coast-inks@example.org" align="left" width="60" height="60" style="margin-right:15px;border-radius:8px;border:1px solid #e5e5e5"></td>
            <td style="width:100%"><span style="font-size:16px;font-weight:600;line-height:1.4;color:#555">{name}</span><br><span style="font-size:14px;color:#999">Black</span></td>
            <td style="white-space:nowrap"><p style="color:#555;line-height:150%;font-size:16px;font-weight:600;margin:0 0 0 15px" align="right">{price}</p></td></tr></table></td></tr>"##
        )
    };
    let template = format!(
        r##"<html><head><style>.row {{width:100%}}</style></head><body style="margin:0;background:#fff;font-family:Arial,sans-serif">
        <table class="row" style="width:100%;border-spacing:0"><tr><td align="center"><table style="width:560px;text-align:left"><tr><td>
        <h3 style="font-weight:normal;font-size:20px;margin:0 0 25px">Order summary</h3></td></tr></table>
        <table style="width:560px;text-align:left"><tr><td><table class="row" style="width:100%">{}{}</table></td></tr></table></td></tr></table></body></html>"##,
        item(
            "Walking pad with remote, foldable, 1 to 6 km/h × 1",
            "€189.00"
        ),
        item("Silicone oil × 2", "€12.00"),
    );
    s.reader.document = crate::ui::html_mail::Document::parse(&template, &mut s.reader_images);
    letter.html = Some(template);
    letter.themed_html_version = 0;
}

/// Opens the newest unread message the list shows, as Power through would.
fn open_unread(s: &mut State) {
    let Some(key) = s.power_through_queue().first().cloned() else {
        return;
    };
    let Some(mail) = s
        .thread_for(&key)
        .and_then(|t| t.members.iter().find(|m| m.key == key))
        .map(|m| m.mail.clone())
    else {
        return;
    };
    s.selected = letter(
        &mail.from,
        &mail.subject,
        "The revised proofs are ready. I have attached the new cover layout.\r\n\r\nCould you check the captions on pages 6 to 8 before Thursday?\r\n\r\nMorgan",
    )
    .map(|l| (mail, l));
    s.selected_key = Some(key);
}

/// Power through new from Focus, on the first of its two unread messages.
pub fn power_through(s: &mut State) {
    focus(s);
    s.triage = Some(crate::triage::Triage::new(s.power_through_queue()));
}

/// Three conversations from both accounts chosen in Inboxes, with the bulk toolbar.
pub fn mail_selection(s: &mut State) {
    use mail_engine::threads::MessageKey;
    mailbox(s);
    tags(s);
    s.clear_reader();
    let (first, second) = (s.accounts[0].id, s.accounts[1].id);
    for (account, id) in [(first, "0"), (second, "3"), (first, "1")] {
        s.toggle_row(&MessageKey {
            account,
            folder: "Inbox".into(),
            id: id.into(),
        });
    }
}

/// The selection being dragged over Reply later, with an account's folders open below.
pub fn mail_drag(s: &mut State) {
    mail_selection(s);
    let rows = s.selected_rows();
    let second = s.accounts[1].id;
    s.expanded_accounts.insert(second);
    let mut drag = crate::selection::DragSession::new(rows);
    drag.pointer = Some([150., 176.]);
    drag.in_sidebar = true;
    drag.target = Some(crate::selection::DropTarget::Pile(
        mail_engine::threads::Pile::ReplyLater,
    ));
    s.drag = Some(drag);
}
