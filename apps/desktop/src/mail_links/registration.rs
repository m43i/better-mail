use std::{io, process::Command};

#[cfg(target_os = "linux")]
pub(super) fn choose() -> io::Result<()> {
    use std::{
        env, fs,
        io::Write,
        path::{Path, PathBuf},
    };
    const ENTRY: &str = "com.bettermail.Desktop.desktop";
    let dirs = directories::BaseDirs::new()
        .ok_or_else(|| io::Error::other("Missing application data directory"))?;
    let data = dirs.data_dir();
    let local = data.join("applications").join(ENTRY);
    let system = env::var_os("XDG_DATA_DIRS")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let generated = fs::read_to_string(&local)
        .is_ok_and(|s| s.lines().any(|l| l == "X-BetterMail-Generated=true"));
    if generated
        || (!local.is_file()
            && !env::split_paths(&system).any(|p| p.join("applications").join(ENTRY).is_file()))
    {
        let exe = env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .filter(|p| p.is_file() && p.is_absolute())
            .map(Ok)
            .unwrap_or_else(env::current_exe)?;
        let exec = exe
            .to_str()
            .ok_or_else(|| io::Error::other("Unsupported application path"))?;
        let text = include_str!("../../linux/com.bettermail.Desktop.desktop").replace(
            "Exec=better-mail %u",
            &format!("Exec={} %u", exec_argument(exec)?),
        );
        let write = |path: &Path, bytes: &[u8]| -> io::Result<()> {
            let dir = path
                .parent()
                .ok_or_else(|| io::Error::other("Missing parent directory"))?;
            fs::create_dir_all(dir)?;
            let mut file = tempfile::NamedTempFile::new_in(dir)?;
            file.write_all(bytes)?;
            file.persist(path)?;
            Ok(())
        };
        write(
            &data.join("icons/hicolor/256x256/apps/com.bettermail.Desktop.png"),
            include_bytes!("../../../../packaging/icons/better-mail-256.png"),
        )?;
        write(
            &local,
            format!("{text}\nX-BetterMail-Generated=true\n").as_bytes(),
        )?;
        let _ = Command::new("update-desktop-database")
            .arg(data.join("applications"))
            .status();
    }
    let status = Command::new("xdg-mime")
        .args(["default", ENTRY, "x-scheme-handler/mailto"])
        .status()?;
    let actual = Command::new("xdg-mime")
        .args(["query", "default", "x-scheme-handler/mailto"])
        .output()?;
    if !status.success()
        || !actual.status.success()
        || String::from_utf8_lossy(&actual.stdout).trim() != ENTRY
    {
        return Err(io::Error::other("The desktop did not select Better Mail"));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn exec_argument(path: &str) -> io::Result<String> {
    if path.chars().any(char::is_control) {
        return Err(io::Error::other("Unsupported application path"));
    }
    let mut quoted = String::from("\"");
    for c in path.chars() {
        match c {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '$' | '`' => {
                quoted.push_str(r"\\");
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    Ok(quoted)
}

#[cfg(target_os = "windows")]
pub(super) fn choose() -> io::Result<()> {
    // Windows owns UserChoice. Register our ProgID and let the user choose in Default Apps.
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe()?;
    let command = format!("\"{}\" \"%1\"", exe.display());
    for (key, name, value) in [
        (
            r"HKCU\Software\Classes\BetterMail.Url.Mailto",
            "",
            "Better Mail",
        ),
        (
            r"HKCU\Software\Classes\BetterMail.Url.Mailto",
            "URL Protocol",
            "",
        ),
        (
            r"HKCU\Software\Classes\BetterMail.Url.Mailto\shell\open\command",
            "",
            command.as_str(),
        ),
        (
            r"HKCU\Software\Better Mail\Capabilities",
            "ApplicationName",
            "Better Mail",
        ),
        (
            r"HKCU\Software\Better Mail\Capabilities",
            "ApplicationDescription",
            "Better Mail desktop client",
        ),
        (
            r"HKCU\Software\Better Mail\Capabilities\URLAssociations",
            "mailto",
            "BetterMail.Url.Mailto",
        ),
        (
            r"HKCU\Software\RegisteredApplications",
            "Better Mail",
            r"Software\Better Mail\Capabilities",
        ),
    ] {
        let mut reg = Command::new("reg.exe");
        reg.creation_flags(0x08000000).args(["add", key]);
        if name.is_empty() {
            reg.arg("/ve");
        } else {
            reg.args(["/v", name]);
        }
        if !reg
            .args(["/t", "REG_SZ", "/d", value, "/f"])
            .output()?
            .status
            .success()
        {
            return Err(io::Error::other("Windows could not register Better Mail"));
        }
    }
    Command::new("explorer.exe")
        .arg("ms-settings:defaultapps?registeredAppUser=Better%20Mail")
        .spawn()?;
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{env, fs};

    #[test]
    fn register_a_portable_copy_in_an_isolated_desktop() {
        // Run the desktop tools with a private home, application database and MIME defaults.
        const TEST: &str =
            "mail_links::registration::tests::register_a_portable_copy_in_an_isolated_desktop";
        const FIXTURE: &str = "BETTER_MAIL_TEST_REGISTRATION_ROOT";
        if let Some(root) = env::var_os(FIXTURE) {
            assert_eq!(env::var_os("HOME"), Some(root));
            choose().unwrap();
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path().join("data");
        let config = directory.path().join("config");
        fs::create_dir(&config).unwrap();
        let program = directory.path().join("Better Mail.AppImage");
        fs::write(&program, []).unwrap();
        let status = Command::new(env::current_exe().unwrap())
            .args(["--exact", TEST])
            .env(FIXTURE, directory.path())
            .env("HOME", directory.path())
            .env("APPIMAGE", &program)
            .env("XDG_DATA_HOME", &data)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_DIRS", directory.path().join("system"))
            .env("XDG_CONFIG_DIRS", directory.path().join("etc"))
            .env("XDG_CURRENT_DESKTOP", "generic")
            .env_remove("DE")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .status()
            .unwrap();
        assert!(status.success());
        let entry =
            fs::read_to_string(data.join("applications/com.bettermail.Desktop.desktop")).unwrap();
        assert!(
            entry
                .lines()
                .any(|line| line == format!("Exec=\"{}\" %u", program.display()))
        );
        assert!(entry.contains("MimeType=x-scheme-handler/mailto;"));
    }
}
