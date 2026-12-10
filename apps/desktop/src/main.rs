mod calendar;
mod collections;
mod contacts;
mod drafts;
mod filing_rules;
mod forms;
mod i18n;
mod inbox;
mod notifications;
mod organize;
mod scenes;
mod screening;
mod search;
mod settings;
mod setup;
mod setup_bridge;
mod state;
mod tags;
mod themes;
mod tray;
mod triage;
mod ui;
use rune::{App, AppSpec};
use state::State;
fn main() {
    rune::set_app_id(tray::APP_ID);
    let app = App::new(AppSpec {
        on_key: Some(shortcut),
        poll: Some(|s, now, tx| {
            let delivery = s.poll_delivery(now, tx);
            s.poll_bridge(now, tx) || delivery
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
            ("mailbox-syncing", scenes::syncing),
            ("settings", |s| scenes::settings(s, settings::Tab::General)),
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
            ("mail-filters", |s| {
                scenes::mailbox(s);
                s.selected = None;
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
            ("power-through", scenes::power_through),
            ("settings-screener", |s| {
                scenes::settings(s, settings::Tab::Mail);
                s.screening.accounts.insert(s.accounts[0].id);
            }),
            ("calendar", scenes::calendar),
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
        .on_close(tray::window_closed)
        .on_quit(|s, _| s.flush_draft());
    let handle = app.handle();
    let refresh = handle.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let visible = refresh.is_visible();
            let desktop = visible.then(themes::Appearance::desktop_theme).flatten();
            refresh.update_if(move |s, _| {
                s.appearance.apply_desktop_theme(desktop);
                s.autosave();
                if s.auto_sync_due(std::time::Instant::now()) {
                    s.check_mail(!visible);
                    if visible && s.screen == state::Screen::Calendar && s.calendar.editor.is_none()
                    {
                        s.reload_calendar();
                    }
                }
                visible
            });
        }
    });
    app.on_ready(move |_| {
        let handle = handle.clone();
        handle.clone().update(move |s, _| {
            s.appearance.language.activate();
            s.tray = tray::install(handle.clone());
            s.handle = Some(handle);
            s.start();
        });
    })
    .run();
}

fn shortcut(s: &mut State, event: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    use rune::Key;
    use state::Screen;
    if s.link_prompt.is_some() || s.delete_prompt.is_some() {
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
    if s.screen == Screen::Mail && s.message_menu.is_none() && s.triage_key(event) {
        return true;
    }
    if s.screen == Screen::Calendar && s.calendar_key(event) {
        return true;
    }
    match (&s.screen, &event.key) {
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
        (Screen::Mail, Key::Command('f')) => {
            s.show_folders = false;
            s.selected = None;
            tx.focus("search", true);
        }
        _ => return false,
    }
    true
}
