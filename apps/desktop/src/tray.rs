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

fn marked_representation(size: u32) -> Result<TrayIcon, rune::TrayError> {
    let source = image::load_from_memory_with_format(ICON, image::ImageFormat::Png)
        .map_err(|error| rune::TrayError::Backend(error.to_string()))?;
    let mut image = source
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let radius = size as f32 * 0.16;
    let ring = radius + size as f32 * 0.06;
    let center = size as f32 - ring;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let distance = (x as f32 + 0.5 - center).hypot(y as f32 + 0.5 - center);
        if distance <= ring {
            let alpha = ((radius + 0.5 - distance).clamp(0.0, 1.0) * 255.0) as u8;
            *pixel = image::Rgba([230, 76, 80, alpha]);
        }
    }
    Ok(TrayIcon::rgba(size, size, image.into_raw()))
}

fn picture(marked: bool) -> Result<TrayIcon, rune::TrayError> {
    let representation = |size| {
        if marked {
            marked_representation(size)
        } else {
            TrayIcon::from_png_resized(ICON, size)
        }
    };
    Ok(representation(22)?
        .with_representation(representation(44)?)
        .point_size(22., 22.))
}

pub(crate) fn set_mark(tray: &Tray, marked: bool) {
    if let Ok(icon) = picture(marked)
        && let Err(error) = tray.set_icon(icon)
    {
        eprintln!("Better Mail tray icon: {error}");
    }
}

fn create(app: AppHandle<State>) -> Result<Tray, rune::TrayError> {
    let icon = picture(false)?;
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
    s.notification_focus(false, tx);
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
