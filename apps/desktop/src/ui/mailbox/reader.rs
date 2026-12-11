use super::*;
use crate::triage::Step;
use mail_engine::screener::Screening;

glyph!(BACK, "M14.5 5.5 8 12l6.5 6.5");
use crate::ui::folders::ARCHIVE as ARCHIVE_BOX;
glyph!(REPLY_ARROW, "M9 5l-6 6 6 6 M3 11h9c5 0 8 3 9 8");
glyph!(
    REPLY_ALL_ARROW,
    "M8 6l-5 5 5 5 M13 6l-5 5 5 5 M8 11h5c4 0 7 3 8 7"
);
glyph!(FORWARD_ARROW, "M15 5l6 6-6 6 M21 11h-9c-5 0-8 3-9 8");
glyph!(OPTIONS, "M4 12h1 M11.5 12h1 M19 12h1");

const MAX_CONTENT_WIDTH: f32 = 828.;
fn content_padding(compact: bool) -> f32 {
    if compact { 18. } else { 28. }
}

pub(super) fn measure_reader(pane: El, compact: bool) -> El {
    pane.on_layout_tx(move |s: &mut State, [_, _, width, _], tx| {
        s.reader.viewport_width =
            (width.min(MAX_CONTENT_WIDTH) - 2. * content_padding(compact)).max(1.);
        s.reader.viewport_scale = tx.scale();
        tx.live_only();
    })
}

pub(super) fn reader(s: &State, p: Palette, compact: bool) -> El {
    let pane = col().key("reader").grow(1.).min_w(0.).h_full().fill(p.bg);
    let mut pane = if compact {
        pane
    } else {
        measure_reader(pane, false)
    };
    if let Some(bar) = triage_bar(s, p, compact) {
        pane = pane.child(bar);
    }
    let Some((item, letter)) = s.selected.as_ref().filter(|_| !s.reader_leaving()) else {
        if s.reader.pending.is_some() && !s.reader_leaving() {
            return pane.children(opening_header(s, p, compact));
        }
        let (glyph, title, hint) = if s.triage.as_ref().is_some_and(|t| t.finished()) {
            (&THREAD_CHECK, L::TriageDone, Some(L::TriageDoneHint))
        } else {
            (&MAIL, L::Select, None)
        };
        return pane.child(
            col()
                .grow(1.)
                .w_full()
                .center()
                .gap(10.)
                .px(24.)
                .child(icon(glyph, 28.).color(p.muted))
                .child(label(title.get(), BODY, p.muted))
                .children(hint.map(|h| label(h.get(), META, p.faint).wrap())),
        );
    };
    let item = s
        .selected_key
        .as_ref()
        .and_then(|k| s.edits.visible(k, item))
        .unwrap_or(item);
    let display_title = s
        .current_thread()
        .filter(|t| !s.shown_name(t).is_empty())
        .map(|t| s.shown_name(t))
        .unwrap_or(&letter.subject);
    let title = if display_title.is_empty() {
        L::NoSubject.get()
    } else {
        display_title
    };
    let mut content = col()
        .key("message-content")
        .w_full()
        .max_w(MAX_CONTENT_WIDTH)
        .px(content_padding(compact))
        .py(20.)
        .gap(14.)
        .child(label(title, TextStyle::new(25., 650.).lh(32.), p.ink).wrap());
    if let Some(thread) = s.current_thread() {
        content = content.child(crate::ui::tags::tag_field(
            s,
            p,
            &mail_engine::tags::TagTarget::Conversation(thread.id),
            "reader",
        ));
    }
    if let Some(panel) = screening_panel(s, p, item) {
        content = content.child(panel);
    }
    if s.current_thread().is_some_and(|t| t.members.len() > 1) {
        content = content.child(thread_header(s, p));
    }
    content = content.child(sender(s, p, item, letter));
    if display_title != letter.subject && !letter.subject.is_empty() {
        content = content.child(
            label(&letter.subject, STRONG, p.muted)
                .wrap()
                .selectable(true),
        );
    }
    content = content.child(message_body(s, letter, p));
    for (index, attachment) in letter.attachments.iter().enumerate() {
        let size = attachment_size(
            s.reader
                .disk_sizes
                .as_ref()
                .and_then(|sizes| sizes.get(index).copied())
                .unwrap_or(attachment.bytes.len()),
        );
        content = content.child(press(
            row()
                .h(38.)
                .gap(8.)
                .px(10.)
                .radius(6.)
                .border(1., p.line)
                .hover(p.hover)
                .center_y()
                .child(icon(&CLIP, 16.).color(p.muted))
                .child(label(&attachment.name, BODY, p.ink).grow(1.).truncate())
                .child(label(size, META, p.muted)),
            format!("attachment-{index}"),
            &attachment.name,
            move |s| s.save_attachment(index),
        ));
    }
    let pane = pane
        .child(toolbar(s, p, compact, item))
        .child(el().w_full().h(1.).fill(p.line))
        .child(
            scroll(
                col()
                    .grow(1.)
                    .min_h(0.)
                    .w_full()
                    .items_center()
                    .child(content),
            )
            .key(crate::ui::html_mail::READER_SCROLL)
            .grow(1.),
        )
        .child(response_bar(s, p, compact));
    if let Some(key) = &s.selected_key {
        crate::ui::context_menu::trigger(pane, key.clone(), item, "reader".into())
    } else {
        pane
    }
}

/// What the list row already knows, laid out where the opened message will show it, so a
/// click answers on the next frame while the body loads.
fn opening_header(s: &State, p: Palette, compact: bool) -> [El; 3] {
    let mut bar = row()
        .key("reader-toolbar")
        .h(HEADER_H)
        .px(if compact { 6. } else { 12. })
        .center_y();
    if compact {
        bar = bar.child(icon_button(p, "back-list", L::Back, &BACK, |s| {
            s.stop_triage();
            s.clear_reader()
        }));
    }
    let mut content = col()
        .key("message-content")
        .w_full()
        .max_w(MAX_CONTENT_WIDTH)
        .px(content_padding(compact))
        .py(20.)
        .gap(14.)
        .role("status")
        .label(L::Working.get());
    if let Some(item) = &s.reader.opening {
        let title = s
            .selected_key
            .as_ref()
            .and_then(|key| s.thread_for(key))
            .map(|t| s.shown_name(t))
            .filter(|name| !name.is_empty())
            .unwrap_or(&item.subject);
        let date = item
            .timestamp_ms()
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|d| s.calendar.message_date(d))
            .unwrap_or_else(|| item.date.clone());
        content = content
            .child(
                label(
                    if title.is_empty() {
                        L::NoSubject.get()
                    } else {
                        title
                    },
                    TextStyle::new(25., 650.).lh(32.),
                    p.ink,
                )
                .wrap(),
            )
            .child(
                row()
                    .gap(6.)
                    .center_y()
                    .child(
                        label(display_name(&item.from), STRONG, p.ink)
                            .truncate()
                            .grow(1.)
                            .min_w(0.),
                    )
                    .child(label(date, META, p.muted).truncate().max_w(94.)),
            );
    }
    [
        bar,
        el().w_full().h(1.).fill(p.line),
        col()
            .grow(1.)
            .min_h(0.)
            .w_full()
            .items_center()
            .child(content),
    ]
}

fn toolbar(s: &State, p: Palette, compact: bool, item: &mail_core::Summary) -> El {
    let mut bar = row()
        .key("reader-toolbar")
        .h(HEADER_H)
        .px(if compact { 6. } else { 12. })
        .gap(2.)
        .center_y();
    if compact {
        bar = bar.child(icon_button(p, "back-list", L::Back, &BACK, |s| {
            s.stop_triage();
            s.clear_reader()
        }));
    }
    if s.reader_folders()
        .any(|f| f.inbox && s.selected_key.as_ref().is_some_and(|k| k.folder == f.id))
    {
        bar = bar.child(icon_button(p, "archive", L::Archive, &ARCHIVE_BOX, |s| {
            s.change(Action::Archive)
        }));
    }
    let starred = item.starred;
    bar = bar.child(
        icon_button(
            p,
            "star-flag",
            if starred { L::Unstar } else { L::Star },
            &STAR,
            move |s| s.change(Action::Star(!starred)),
        )
        .checked(starred)
        .fill(if starred {
            p.selected
        } else {
            Color::TRANSPARENT
        }),
    );
    if let Some(t) = s
        .current_thread()
        .filter(|t| matches!(s.shown_pile(t), Pile::Feed | Pile::PaperTrail))
    {
        bar = bar.child(
            icon_button(
                p,
                "file-inbox",
                L::ToInbox,
                pile_glyph(s.shown_pile(t)),
                |s| s.edit_thread(ThreadEdit::File(Pile::Inbox)),
            )
            .checked(true)
            .fill(p.selected),
        );
    }
    if let Some(t) = s.current_thread() {
        for (pile, key, glyph) in [
            (Pile::ReplyLater, "file-later", &CLOCK),
            (Pile::SetAside, "file-aside", &BOOKMARK),
        ] {
            let active = s.shown_pile(t) == pile;
            let target = if active { Pile::Inbox } else { pile };
            bar = bar.child(
                icon_button(
                    p,
                    key,
                    if active {
                        L::ToInbox
                    } else {
                        pile_name(target)
                    },
                    glyph,
                    move |s| {
                        if s.triage.as_ref().is_some_and(|t| !t.finished()) {
                            s.triage(Step::File(target));
                        } else {
                            s.edit_thread(ThreadEdit::File(target));
                        }
                    },
                )
                .checked(active)
                .fill(if active {
                    p.selected
                } else {
                    Color::TRANSPARENT
                }),
            );
        }
        bar = bar.child(el().grow(1.)).child(icon_button(
            p,
            "organize-thread",
            L::Organize,
            &THREAD,
            State::open_organizer,
        ));
    } else {
        bar = bar.child(el().grow(1.));
    }
    let open = s.more_mail_actions;
    if open {
        let read = item.read;
        let trash = s
            .selected_key
            .as_ref()
            .map_or(L::Trash, |k| s.delete_label(k.account));
        let menu = col()
            .gap(2.)
            .child(menu_item(
                p,
                "read-flag",
                if read { L::MarkUnread } else { L::MarkRead },
                &MAIL,
                move |s| s.change(Action::Read(!read)),
            ))
            .child(menu_item(p, "move", L::Move, &FOLDER, |s| {
                s.screen = Screen::Move
            }))
            .child(menu_item(p, "trash", trash, &TRASH, |s| {
                s.change(Action::Trash)
            }));
        crate::ui::select::float(
            crate::ui::select::popover(
                "more-mail-actions",
                rune::Align::End,
                280.,
                menu,
                p,
                None,
                |s| s.more_mail_actions = false,
            )
            .role("menu")
            .label(L::MoreActions.get())
            .focus_group(),
        );
    }
    bar.child(
        icon_button(p, "more-mail-actions", L::MoreActions, &OPTIONS, |s| {
            s.more_mail_actions = !s.more_mail_actions
        })
        .has_popup(rune::HasPopup::Menu)
        .controls("more-mail-actions-list")
        .expanded(open)
        .fill(if open { p.selected } else { Color::TRANSPARENT }),
    )
}

/// One action of the reader's More menu; choosing it closes the menu.
fn menu_item(
    p: Palette,
    key: &str,
    name: L,
    glyph: &'static rune::Icon,
    act: impl Fn(&mut State) + 'static,
) -> El {
    press(
        row()
            .w_full()
            .min_h(30.)
            .px(10.)
            .gap(9.)
            .center_y()
            .radius(5.)
            .focus_highlight(p.hover)
            .hover(p.hover)
            .child(icon(glyph, 15.).color(p.muted))
            .child(label(name.get(), NAV, p.ink).grow(1.).min_w(0.).wrap()),
        key,
        name.get(),
        move |s| {
            s.more_mail_actions = false;
            act(s);
        },
    )
    .role("menuitem")
}

fn sender(s: &State, p: Palette, item: &mail_core::Summary, letter: &mail_core::Letter) -> El {
    let sender = display_name(&letter.from);
    let date = item
        .timestamp_ms()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|d| s.calendar.message_date(d))
        .unwrap_or_else(|| letter.date.clone());
    let mut identity = col()
        .grow(1.)
        .min_w(0.)
        .gap(3.)
        .child(label(sender, STRONG, p.ink).truncate().help(&letter.from));
    if !letter.to.is_empty() {
        identity = identity.child(
            label(
                format!("{} {}", L::To.get(), display_name(&letter.to)),
                META,
                p.muted,
            )
            .truncate()
            .help(&letter.to),
        );
    }
    let mut header = col().gap(8.).child(
        row()
            .gap(6.)
            .center_y()
            .child(identity)
            .child(
                label(date, META, p.muted)
                    .truncate()
                    .max_w(94.)
                    .help(&letter.date),
            )
            .child(
                icon_button(p, "message-details", L::MessageDetails, &DOWN, |s| {
                    s.message_details = !s.message_details
                })
                .expanded(s.message_details)
                .fill(if s.message_details {
                    p.selected
                } else {
                    Color::TRANSPARENT
                }),
            ),
    );
    if s.message_details {
        let mut details = col()
            .key("message-addresses")
            .gap(5.)
            .padding(10.)
            .radius(6.)
            .fill(p.card);
        for (name, value) in [
            (L::From, &letter.from),
            (L::To, &letter.to),
            (L::Cc, &letter.cc),
            (L::ReplyAddress, &letter.reply_to),
            (L::SentOn, &letter.date),
        ] {
            if !value.is_empty() {
                details = details.child(
                    row()
                        .gap(8.)
                        .child(label(name.get(), META, p.muted).w(66.))
                        .child(
                            label(value, META, p.ink)
                                .grow(1.)
                                .min_w(0.)
                                .wrap_anywhere()
                                .selectable(true),
                        ),
                );
            }
        }
        // The sender preference remains available after all hosted images have loaded.
        if !s
            .reader
            .document
            .as_ref()
            .is_some_and(|d| d.showing_permission(s))
        {
            details = details.children(crate::ui::html_mail::sender_permission(s, p));
        }
        header = header.child(details);
    }
    header
}

fn display_name(addresses: &str) -> &str {
    if addresses.matches('<').count() == 1
        && addresses.ends_with('>')
        && let Some((name, address)) = addresses.rsplit_once('<')
    {
        let name = name.trim().trim_matches('"');
        if !name.is_empty() {
            return name;
        }
        return address.trim_end_matches('>');
    }
    addresses
}

fn attachment_size(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024. * 1024.))
    } else if bytes >= 1024 {
        format!("{} KiB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} B")
    }
}

pub(in crate::ui) fn reply_action(mode: ReplyMode) -> (&'static str, L, &'static rune::Icon) {
    match mode {
        ReplyMode::Reply => ("reply", L::Reply, &REPLY_ARROW),
        ReplyMode::All => ("reply-all", L::ReplyAll, &REPLY_ALL_ARROW),
        ReplyMode::Forward => ("forward", L::Forward, &FORWARD_ARROW),
    }
}
fn response_bar(s: &State, p: Palette, compact: bool) -> El {
    let mut actions = row()
        .key("response-actions")
        .w_full()
        .max_w(828.)
        .h(48.)
        .px(if compact { 12. } else { 22. })
        .gap(4.)
        .center_y();
    for (index, mode) in s.reply_modes().into_iter().enumerate() {
        let (key, label, glyph) = reply_action(mode);
        let respond = move |s: &mut State| {
            if let Some(key) = s.selected_key.clone() {
                s.respond_to(key, mode);
            }
        };
        let button = if index == 0 {
            let shortcut = if cfg!(target_os = "macos") {
                "⌘R"
            } else {
                "Ctrl+R"
            };
            primary_icon_button(p, key, label, glyph, respond)
                .help(format!("{} ({shortcut})", label.get()))
        } else {
            icon_button(p, key, label, glyph, respond)
        };
        actions = actions.child(button);
    }
    col()
        .w_full()
        .items_center()
        .child(el().w_full().h(1.).fill(p.line))
        .child(actions)
}

/// Screener choices for a conversation awaiting a decision or screened out.
fn screening_panel(s: &State, p: Palette, item: &mail_core::Summary) -> Option<El> {
    let thread = s.current_thread()?;
    let prompt = match s.shown_pile(thread) {
        Pile::Screener => L::ScreenPrompt,
        Pile::ScreenedOut => L::ScreenedOutPrompt,
        _ => return None,
    };
    let from = crate::screening::origin(thread)
        .unwrap_or(&item.from)
        .to_owned();
    let mut choices = row().w_full().flex_wrap().gap(6.);
    for (screening, key, name) in [
        (Screening::Inbox, "screen-inbox", L::Inbox),
        (Screening::Feed, "screen-feed", L::Feed),
        (Screening::PaperTrail, "screen-paper", L::PaperTrail),
        (Screening::Out, "screen-out", L::ScreenOut),
    ] {
        if s.shown_pile(thread) == Pile::ScreenedOut && screening == Screening::Out {
            continue;
        }
        let from = from.clone();
        choices = choices.child(button(
            p,
            key,
            name,
            screening == Screening::Inbox,
            move |s| s.route_sender(from.clone(), screening),
        ));
    }
    Some(
        col()
            .key("screening-panel")
            .w_full()
            .gap(10.)
            .padding(14.)
            .radius(9.)
            .fill(p.card)
            .border(1., p.line)
            .child(
                row()
                    .gap(10.)
                    .center_y()
                    .child(icon(pile_glyph(s.shown_pile(thread)), 16.).color(p.accent))
                    .child(label(prompt.get(), NAV, p.ink).wrap().grow(1.).shrink()),
            )
            .child(
                label(
                    mail_engine::screener::sender_address(&from).unwrap_or(from),
                    META,
                    p.muted,
                )
                .truncate(),
            )
            .child(choices),
    )
}

glyph!(SKIP, "M4 5l10 7-10 7z M18 5v14");

/// Power through new: position, filing shortcuts and the step controls in one quiet row.
fn triage_bar(s: &State, p: Palette, compact: bool) -> Option<El> {
    let triage = s.triage.as_ref()?;
    let total = triage.queue.len();
    let progress = if triage.finished() {
        L::TriageDone.get().to_owned()
    } else {
        let count = format!("{} {} {total}", triage.position + 1, L::TriageOf.get());
        if compact {
            count
        } else {
            format!("{} · {count}", L::PowerThrough.get())
        }
    };
    let mut bar = row()
        .key("triage-bar")
        .w_full()
        .h(HEADER_H)
        .px(if compact { 8. } else { 14. })
        .gap(4.)
        .center_y()
        .fill(p.card)
        .border_sides([0., 0., 1., 0.], p.line)
        .child(
            icon(&super::BOLT, 16.)
                .color(p.accent)
                .help(L::PowerThrough.get()),
        )
        .child(
            label(progress, NAV_ON, p.ink)
                .grow(1.)
                .min_w(0.)
                .truncate()
                .ml(6.),
        );
    if !triage.finished() {
        let hinted =
            |control: El, name: L, key: &str| control.help(format!("{} ({key})", name.get()));
        bar = bar
            .child(hinted(
                icon_button(p, "triage-skip", L::TriageSkip, &SKIP, |s| {
                    s.triage(Step::Skip)
                }),
                L::TriageSkip,
                "S",
            ))
            .child(hinted(
                primary_icon_button(p, "triage-next", L::TriageNext, &ARROW, |s| {
                    s.triage(Step::Next)
                }),
                L::TriageNext,
                "J",
            ));
    }
    Some(
        bar.child(
            icon_button(p, "triage-stop", L::TriageStop, &CLOSE, State::stop_triage)
                .help(format!("{} (Esc)", L::TriageStop.get())),
        ),
    )
}
