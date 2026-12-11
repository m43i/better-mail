use super::components::*;
use crate::{contacts::ContactPage, i18n::Label as L, state::State};
use mail_engine::contacts::Contact;
use rune::{Color, El, col, el, icon, row};

glyph!(CONTACT_BACK, "m14 6-6 6 6 6");

pub fn view(s: &State, p: Palette, width: f32) -> El {
    let compact = width < 800.;
    let show_detail =
        s.contacts.page != ContactPage::Browse || s.contacts.selected_person().is_some();
    let mut panes = row().w_full().grow(1.).min_h(0.);
    if !compact || !show_detail {
        let list = directory(s, p);
        panes = panes.child(if compact { list.grow(1.) } else { list.w(288.) });
    }
    if !compact || show_detail {
        panes = panes.child(details(s, p, compact));
    }
    let mut page = col()
        .key("contacts-view")
        .grow(1.)
        .min_w(0.)
        .h_full()
        .fill(p.bg)
        .child(panes);
    if s.busy.is_some() || !s.notice.is_empty() {
        page = page.child(notice(s, p));
    }
    page
}

fn directory(s: &State, p: Palette) -> El {
    let contacts = &s.contacts;
    let query = contacts.query.text.trim();
    let mut list = col().px(8.).py(6.).gap(2.);
    let limit = contacts.limit.max(mail_core::PAGE_SIZE);
    let mut count = 0;
    for person in contacts
        .people
        .iter()
        .filter(|c| c.is_saved() && c.matches(query))
        .take(limit + 1)
    {
        count += 1;
        if count > limit {
            break;
        }
        let email = &person.email;
        let key = person.key().to_owned();
        let active = contacts.selected.as_ref() == Some(&key);
        let mut line = col()
            .grow(1.)
            .min_w(0.)
            .gap(2.)
            .child(label(person.display_name(), NAV_ON, p.ink).truncate());
        if !person.name.is_empty() && !email.is_empty() {
            line = line.child(label(email, META, p.muted).truncate());
        }
        list = list.child(
            press(
                row()
                    .w_full()
                    .h(48.)
                    .px(8.)
                    .gap(9.)
                    .center_y()
                    .radius(7.)
                    .fill(if active {
                        p.selected
                    } else {
                        Color::TRANSPARENT
                    })
                    .hover(if active { p.selected } else { p.hover })
                    .child(initials(person, p, 30.))
                    .child(line),
                format!("contact-{key}"),
                person.display_name(),
                move |s| s.select_contact(key.clone()),
            )
            .help(person.display_name()),
        );
    }
    if count == 0 && (contacts.loading || !contacts.syncing.is_empty()) {
        list = list.child(label(L::Working.get(), META, p.muted).padding(10.));
    } else if count == 0 && s.busy.is_none() {
        list = list.child(
            label(
                if query.is_empty() {
                    L::NoContacts
                } else {
                    L::NoMatchingContacts
                }
                .get(),
                BODY,
                p.muted,
            )
            .padding(10.)
            .wrap(),
        );
    } else if count > limit {
        list = list.child(button(p, "contacts-more", L::More, false, |s| {
            s.contacts.limit = s
                .contacts
                .limit
                .max(mail_core::PAGE_SIZE)
                .saturating_add(mail_core::PAGE_SIZE)
        }));
    }
    let search = form_input(
        &contacts.query,
        p,
        "contact-search",
        L::SearchContacts.get(),
    )
    .on_edit(|s: &mut State| &mut s.contacts.query)
    .on_input_change(|s: &mut State, _| s.contacts.limit = mail_core::PAGE_SIZE);
    let errors = s.accounts.iter().filter_map(|account| {
        let error = contacts.sync_errors.get(&account.id)?;
        let id = account.id;
        let description = match error {
            mail_core::MailError::ContactConsent => L::AddressBookConsent.get().to_owned(),
            _ => error.to_string(),
        };
        let row = col()
            .px(12.)
            .py(5.)
            .gap(3.)
            .child(label(&account.email, NAV_ON, p.ink).wrap())
            .child(label(description, META, p.muted).wrap());
        Some(if matches!(error, mail_core::MailError::ContactConsent) {
            row.child(button(
                p,
                &format!("contacts-reconnect-{id}"),
                L::Reconnect,
                false,
                move |s| s.reconnect_address_book(id),
            ))
        } else {
            row
        })
    });
    let can_sync = s
        .accounts
        .iter()
        .any(|a| mail_engine::contacts::has_address_book(&a.provider));
    col()
        .h_full()
        .min_w(0.)
        .fill(p.card)
        .border_sides([0., 1., 0., 0.], p.rule)
        .child(
            row()
                .h(HEADER_H)
                .px(14.)
                .gap(6.)
                .center_y()
                .border_sides([0., 0., 1., 0.], p.rule)
                .child(label(L::Contacts.get(), HEADING, p.ink).grow(1.).truncate())
                .children(can_sync.then(|| {
                    icon_button(
                        p,
                        "refresh-contacts",
                        L::Refresh,
                        &REFRESH,
                        State::sync_address_books,
                    )
                    .disabled(!contacts.syncing.is_empty())
                }))
                .child(primary_icon_button(
                    p,
                    "new-contact",
                    L::NewContact,
                    &PLUS,
                    State::new_contact,
                )),
        )
        .child(col().px(12.).py(8.).child(search))
        .child(scroll(list.children(errors)).grow(1.))
}

fn initials(person: &Contact, p: Palette, size: f32) -> El {
    let name = person.display_name();
    let mut words = name.split_whitespace();
    let head = words.next().and_then(|v| v.chars().next()).into_iter();
    let tail = words.next_back().and_then(|v| v.chars().next());
    let initials: String = head.chain(tail).flat_map(char::to_uppercase).collect();
    row()
        .size(size, size)
        .center()
        .radius(size / 2.)
        .fill(p.selected)
        .child(label(
            initials,
            if size > 32. { HEADING } else { META },
            p.accent,
        ))
}

fn details(s: &State, p: Palette, compact: bool) -> El {
    let mut header = row()
        .h(HEADER_H)
        .px(12.)
        .gap(4.)
        .center_y()
        .border_sides([0., 0., 1., 0.], p.rule);
    if compact && s.contacts.page == ContactPage::Browse {
        header = header.child(icon_button(
            p,
            "contact-back",
            L::Back,
            &CONTACT_BACK,
            |s| {
                s.contacts.selected = None;
                s.contacts.choose_sender = false;
                s.notice.clear();
            },
        ));
    }
    header = header.child(el().grow(1.));
    let person = s.contacts.selected_person();
    let detail = match &s.contacts.page {
        ContactPage::Edit(id) => {
            let title = if id.is_some() {
                L::EditContact
            } else {
                L::NewContact
            };
            let name = form_input(&s.contacts.name, p, "contact-name", L::ContactName.get())
                .disabled(s.busy.is_some())
                .autofocus()
                .on_edit(|s: &mut State| &mut s.contacts.name)
                .on_submit(|_: &mut State, tx| tx.focus("contact-email", true));
            let email = form_input(&s.contacts.email, p, "contact-email", L::Email.get())
                .disabled(s.busy.is_some())
                .on_edit(|s: &mut State| &mut s.contacts.email)
                .on_submit(|s: &mut State, _| s.save_contact());
            col()
                .w_full()
                .max_w(440.)
                .gap(18.)
                .child(label(title.get(), rune::TextStyle::new(22., 650.), p.ink))
                .child(form_row(p, L::ContactName.get(), name))
                .child(form_row(p, L::Email.get(), email))
                .child(form_actions(
                    p,
                    "contact-save",
                    L::Save,
                    State::save_contact,
                ))
        }
        ContactPage::Delete => col()
            .w_full()
            .max_w(440.)
            .gap(12.)
            .child(label(L::DeleteContact.get(), HEADING, p.ink))
            .child(label(person.map_or("", |c| c.email.as_str()), BODY, p.muted).wrap_anywhere())
            .child(form_actions(
                p,
                "contact-confirm-delete",
                L::Delete,
                State::delete_contact,
            )),
        ContactPage::Browse => {
            if let Some(person) = person {
                if person.id.is_some() {
                    header = header
                        .child(icon_button(
                            p,
                            "contact-edit",
                            L::Edit,
                            &PEN,
                            State::edit_contact,
                        ))
                        .child(icon_button(p, "contact-delete", L::Delete, &TRASH, |s| {
                            s.contacts.page = ContactPage::Delete
                        }));
                } else if !person.email.is_empty() {
                    header = header.child(icon_button(
                        p,
                        "contact-save-suggestion",
                        L::SaveContact,
                        &PLUS,
                        State::edit_contact,
                    ));
                }
                contact_card(s, p, person)
            } else {
                col()
                    .w_full()
                    .center()
                    .gap(10.)
                    .child(icon(&PEOPLE, 28.).color(p.muted))
                    .child(label(L::SelectContact.get(), BODY, p.muted))
            }
        }
    };
    let mut panel = col().grow(1.).min_w(0.).h_full();
    if s.contacts.page == ContactPage::Browse {
        panel = panel.child(header);
    }
    panel.child(
        scroll(
            col()
                .w_full()
                .padding(if compact { 16. } else { 24. })
                .items_center()
                .child(detail),
        )
        .grow(1.),
    )
}

fn form_actions(p: Palette, key: &str, action: L, submit: fn(&mut State)) -> El {
    row()
        .w_full()
        .pt(8.)
        .gap(8.)
        .justify_end()
        .child(button(p, "contact-cancel", L::Cancel, false, |s| {
            s.contacts.page = ContactPage::Browse;
            s.notice.clear();
        }))
        .child(button(p, key, action, true, submit))
}

fn contact_card(s: &State, p: Palette, person: &Contact) -> El {
    let mut identity = col().grow(1.).min_w(0.).gap(4.).child(
        label(person.display_name(), HEADING, p.ink)
            .wrap_anywhere()
            .selectable(true),
    );
    if !person.name.is_empty() && !person.email.is_empty() {
        identity = identity.child(
            label(&person.email, BODY, p.muted)
                .wrap_anywhere()
                .selectable(true),
        );
    }
    for phone in &person.phones {
        if phone != person.display_name() {
            identity = identity.child(label(phone, BODY, p.muted).selectable(true).wrap_anywhere());
        }
    }
    let books: Vec<_> = s
        .accounts
        .iter()
        .filter(|a| person.address_books.contains(&a.id))
        .map(|a| a.email.as_str())
        .collect();
    if !books.is_empty() {
        let source = L::SyncedContactFrom
            .get()
            .replace("{accounts}", &books.join(", "));
        identity = identity.child(label(source, META, p.muted).wrap_anywhere());
    }
    let mut card = col().w_full().max_w(520.).gap(18.).child(
        row()
            .gap(12.)
            .center_y()
            .child(initials(person, p, 44.))
            .child(identity),
    );
    if let Some(sender) = s
        .contact_sender()
        .and_then(|id| s.accounts.iter().find(|a| a.id == id))
    {
        let mut account = row()
            .grow(1.)
            .min_w(0.)
            .h(34.)
            .gap(7.)
            .center_y()
            .px(7.)
            .radius(6.)
            .child(dot(account_tint(sender.id), 6.))
            .child(label(&sender.email, NAV, p.ink).min_w(0.).truncate());
        if s.accounts.len() > 1 {
            account = press(
                account
                    .hover(p.hover)
                    .child(icon(&DOWN, 14.).color(p.muted)),
                "contact-select-sender",
                L::From.get(),
                |s| s.contacts.choose_sender = !s.contacts.choose_sender,
            )
            .expanded(s.contacts.choose_sender);
        }
        card = card.child(
            row()
                .gap(6.)
                .center_y()
                .child(label(L::From.get(), META, p.muted))
                .child(account)
                .child(primary_icon_button(
                    p,
                    "contact-compose",
                    L::Compose,
                    &MAIL,
                    State::write_to_contact,
                )),
        );
        if s.contacts.choose_sender {
            let mut list = col()
                .gap(2.)
                .radius(7.)
                .padding(4.)
                .fill(p.card)
                .border(1., p.line);
            for a in &s.accounts {
                let id = a.id;
                list = list.child(press(
                    row()
                        .h(34.)
                        .px(8.)
                        .gap(8.)
                        .center_y()
                        .radius(5.)
                        .hover(p.hover)
                        .child(dot(account_tint(id), 6.))
                        .child(label(&a.email, NAV, p.ink).truncate()),
                    format!("contact-sender-{id}"),
                    &a.email,
                    move |s| {
                        s.contacts.sender = Some(id);
                        s.contacts.choose_sender = false;
                    },
                ));
            }
            card = card.child(list);
        }
    }
    if !s.contacts.recent.is_empty() {
        let mut recent = col()
            .w_full()
            .gap(2.)
            .child(label(L::RecentConversations.get(), CAPTION, p.muted).py(6.));
        for key in &s.contacts.recent {
            let Some(thread) = s.thread_for(key) else {
                continue;
            };
            let Some(member) = thread.members.iter().find(|m| &m.key == key) else {
                continue;
            };
            let mail = member.mail.clone();
            let key = member.key.clone();
            let id = thread.id;
            let name = thread.title();
            let title = if name.is_empty() {
                L::NoSubject.get()
            } else {
                name
            };
            let date = mail
                .timestamp_ms()
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|d| s.calendar.message_date(d));
            let mut line = row()
                .w_full()
                .h(38.)
                .gap(8.)
                .px(8.)
                .center_y()
                .radius(6.)
                .hover(p.hover)
                .child(dot(account_tint(key.account), 6.))
                .child(label(title, NAV, p.ink).grow(1.).min_w(0.).truncate());
            if let Some(date) = date {
                line = line.child(label(date, FIGURE, p.muted));
            }
            recent = recent.child(press(
                line,
                format!("contact-conversation-{id}"),
                title,
                move |s| {
                    s.screen = crate::state::Screen::Mail;
                    s.open_mail_at(key.clone(), mail.clone());
                },
            ));
        }
        card = card.child(recent);
    }
    card
}
