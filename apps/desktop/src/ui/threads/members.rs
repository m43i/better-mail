use super::*;

fn message_date(s: &State, member: &Member) -> String {
    member
        .mail
        .timestamp_ms()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map_or_else(
            || member.mail.date.clone(),
            |date| s.calendar.message_date(date),
        )
}

pub fn thread_header(s: &State, p: Palette) -> El {
    let Some(t) = s.current_thread().filter(|t| t.members.len() > 1) else {
        return el();
    };
    let visible: Vec<_> = t
        .members
        .iter()
        .filter(|m| !s.edits.removing(&m.key))
        .collect();
    if visible.len() < 2 {
        return el();
    }
    let id = t.id;
    let open = s.expanded_thread == Some(id);
    let mut people = Vec::new();
    for member in &visible {
        let name = sender(&member.mail.from);
        if !name.is_empty() && !people.contains(&name) {
            people.push(name);
            if people.len() == 3 {
                break;
            }
        }
    }
    let count = format!("{} {}", visible.len(), L::Messages.get());
    let summary = people.join(", ");
    let disclosure_label = format!("{} · {count} · {summary}", L::Conversation.get());
    let disclosure = row()
        .w_full()
        .h(32.)
        .center_y()
        .gap(8.)
        .px(6.)
        .radius(5.)
        .hover(p.hover)
        .child(icon(&THREAD, 15.).color(p.muted))
        .child(label(&count, META, p.ink))
        .child(label(summary, META, p.muted).grow(1.).min_w(0.).truncate())
        .child(icon(if open { &DOWN } else { &ARROW }, 13.).color(p.muted));
    // The conversation's letters float below it as a list to pick from.
    if open {
        let cross_account = t
            .members
            .iter()
            .any(|m| m.key.account != t.members[0].key.account);
        let mut members = col().w_full().gap(2.);
        for member in &visible {
            members = members.child(member_row(s, p, t, member, cross_account));
        }
        crate::ui::select::float(
            crate::ui::select::popover(
                "thread-members",
                rune::Align::Start,
                380.,
                members,
                p,
                visible
                    .iter()
                    .find(|m| is_open(s, m))
                    .map(|m| member_key(&m.key)),
                |s| s.expanded_thread = None,
            )
            .role("listbox")
            .label(L::Conversation.get())
            .focus_group(),
        );
    }
    press(disclosure, "thread-members", &disclosure_label, move |s| {
        s.expanded_thread = (!open).then_some(id)
    })
    .has_popup(rune::HasPopup::Listbox)
    .controls("thread-members-list")
    .expanded(open)
}

/// Whether `member` is the letter open in the reader: the same row, or the same letter in
/// another folder of the account, as the conversation keeps one row per letter.
fn is_open(s: &State, member: &Member) -> bool {
    let key = &member.key;
    let mail = s.edits.visible(key, &member.mail).unwrap_or(&member.mail);
    s.selected_key.as_ref().is_some_and(|selected| {
        selected == key
            || (selected.account == key.account
                && mail.internet_id.is_some()
                && s.selected
                    .as_ref()
                    .is_some_and(|(m, _)| m.internet_id == mail.internet_id))
    })
}

fn member_key(key: &mail_engine::threads::MessageKey) -> String {
    format!("member-{}-{}-{}", key.account, key.folder, key.id)
}

fn member_row(
    s: &State,
    p: Palette,
    thread: &Conversation,
    member: &Member,
    cross_account: bool,
) -> El {
    let key = member.key.clone();
    let mail = s.edits.visible(&key, &member.mail).unwrap_or(&member.mail);
    let active = is_open(s, member);
    let date = message_date(s, member);
    let mut detail = Vec::new();
    if mail.subject != s.shown_title(thread) {
        detail.push(subject(&mail.subject));
    }
    if cross_account && let Some(account) = account_name(s, key.account) {
        detail.push(account);
    }
    let mine = mail_engine::contacts::Contact::from_sender(key.account, &mail.from).is_some_and(
        |sender| {
            s.accounts
                .iter()
                .any(|a| a.email.eq_ignore_ascii_case(&sender.email))
        },
    );
    let from = sender(&mail.from);
    let description = format!(
        "{from} · {} · {} · {date}",
        subject(&mail.subject),
        account_name(s, key.account).unwrap_or_default()
    );
    let mut content = col().grow(1.).min_w(0.).child(
        row()
            .w_full()
            .center_y()
            .gap(8.)
            .child(
                label(
                    from,
                    TextStyle::new(13., if mail.read { 500. } else { 650. }),
                    p.ink,
                )
                .grow(1.)
                .min_w(0.)
                .truncate(),
            )
            .child(label(date, META, p.muted).truncate()),
    );
    if !detail.is_empty() {
        content = content.child(label(detail.join(" · "), META, p.muted).truncate());
    }
    let line = row()
        .w_full()
        .min_h(34.)
        .center_y()
        .gap(8.)
        .px(8.)
        .py(4.)
        .radius(5.)
        .fill(if active {
            p.selected
        } else if mine {
            p.own_message
        } else {
            Color::TRANSPARENT
        })
        .hover(p.hover)
        .child(el().size(3., 16.).radius(2.).fill(if active {
            p.accent
        } else {
            Color::TRANSPARENT
        }))
        .child(content);
    let message = mail.clone();
    press(line, member_key(&key), &description, move |s| {
        s.expanded_thread = None;
        if !active {
            s.open_mail_at(key.clone(), message.clone());
        }
    })
    .role("option")
    .focus_selected(active)
    .focus_fill(p.hover)
    .help(description)
}
