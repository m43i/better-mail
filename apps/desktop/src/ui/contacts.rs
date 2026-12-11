use super::{
    components::*,
    select::{Choice, Select},
};
use crate::{
    contacts::{CardList, CardText, ContactPage},
    i18n::Label as L,
    state::State,
};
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
        if !email.is_empty() && person.display_name() != email {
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
                s.open_select = None;
                s.notice.clear();
            },
        ));
    }
    header = header.child(el().grow(1.));
    let person = s.contacts.selected_person();
    let detail = match &s.contacts.page {
        ContactPage::Edit(id) => editor(s, p, *id),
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
    let pad = if compact { 16. } else { 24. };
    panel = panel.child(scroll(col().w_full().padding(pad).items_center().child(detail)).grow(1.));
    // A card's form is long, so saving stays in view below it.
    if let ContactPage::Edit(_) = s.contacts.page {
        panel = panel.child(
            col()
                .w_full()
                .px(pad)
                .pb(12.)
                .items_center()
                .border_sides([1., 0., 0., 0.], p.rule)
                .child(form_actions(p, "contact-save", L::Save, State::save_contact).max_w(480.)),
        );
    }
    panel
}

fn editor(s: &State, p: Palette, id: Option<mail_core::Uuid>) -> El {
    let form = &s.contacts.form;
    let busy = s.busy.is_some();
    let field = |edit: &rune::TextEdit, text: CardText, key: &str, name: L| {
        form_input(edit, p, key, name.get())
            .disabled(busy)
            .on_edit(move |s: &mut State| s.contacts.form.text_mut(text))
    };
    let input = |edit: &rune::TextEdit, text: CardText, key: &str, name: L| {
        form_row(p, name.get(), field(edit, text, key, name))
    };
    let title = if id.is_some() {
        L::EditContact
    } else {
        L::NewContact
    };
    let mut birthday = form_input(
        &form.birthday,
        p,
        "contact-birthday",
        L::ContactBirthdayHint.get(),
    )
    .disabled(busy)
    .on_edit(|s: &mut State| s.contacts.form.text_mut(CardText::Birthday));
    birthday = form_row(p, L::ContactBirthday.get(), birthday.max_w(200.));
    let mut page = col()
        .w_full()
        .max_w(480.)
        .gap(18.)
        .child(label(title.get(), rune::TextStyle::new(22., 650.), p.ink))
        .child(form_row(
            p,
            L::ContactName.get(),
            field(&form.name, CardText::Name, "contact-name", L::ContactName).autofocus(),
        ))
        .child(input(
            &form.nickname,
            CardText::Nickname,
            "contact-nickname",
            L::ContactNickname,
        ))
        .child(
            row()
                .w_full()
                .gap(12.)
                .child(
                    input(
                        &form.organization,
                        CardText::Organization,
                        "contact-organization",
                        L::ContactOrganization,
                    )
                    .w(0.)
                    .grow(1.),
                )
                .child(
                    input(
                        &form.title,
                        CardText::Title,
                        "contact-title",
                        L::ContactJobTitle,
                    )
                    .w(0.)
                    .grow(1.),
                ),
        );
    for list in CardList::ALL {
        page = page.child(entries(s, p, list));
    }
    page.child(birthday).child(form_row(
        p,
        L::ContactNote.get(),
        multiline(&form.note, p, "contact-note", L::ContactNote.get())
            .disabled(busy)
            .on_edit(|s: &mut State| s.contacts.form.text_mut(CardText::Note)),
    ))
}

/// A text field that takes several lines, such as a note or a postal address.
fn multiline(edit: &rune::TextEdit, p: Palette, key: &str, name: &str) -> El {
    rune::text_input(edit, BODY.lh(20.))
        .key(key)
        .label(name)
        .min_h(64.)
        .max_h(144.)
        .w_full()
        .min_w(0.)
        .px(12.)
        .py(9.)
        .radius(7.)
        .fill(p.bg)
        .border(1., p.line)
        .color(p.ink)
        .caret(p.ink, p.selected)
        .focus_ring(2., 1., p.accent)
        .wrap_anywhere()
}

fn list_id(list: CardList) -> &'static str {
    match list {
        CardList::Email => "email",
        CardList::Phone => "phone",
        CardList::Address => "address",
        CardList::Website => "website",
    }
}

/// An entry label in the app language, or the address book's own word.
fn entry_label(label: &str) -> &str {
    match label {
        "home" => L::EntryHome.get(),
        "work" => L::EntryWork.get(),
        "mobile" => L::EntryMobile.get(),
        "other" => L::EntryOther.get(),
        _ => label,
    }
}

/// One list of the contact form: each entry with its label and a way to remove it, then a way
/// to add one.
fn entries(s: &State, p: Palette, list: CardList) -> El {
    let (name, add) = match list {
        CardList::Email => (L::ContactEmails, L::AddContactEmail),
        CardList::Phone => (L::ContactPhones, L::AddContactPhone),
        CardList::Address => (L::ContactAddresses, L::AddContactAddress),
        CardList::Website => (L::ContactWebsites, L::AddContactWebsite),
    };
    let id = list_id(list);
    let busy = s.busy.is_some();
    let mut section = col()
        .w_full()
        .min_w(0.)
        .gap(6.)
        .child(label(name.get(), META, p.muted));
    for (index, entry) in s.contacts.form.entries(list).iter().enumerate() {
        let key = format!("contact-{id}-{index}");
        let text = CardText::Entry(list, index);
        let value = if list == CardList::Address {
            multiline(&entry.value, p, &key, name.get())
        } else {
            form_input(&entry.value, p, &key, name.get())
        }
        .disabled(busy)
        .on_edit(move |s: &mut State| s.contacts.form.text_mut(text));
        let mut line = row().w_full().gap(8.);
        if list != CardList::Address {
            line = line.center_y();
        }
        section = section.child(
            line.child(entry_choice(s, p, list, index, &entry.label))
                .child(value.grow(1.))
                .child(icon_button(
                    p,
                    &format!("{key}-remove"),
                    L::RemoveContactEntry,
                    &CLOSE,
                    move |s| s.remove_card_entry(list, index),
                )),
        );
    }
    section.child(
        row()
            .key(format!("contact-add-{id}"))
            .label(add.get())
            .role("button")
            .focusable(true)
            .cursor(rune::Cursor::Pointer)
            .disabled(busy)
            .self_start()
            .h(30.)
            .px(8.)
            .gap(6.)
            .center_y()
            .radius(6.)
            .hover(p.hover)
            .child(icon(&PLUS, 14.).color(p.accent))
            .child(label(add.get(), NAV, p.accent))
            .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                let index = s.add_card_entry(list);
                tx.focus(format!("contact-{id}-{index}"), true);
            }),
    )
}

/// The label of one entry, chosen from the list's labels; a label of the address book's own
/// stays among them.
fn entry_choice(s: &State, p: Palette, list: CardList, index: usize, current: &str) -> El {
    let key = format!("contact-{}-{index}-label", list_id(list));
    let set = move |label: String| {
        move |s: &mut State| {
            if let Some(entry) = s.contacts.form.entries_mut(list).get_mut(index) {
                entry.label.clone_from(&label);
            }
        }
    };
    let mut labels: Vec<&str> = list.labels().to_vec();
    if !current.is_empty() && !labels.contains(&current) {
        labels.insert(0, current);
    }
    let mut choices: Vec<Choice> = labels
        .into_iter()
        .map(|label| {
            Choice::new(
                format!("{key}-{label}"),
                entry_label(label),
                label == current,
                set(label.to_owned()),
            )
        })
        .collect();
    choices.push(Choice::new(
        format!("{key}-none"),
        L::EntryUnlabelled.get(),
        current.is_empty(),
        set(String::new()),
    ));
    let shown = if current.is_empty() {
        L::ContactEntryKind.get()
    } else {
        entry_label(current)
    };
    Select::new(key, L::ContactEntryKind.get())
        .trigger(
            row()
                .w(112.)
                .h(38.)
                .px(10.)
                .gap(4.)
                .center_y()
                .radius(7.)
                .border(1., p.line)
                .hover(p.hover)
                .child(
                    label(shown, NAV, if current.is_empty() { p.muted } else { p.ink })
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                )
                .child(icon(&DOWN, 14.).color(p.muted)),
        )
        .choices(choices)
        .view(s, p)
}

/// What the contact's card says besides their name and work, one labelled line each.
fn card_details(p: Palette, person: &Contact) -> Option<El> {
    let card = &person.card;
    let mut lines: Vec<(String, El)> = vec![];
    let text = |value: &str| label(value, BODY, p.ink).wrap_anywhere().selectable(true);
    let named = |name: L, label: &str| {
        if label.is_empty() {
            name.get().to_owned()
        } else {
            format!("{} · {}", name.get(), entry_label(label))
        }
    };
    if !card.nickname.is_empty() {
        lines.push((L::ContactNickname.get().into(), text(&card.nickname)));
    }
    for (name, list) in [
        (L::ContactEmail, &card.emails),
        (L::ContactPhone, &card.phones),
        (L::ContactAddress, &card.addresses),
    ] {
        // The primary address already shows under the name.
        for field in list.iter().filter(|f| {
            !f.value.eq_ignore_ascii_case(&person.email) && f.value != person.display_name()
        }) {
            lines.push((named(name, &field.label), text(&field.value)));
        }
    }
    for (index, field) in card.urls.iter().enumerate() {
        let value = &field.value;
        // A bare host such as `example.org` or `example.org:8443/team` opens over https; a
        // value with another scheme, such as `mailto:`, `sms:` or `ftp://`, doesn't open as a
        // web page.
        let bare = url::Url::parse(value).is_err()
            || value.split_once(':').is_some_and(|(host, rest)| {
                host.contains('.') && rest.starts_with(|c: char| c.is_ascii_digit())
            });
        let link = if bare {
            mail_core::parse_web_address(&format!("https://{value}"))
        } else {
            mail_core::parse_web_address(value)
        };
        let shown = match link {
            Some(url) => label(value, BODY, p.accent)
                .wrap_anywhere()
                .key(format!("contact-website-{index}"))
                .label(value)
                .role("link")
                .focusable(true)
                .cursor(rune::Cursor::Pointer)
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    super::link_prompt::request(s, url.as_str(), tx);
                }),
            None => text(value),
        };
        lines.push((named(L::ContactWebsite, &field.label), shown));
    }
    if !card.birthday.is_empty() {
        lines.push((
            L::ContactBirthday.get().into(),
            text(&birthday(&card.birthday)),
        ));
    }
    if !card.note.is_empty() {
        lines.push((L::ContactNote.get().into(), text(&card.note)));
    }
    if lines.is_empty() {
        return None;
    }
    Some(
        col()
            .key("contact-details")
            .w_full()
            .gap(10.)
            .children(lines.into_iter().map(|(name, value)| {
                row()
                    .w_full()
                    .gap(12.)
                    .child(label(name, META, p.muted).w(132.).wrap().pt(2.))
                    .child(value.grow(1.).min_w(0.))
            })),
    )
}

/// A birthday in the app language: `1990-04-12` reads as a date, `--04-12` as a day of the
/// year; anything else as the address book gave it.
fn birthday(text: &str) -> String {
    let locale = crate::i18n::calendar_locale();
    let parse = |date: &str| chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok();
    match text.strip_prefix("--") {
        Some(day) => {
            parse(&format!("2000-{day}")).map(|d| d.format_localized("%-d %B", locale).to_string())
        }
        None => parse(text).map(|d| d.format_localized("%-d %B %Y", locale).to_string()),
    }
    .unwrap_or_else(|| text.to_owned())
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
    // The primary address or phone shows under the name with its label, or just its label
    // when it is the heading.
    let heading = person.display_name();
    let card = &person.card;
    let primary = match card
        .emails
        .iter()
        .find(|e| e.value.eq_ignore_ascii_case(&person.email))
    {
        _ if person.email.is_empty() => card.phones.first().filter(|f| f.value == heading),
        Some(field) => Some(field),
        None => None,
    };
    let (value, kind) = primary.map_or((person.email.as_str(), ""), |f| {
        (f.value.as_str(), entry_label(&f.label))
    });
    let shown = match (value == heading, kind.is_empty()) {
        _ if value.is_empty() => String::new(),
        (true, _) => kind.to_owned(),
        (false, true) => value.to_owned(),
        (false, false) => format!("{value} · {kind}"),
    };
    if !shown.is_empty() {
        identity = identity.child(label(shown, BODY, p.muted).wrap_anywhere().selectable(true));
    }
    // The organization shows here unless it is the heading.
    let work = [card.title.as_str(), card.organization.as_str()]
        .into_iter()
        .filter(|t| !t.is_empty() && *t != heading)
        .collect::<Vec<_>>()
        .join(" · ");
    if !work.is_empty() {
        identity = identity.child(label(work, BODY, p.muted).wrap().selectable(true));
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
    if let Some(details) = card_details(p, person) {
        card = card.child(details);
    }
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
            account = Select::new("contact-select-sender", L::From.get())
                .trigger(
                    account
                        .hover(p.hover)
                        .child(icon(&DOWN, 14.).color(p.muted)),
                )
                .choices(s.accounts.iter().map(|a| {
                    let id = a.id;
                    Choice::new(
                        format!("contact-sender-{id}"),
                        &a.email,
                        sender.id == id,
                        move |s| s.contacts.sender = Some(id),
                    )
                    .swatch(account_tint(id))
                }))
                .view(s, p);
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
