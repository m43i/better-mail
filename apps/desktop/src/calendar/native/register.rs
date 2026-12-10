//! Register a live calendar source. This runs only after the user presses Connect.
use super::L;
#[cfg(not(target_os = "windows"))]
use std::process::Command;
use std::{io, path::Path};

pub(super) fn connect(dir: &Path, address: &str) -> io::Result<L> {
    #[cfg(target_os = "linux")]
    let registered = linux::register(dir).map_err(io::Error::other)?;
    #[cfg(not(target_os = "linux"))]
    let registered = false;
    if registered {
        return Ok(L::NativeCalendarConnected);
    }
    let _ = dir;
    let url = address.replacen("http://", "webcal://", 1);
    #[cfg(target_os = "windows")]
    let opened = {
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        let uri: Vec<u16> = url.encode_utf16().chain([0]).collect();
        // The OS dispatches the generated webcal URI to its registered desktop handler.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                std::ptr::null(),
                uri.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        result as isize > 32
    };
    #[cfg(target_os = "macos")]
    let opened = Command::new("open")
        .args(["-a", "Calendar", &url])
        .status()?
        .success();
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let opened = Command::new("gio").args(["open", &url]).status()?.success();
    if opened {
        Ok(L::NativeCalendarHandedOff)
    } else {
        Err(io::Error::other(L::NativeCalendarCopyHint.get()))
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{
        collections::HashMap,
        time::{Duration, Instant},
    };
    use zbus::{
        Result,
        blocking::{Connection, Proxy, fdo::DBusProxy},
    };

    const AKONADI: &str = "org.freedesktop.Akonadi.Control";
    const UID: &str = "com.bettermail.Desktop.calendar";

    pub(super) fn register(dir: &Path) -> Result<bool> {
        let connection = Connection::session()?;
        let dbus = DBusProxy::new(&connection)?;
        let mut names = dbus.list_activatable_names()?;
        names.extend(dbus.list_names()?);
        let eds = names
            .iter()
            .find(|name| name.starts_with("org.gnome.evolution.dataserver.Sources"));
        let plasma = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .any(|name| name.eq_ignore_ascii_case("KDE"));
        let path = dir.join(super::super::FILE);
        let uri = url::Url::from_file_path(&path)
            .map_err(|_| zbus::Error::Failure("Invalid calendar file path".into()))?;
        if names.iter().any(|name| name.as_str() == AKONADI) && (plasma || eds.is_none()) {
            akonadi(&connection, uri.as_str())?;
        } else if let Some(name) = eds {
            let config = directories::BaseDirs::new()
                .ok_or_else(|| zbus::Error::Failure("Missing configuration directory".into()))?;
            let source = config
                .config_dir()
                .join("evolution/sources")
                .join(format!("{UID}.source"));
            if let Ok(existing) = std::fs::read_to_string(source) {
                if existing
                    .lines()
                    .any(|line| line.strip_prefix("CustomFile=") == Some(uri.as_str()))
                {
                    return Ok(true);
                }
                return Err(zbus::Error::Failure(
                    "Calendar source identifier is already in use".into(),
                ));
            }
            let registry = Proxy::new(
                &connection,
                name.as_str(),
                "/org/gnome/evolution/dataserver/SourceManager",
                "org.gnome.evolution.dataserver.SourceManager",
            )?;
            let data = format!(
                "[Data Source]\nDisplayName=Better Mail\nEnabled=true\nParent=local-stub\n\n[Calendar]\nBackendName=local\nSelected=true\n\n[Local Backend]\nCustomFile={uri}\nWritable=false\n"
            );
            registry.call::<_, _, ()>("CreateSources", &(HashMap::from([(UID, data)]),))?;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn akonadi(connection: &Connection, uri: &str) -> Result<()> {
        let manager = Proxy::new(
            connection,
            AKONADI,
            "/AgentManager",
            "org.freedesktop.Akonadi.AgentManager",
        )?;
        let instances: Vec<String> = manager.call("agentInstances", &())?;
        for id in instances
            .iter()
            .filter(|id| id.starts_with("akonadi_ical_resource_"))
        {
            let settings = settings(connection, id)?;
            if settings
                .call::<_, _, String>("path", &())
                .is_ok_and(|path| url::Url::parse(&path).is_ok_and(|stored| stored.as_str() == uri))
            {
                return Ok(());
            }
        }
        let id: String = manager.call("createAgentInstance", &("akonadi_ical_resource",))?;
        let configure = || -> Result<()> {
            let settings = settings(connection, &id)?;
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                match settings.call::<_, _, ()>("setPath", &(uri,)) {
                    Ok(()) => break,
                    Err(_) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(150))
                    }
                    Err(err) => return Err(err),
                }
            }
            settings.call::<_, _, ()>("setReadOnly", &(true,))?;
            settings.call::<_, _, ()>("setMonitorFile", &(true,))?;
            settings.call::<_, _, ()>("setDisplayName", &("Better Mail",))?;
            settings.call::<_, _, ()>("save", &())?;
            manager.call::<_, _, ()>("setAgentInstanceName", &(&id, "Better Mail"))?;
            let control = Proxy::new(
                connection,
                format!("org.freedesktop.Akonadi.Agent.{id}"),
                "/",
                "org.freedesktop.Akonadi.Agent.Control",
            )?;
            control.call("reconfigure", &())
        };
        if let Err(err) = configure() {
            manager.call::<_, _, ()>("removeAgentInstance", &(&id,))?;
            return Err(err);
        }
        Ok(())
    }

    fn settings<'a>(connection: &'a Connection, id: &str) -> Result<Proxy<'a>> {
        Proxy::new(
            connection,
            format!("org.freedesktop.Akonadi.Resource.{id}"),
            "/Settings",
            "org.kde.Akonadi.ICal.Settings",
        )
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires an isolated session bus and desktop calendar service"]
    fn registers_the_same_native_calendar_twice_without_a_duplicate() {
        let dir =
            std::env::var_os("BETTER_MAIL_TEST_CALENDAR_DIR").expect("isolated calendar directory");
        let dir = Path::new(&dir);
        assert!(dir.join(super::super::FILE).is_file());
        assert!(linux::register(dir).unwrap());
        assert!(linux::register(dir).unwrap());
        let config = directories::BaseDirs::new().unwrap();
        let uri = url::Url::from_file_path(dir.join(super::super::FILE)).unwrap();
        if std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|v| v.eq_ignore_ascii_case("KDE")) {
            let count = std::fs::read_dir(config.config_dir())
                .unwrap()
                .flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .starts_with("akonadi_ical_resource_")
                })
                .filter_map(|e| std::fs::read_to_string(e.path()).ok())
                .filter(|data| {
                    data.lines().any(|line| {
                        line.starts_with("Path")
                            && line
                                .split_once('=')
                                .and_then(|(_, path)| url::Url::parse(path).ok())
                                .as_ref()
                                == Some(&uri)
                    })
                })
                .count();
            assert_eq!(count, 1);
        } else {
            let source = config
                .config_dir()
                .join("evolution/sources/com.bettermail.Desktop.calendar.source");
            let data = std::fs::read_to_string(source).unwrap();
            assert!(data.contains(&format!("CustomFile={uri}")));
            assert!(data.contains("Writable=false"));
        }
    }
}
