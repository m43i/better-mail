//! Own the native tray item for the lifetime of the desktop process.
use crate::{i18n::Label, state::State};
use rune::{AppHandle, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec};

pub const APP_ID: &str = "com.bettermail.Desktop";
const ICON: &[u8] = include_bytes!("../assets/tray.png");

pub(crate) fn menu() -> Vec<TrayItem> {
    vec![
        TrayItem::action("open", Label::TrayOpen.get()),
        TrayItem::action("check", Label::TrayCheck.get()),
        TrayItem::Separator,
        TrayItem::action("quit", Label::TrayQuit.get()),
    ]
}

fn create(app: AppHandle<State>) -> Result<Tray, rune::TrayError> {
    let icon = TrayIcon::from_png_resized(ICON, 22)?
        .with_representation(TrayIcon::from_png_resized(ICON, 44)?)
        .point_size(22., 22.);
    let spec = TraySpec::new(APP_ID, "Better Mail", icon)
        .tooltip("Better Mail")
        .menu(menu())
        .menu_on_primary_click(cfg!(target_os = "macos"));
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token: Some(token) } => app.activate(token),
        TrayEvent::Activate { token: None } => app.open(),
        TrayEvent::Menu(id) if id == "open" => app.open(),
        TrayEvent::Menu(id) if id == "check" => app.update(|s, _| s.check_mail(true)),
        TrayEvent::Menu(id) if id == "quit" => app.quit(),
        TrayEvent::HostChanged(false) if !app.is_visible() && !rune::quitting() => app.open(),
        _ => {}
    })?;
    tray.set_accessibility_label("Better Mail");
    Ok(tray)
}

pub(crate) fn install(app: AppHandle<State>) -> Option<Tray> {
    create(app)
        .inspect_err(|err| eprintln!("Better Mail tray: {err}"))
        .ok()
}

pub(crate) fn window_closed(s: &mut State, tx: &mut rune::Tx) {
    s.flush_draft();
    if !s.appearance.close_to_tray
        || !s
            .tray
            .as_ref()
            .is_some_and(|t| t.host_shown() == Some(true))
    {
        tx.quit();
    }
}
