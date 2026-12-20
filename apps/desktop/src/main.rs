mod calendar;
mod collections;
mod comeback;
mod contacts;
mod drafts;
mod filing_rules;
mod focus;
mod forms;
mod i18n;
mod inbox;
mod mail_edits;
mod mail_links;
mod mail_reader;
mod notifications;
mod organize;
mod reminders;
mod scenes;
mod screening;
mod search;
mod selection;
mod settings;
mod setup;
mod setup_bridge;
mod state;
mod tags;
mod themes;
mod tray;
mod triage;
mod ui;
mod universal;
use rune::{App, AppSpec};
use state::State;
fn main() {
    rune::url_schemes(["mailto"]);
    rune::set_app_id(tray::APP_ID);
    #[cfg(target_os = "windows")]
    rune::set_app_icon_resource(1);
    #[cfg(not(target_os = "windows"))]
    let _ = rune::set_app_icon(
        include_bytes!("../../../packaging/icons/better-mail-256.png").as_slice(),
    );
    let app = App::new(AppSpec {
        on_key: Some(shortcut),
        poll: Some(|s, now, tx| {
            let opened = s.open_pending_mail_link();
            let delivery = s.poll_delivery(now, tx);
            let banner = s.poll_banner(tx);
            let (sprung, wait) = s.poll_spring_load(now);
            if let Some(wait) = wait {
                tx.wake_after(std::time::Duration::from_secs_f64(wait));
            }
            s.poll_bridge(now, tx) || delivery || sprung || opened || banner
        }),
        setup: Some(|s: &mut State, waker| {
            s.marks = Some(ui::ProviderMarks::new(waker));
            match themes::Appearance::load() {
                Ok(appearance) => s.appearance = appearance,
                Err(error) => s.notice = error.to_string(),
            }
        }),
        scenes: &[
            ("manual-setup", |s| s.login.manual_open = true),
            ("mailbox", scenes::mailbox),
            ("focus", scenes::focus),
            ("focus-empty", |s| {
                scenes::mailbox(s);
                s.inbox_view = focus::InboxView::Focus;
                s.clear_reader();
                s.book = Default::default();
            }),
            ("mail-notification", notifications::scene),
            ("mailbox-letters", |s| {
                scenes::mailbox(s);
                s.expanded_thread = s.current_thread().map(|t| t.id);
            }),
            ("mailbox-more-actions", |s| {
                scenes::mailbox(s);
                s.more_mail_actions = true;
            }),
            ("html-mail", scenes::html_mail),
            ("rounded-mail", scenes::rounded_mail),
            ("themed-mail", scenes::themed_mail),
            ("mailbox-syncing", scenes::syncing),
            ("mailbox-check-failed", |s| {
                scenes::mailbox(s);
                let second = s.accounts[1].id;
                if let Some(group) = s.sections.get_mut(&second) {
                    group.warning = "The server did not answer. Check your connection.".into();
                }
            }),
            ("mailbox-catch-up", |s| {
                scenes::mailbox(s);
                s.history_status =
                    mail_reader::HistoryStatus::Importing(mail_engine::history::HistoryProgress {
                        saved: 1250,
                        pending: 3750,
                        folders_checked: 8,
                        folders: 8,
                    });
            }),
            ("settings", |s| scenes::settings(s, settings::Tab::General)),
            ("settings-select", |s| {
                scenes::settings(s, settings::Tab::General);
                s.open_select = Some("settings-sync-interval".into());
            }),
            ("settings-reading", |s| {
                scenes::settings(s, settings::Tab::Mail)
            }),
            ("settings-composing", |s| {
                scenes::settings(s, settings::Tab::Composing)
            }),
            ("settings-notifications", |s| {
                scenes::settings(s, settings::Tab::Sync)
            }),
            ("settings-privacy", |s| {
                scenes::settings(s, settings::Tab::Privacy)
            }),
            ("settings-accounts", |s| {
                scenes::settings(s, settings::Tab::Accounts)
            }),
            ("settings-info", |s| {
                scenes::settings(s, settings::Tab::Info)
            }),
            ("settings-licenses", |s| {
                scenes::settings(s, settings::Tab::Info);
                s.settings.show_licenses = true;
            }),
            ("signatures", |s| {
                scenes::settings(s, settings::Tab::Signatures)
            }),
            ("appearance", |s| {
                scenes::settings(s, settings::Tab::Appearance)
            }),
            ("universal-search", |s| {
                scenes::contacts(s);
                scenes::calendar(s);
                s.screen = state::Screen::Mail;
                s.search = rune::TextEdit::new("Studio");
                s.begin_search();
            }),
            ("mail-filters", |s| {
                scenes::mailbox(s);
                s.clear_reader();
                s.toggle_filters();
            }),
            ("filing-rules", filing_rules::scene),
            ("filing-rule-editor", |s| {
                filing_rules::scene(s);
                if let Some(rule) = s.rules.items.first().cloned() {
                    s.edit_rule(rule);
                }
            }),
            ("contacts", scenes::contacts),
            ("contact-editor", |s| {
                scenes::contacts(s);
                s.edit_contact();
            }),
            ("appointment-editor", |s| {
                scenes::calendar(s);
                s.calendar.editor = Some(calendar::EventForm::new(s.calendar.date));
            }),
            ("contact-editor", |s| {
                scenes::contacts(s);
                s.edit_contact();
            }),
            ("organizer", |s| {
                scenes::mailbox(s);
                s.open_organizer();
            }),
            ("screener", scenes::screener),
            ("mail-selection", scenes::mail_selection),
            ("mail-drag", scenes::mail_drag),
            ("power-through", scenes::power_through),
            ("focus-returns", scenes::focus_returns),
            ("return-menu", scenes::return_menu),
            ("order-mail", scenes::order_mail),
            ("day-overview", calendar::overview::scene),
            ("settings-screener", |s| {
                scenes::settings(s, settings::Tab::Mail);
                s.screening.accounts.insert(s.accounts[0].id);
            }),
            ("reminders", reminders::scene),
            ("reminder-editor", |s| {
                reminders::scene(s);
                s.edit_reminder(s.reminders.book.items[0].id);
            }),
            ("calendar", scenes::calendar),
            ("calendar-reminders", |s| {
                reminders::scene(s);
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
            }),
            ("calendar-guests", |s| {
                use mail_core::calendar::Guest;
                scenes::calendar(s);
                if let Some((source, mut event)) =
                    s.calendar.events.iter().find(|(_, e)| e.id == "1").cloned()
                {
                    event.scheduling.organizer = Some("studio@example.org".into());
                    event.scheduling.alert = Some(15);
                    event.scheduling.guests = vec![
                        Guest::new("mira@example.org".into(), "Mira Novak".into(), "accepted"),
                        Guest::new("lee@example.org".into(), "Lee Chen".into(), "tentative"),
                        Guest::new("sam@example.org".into(), String::new(), "needsAction"),
                    ];
                    s.calendar.detail = Some((source, event));
                }
            }),
            ("calendar-inbox", calendar::invites::scene),
            ("calendar-week", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
            }),
            ("calendar-year", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Year;
            }),
            ("calendar-day", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Day;
            }),
            ("calendar-navigator", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
                s.calendar.show_sidebar = true;
            }),
            ("calendar-event", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
                let event = s.calendar.events.iter().find(|(_, e)| e.id == "1").cloned();
                if let Some((source, event)) = event {
                    s.tags.picker =
                        Some(mail_engine::tags::TagTarget::appointment(source, &event.id));
                    s.calendar.detail = Some((source, event));
                }
            }),
            ("calendar-new-event", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
                let day = s.calendar.date;
                s.calendar.editor = Some(calendar::EventForm::slot(day, 16 * 60, 17 * 60 + 30));
            }),
            ("calendar-destination", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
                let mut form = calendar::EventForm::slot(s.calendar.date, 16 * 60, 17 * 60 + 30);
                form.source = Some(s.accounts[1].id);
                form.calendar = Some("travel".into());
                s.open_select = Some("event-destination".into());
                s.calendar.editor = Some(form);
            }),
            ("calendar-drag", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
                let held = s.calendar.events.iter().find(|(_, e)| e.id == "1").cloned();
                if let Some((source, original)) = held {
                    s.calendar.gesture = Some(calendar::gesture::Gesture::Adjust {
                        source,
                        original: Box::new(original),
                        edge: calendar::gesture::Edge::Move,
                        days: 1,
                        minutes: 90,
                        bounds: (-1440, 1440),
                    });
                }
            }),
            ("calendar-narrow-month", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Month;
            }),
            ("tag-editor", |s| {
                scenes::calendar(s);
                s.calendar.period = calendar::Period::Week;
                s.new_tag(None, "calendar-new-tag");
            }),
            ("mail-tags", scenes::mail_tags),
            ("icloud", scenes::icloud),
            ("exchange-server", |s| s.screen = state::Screen::Ews),
            ("compose", scenes::compose),
            ("compose-close", |s| {
                scenes::compose(s);
                s.composer.confirm_close = true;
            }),
            ("compose-rich", scenes::compose_rich),
            ("compose-maximized", scenes::maximized),
            ("compose-minimized", scenes::minimized),
            ("servers", scenes::servers),
        ],
        ..AppSpec::new("Better Mail", (1180., 760.), State::default, ui::view)
    });
    if rune::is_headless() {
        return app.run();
    }
    if !rune::single_instance(tray::APP_ID) {
        return;
    }
    let app = app
        .keep_running()
        .release_gpu_when_closed()
        .on_open_args(|s, launch, _| {
            if let Some(handle) = &s.handle {
                handle.open();
            }
            s.receive_mail_links(launch.args);
        })
        .on_open_url(|s, url, _| {
            if let Some(handle) = &s.handle {
                handle.open();
            }
            s.receive_mail_link(url);
        })
        .on_focus(State::notification_focus)
        .on_close(tray::window_closed)
        .on_quit(|s, _| s.flush_draft());
    let handle = app.handle();
    notifications::install(handle.clone());
    let windows = handle.clone();
    let app = app.on_window(move |window| {
        let window = window.clone();
        windows.update(move |s, _| s.attach_notification_window(window));
    });
    let refresh = handle.clone();
    std::thread::spawn(move || {
        let mut was_visible = true;
        let mut last_minute = chrono::Utc::now().timestamp() / 60;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let visible = refresh.is_visible();
            let reopened = visible && !was_visible;
            was_visible = visible;
            let desktop = visible.then(themes::Appearance::desktop_theme).flatten();
            let minute = chrono::Utc::now().timestamp() / 60;
            let minute_changed = minute != last_minute;
            last_minute = minute;
            refresh.update_if(move |s, _| {
                let theme_changed = s.appearance.apply_desktop_theme(desktop);
                if minute_changed {
                    s.check_alerts();
                    s.return_due();
                }
                let save_failed = s.autosave();
                let sync = s.auto_sync_due(std::time::Instant::now());
                if reopened
                    && !s.accounts.is_empty()
                    && let Some(handle) = s.handle.clone()
                {
                    s.downloads.catch_up(handle);
                }
                if sync || reopened {
                    s.check_mail(!visible || reopened);
                    // The Mail page shows today's appointments.
                    if visible
                        && matches!(s.screen, state::Screen::Calendar | state::Screen::Mail)
                        && s.calendar.editor.is_none()
                    {
                        s.reload_calendar();
                    }
                }
                visible
                    && (theme_changed
                        || save_failed
                        || reopened
                        || sync
                        || (minute_changed
                            && matches!(
                                s.screen,
                                state::Screen::Calendar
                                    | state::Screen::Reminders
                                    | state::Screen::Mail
                            )))
            });
        }
    });
    app.on_ready(move |_| {
        let handle = handle.clone();
        handle.clone().update(move |s, _| {
            // Rune calls on_ready again when a tray window is recreated. The account
            // worker, tray registration and initial launch arguments belong to the process.
            if s.handle.is_some() {
                return;
            }
            s.appearance.language.activate();
            s.tray = tray::install(handle.clone());
            s.handle = Some(handle);
            s.start();
            ui::html_mail::warm_up();
            s.receive_mail_links(std::env::args_os().skip(1));
        });
    })
    .run();
}

fn shortcut(s: &mut State, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    use rune::Key;
    use state::Screen;
    if ui::mail_search::shortcut(s, event, tx) {
        return true;
    }
    if s.return_key(event) {
        return true;
    }
    // A prompt or popover owns the keyboard until it closes.
    if s.link_prompt.is_some()
        || s.delete_prompt.is_some()
        || s.selection.confirm_permanent.is_some()
        || ui::select::modal_open()
    {
        return false;
    }
    if s.pending_send.is_some() {
        return match event.key {
            Key::Escape => {
                s.undo_send();
                tx.focus("body", false);
                true
            }
            Key::Command(_) => true,
            Key::Enter if event.mods.cmd => true,
            _ => false,
        };
    }
    if s.screen == Screen::Mail
        && s.draft_window.is_some()
        && s.composer.confirm_close
        && s.settings.origin.is_none()
    {
        match event.key {
            Key::Escape => {
                if s.busy.is_none() {
                    s.composer.confirm_close = false;
                    tx.focus("compose-close", true);
                }
                return true;
            }
            Key::Command('n' | 'r' | 'f' | 's') => return true,
            Key::Enter if event.mods.cmd => return true,
            _ => return false,
        }
    }
    if s.busy.is_some() || s.settings.origin.is_some() {
        return false;
    }
    if s.screen == Screen::Mail
        && let Some(window) = s.draft_window
    {
        match event.key {
            Key::Command('s') => {
                s.finish_draft(true);
                return true;
            }
            Key::Enter if event.mods.cmd && window.size != state::ComposeSize::Minimized => {
                s.send();
                return true;
            }
            _ if window.size == state::ComposeSize::Maximized => return false,
            _ => {}
        }
    }
    if s.context_key(event) {
        return true;
    }
    if s.screen == Screen::Mail
        && s.message_menu.is_none()
        && s.tags.menu.is_none()
        && s.selection_key(event)
    {
        return true;
    }
    if s.screen == Screen::Mail && s.message_menu.is_none() && s.triage_key(event) {
        return true;
    }
    if s.screen == Screen::Calendar && s.calendar_key(event) {
        return true;
    }
    match (&s.screen, &event.key) {
        (Screen::Reminders, Key::Command('n')) => s.new_reminder(),
        // Back to the day overview. A draft window keeps Escape for itself.
        (Screen::Mail, Key::Escape)
            if s.message_menu.is_none()
                && s.draft_window
                    .is_none_or(|w| w.size == state::ComposeSize::Minimized)
                && (s.selected.is_some() || s.reader.pending.is_some()) =>
        {
            s.clear_reader()
        }
        (Screen::Mail, Key::Command('n')) => s.compose(mail_core::Draft::default()),
        (Screen::Mail, Key::Command('r'))
            if s.draft_window.is_none() && s.message_menu.is_none() =>
        {
            if let Some(key) = s.selected_key.clone().filter(|_| s.selected.is_some()) {
                let mode = if event.mods.shift {
                    mail_core::ReplyMode::All
                } else {
                    s.reply_modes()[0]
                };
                s.respond_to(key, mode);
            } else {
                s.load_page(false);
            }
        }
        _ => return false,
    }
    true
}
