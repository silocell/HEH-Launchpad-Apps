//! Installing the launcher itself, and getting downloaded apps ready to run, on each kind of computer.
use std::fs;
use std::path::Path;
use std::process::Command;

/// Windows: the first time the downloaded EXE runs, copy it to %LOCALAPPDATA%\HWL Launcher, add Start menu and
/// desktop shortcuts and an entry in Settings > Apps (all for this user, no admin), start that copy and return true.
/// Linux: an AppImage adds itself to the app menu. Also handles "--uninstall" (Windows).
pub fn first_run() -> bool {
    #[cfg(windows)]
    {
        if packaged() {
            return false; // the Microsoft Store installs and removes the Store version itself
        }
        return windows::first_run();
    }
    #[cfg(target_os = "linux")]
    {
        linux_menu();
    }
    #[allow(unreachable_code)]
    false
}

#[cfg(target_os = "linux")]
fn linux_menu() {
    let Ok(appimage) = std::env::var("APPIMAGE") else { return };
    let Some(data) = dirs::data_dir() else { return };
    let apps = data.join("applications");
    let icons = data.join("icons/hicolor/256x256/apps");
    let _ = fs::create_dir_all(&apps);
    let _ = fs::create_dir_all(&icons);
    if let Ok(dir) = std::env::var("APPDIR") {
        let _ = fs::copy(Path::new(&dir).join("org.civilinitiatives.hwllauncher.png"), icons.join("org.civilinitiatives.hwllauncher.png"));
    }
    let _ = fs::write(
        apps.join("org.civilinitiatives.hwllauncher.desktop"),
        format!("[Desktop Entry]\nType=Application\nName=HWL Launcher\nComment=Every HWL Systems app in one place\nExec=\"{appimage}\"\nIcon=org.civilinitiatives.hwllauncher\nCategories=Education;Office;\nTerminal=false\n"),
    );
}

#[cfg(windows)]
mod windows {
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::Command;
    const NO_WINDOW: u32 = 0x0800_0000;

    fn home() -> PathBuf {
        dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("HWL Launcher")
    }

    fn quiet(cmd: &str, args: &[&str]) {
        let _ = Command::new(cmd).args(args).creation_flags(NO_WINDOW).status();
    }

    fn shortcut(lnk: &PathBuf, target: &PathBuf) {
        let ps = format!(
            "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.IconLocation='{},0';$s.Description='HWL Launcher';$s.Save()",
            lnk.display().to_string().replace('\'', "''"),
            target.display().to_string().replace('\'', "''"),
            home().display().to_string().replace('\'', "''"),
            target.display().to_string().replace('\'', "''")
        );
        quiet("powershell", &["-NoProfile", "-NonInteractive", "-Command", &ps]);
    }

    fn links() -> Vec<PathBuf> {
        let mut v = Vec::new();
        if let Some(d) = dirs::data_dir() {
            v.push(d.join(r"Microsoft\Windows\Start Menu\Programs\HWL Launcher.lnk"));
        }
        if let Some(d) = dirs::desktop_dir() {
            v.push(d.join("HWL Launcher.lnk"));
        }
        v
    }

    const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\HWLLauncher";

    pub fn first_run() -> bool {
        let Ok(me) = std::env::current_exe() else { return false };
        let target = home().join("HWLLauncher.exe");
        if std::env::args().any(|a| a == "--uninstall") {
            for l in links() {
                let _ = std::fs::remove_file(l);
            }
            quiet("reg", &["delete", KEY, "/f"]);
            // this EXE can't delete itself while it runs: a short-lived command does it once it has closed
            let _ = Command::new("cmd")
                .args(["/c", &format!("timeout /t 2 /nobreak >nul & rmdir /s /q \"{}\"", home().display())])
                .creation_flags(NO_WINDOW)
                .spawn();
            return true;
        }
        let same = std::fs::canonicalize(&me).ok() == std::fs::canonicalize(&target).ok();
        if same {
            return false;
        }
        if std::fs::create_dir_all(home()).is_err() || std::fs::copy(&me, &target).is_err() {
            return false; // couldn't install (an odd PC policy): just run from here
        }
        for l in links() {
            shortcut(&l, &target);
        }
        let t = target.display().to_string();
        for (name, kind, val) in [
            ("DisplayName", "REG_SZ", "HWL Launcher".to_string()),
            ("Publisher", "REG_SZ", "HWL Systems".to_string()),
            ("DisplayVersion", "REG_SZ", hwl_core::VERSION.to_string()),
            ("DisplayIcon", "REG_SZ", t.clone()),
            ("InstallLocation", "REG_SZ", home().display().to_string()),
            ("UninstallString", "REG_SZ", format!("\"{t}\" --uninstall")),
            ("NoModify", "REG_DWORD", "1".to_string()),
            ("NoRepair", "REG_DWORD", "1".to_string()),
        ] {
            quiet("reg", &["add", KEY, "/v", name, "/t", kind, "/d", &val, "/f"]);
        }
        Command::new(&target).spawn().is_ok()
    }
}

/// True when this is the Microsoft Store (MSIX) version: Windows runs those from a WindowsApps folder.
pub fn packaged() -> bool {
    cfg!(windows)
        && std::env::current_exe().map(|p| p.to_string_lossy().to_ascii_lowercase().contains("\\windowsapps\\")).unwrap_or(false)
}

/// Make a downloaded native app ready to run. Returns the path to run, relative to the data folder.
pub fn prepare(kind: &str, src: &Path, dest: &Path, dest_rel: &str) -> Result<String, String> {
    let ok_here = match kind {
        "exe" => cfg!(windows),
        "appimage" => cfg!(target_os = "linux"),
        "dmg" => cfg!(target_os = "macos"),
        _ => false,
    };
    if !ok_here {
        return Err("That kind of app isn't for this computer.".into());
    }
    if let Some(d) = dest.parent() {
        fs::create_dir_all(d).map_err(|_| "Couldn't set it up.".to_string())?;
    }
    if kind == "dmg" {
        return mac_dmg(src, dest, dest_rel);
    }
    if src != dest {
        let _ = fs::remove_file(dest);
        fs::rename(src, dest).map_err(|_| "Couldn't set it up.".to_string())?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dest, fs::Permissions::from_mode(0o755)).map_err(|_| "Couldn't set it up.".to_string())?;
    }
    Ok(dest_rel.to_string())
}

/// Mac: copy the .app out of the DMG next to where the DMG was meant to go (apps/Name.app), then drop the DMG.
fn mac_dmg(src: &Path, dest: &Path, dest_rel: &str) -> Result<String, String> {
    let mnt = std::env::temp_dir().join(format!("hwl-dmg-{}", std::process::id()));
    let _ = fs::create_dir_all(&mnt);
    let ok = Command::new("hdiutil").arg("attach").arg("-nobrowse").arg("-readonly").arg("-quiet").arg("-mountpoint").arg(&mnt).arg(src).status().map(|s| s.success()).unwrap_or(false);
    if !ok {
        return Err("Couldn't open the download.".into());
    }
    let app = fs::read_dir(&mnt).ok().and_then(|r| r.flatten().map(|e| e.path()).find(|p| p.extension().map(|e| e == "app").unwrap_or(false)));
    let result = match app {
        Some(app) => {
            let name = app.file_name().unwrap().to_owned();
            let target = dest.parent().unwrap().join(&name);
            let _ = fs::remove_dir_all(&target);
            let copied = Command::new("ditto").arg(&app).arg(&target).status().map(|s| s.success()).unwrap_or(false);
            if copied {
                let rel = Path::new(dest_rel).parent().unwrap_or(Path::new("")).join(&name);
                Ok(rel.to_string_lossy().replace('\\', "/"))
            } else {
                Err("Couldn't copy the app.".into())
            }
        }
        None => Err("There's no app in the download.".into()),
    };
    let _ = Command::new("hdiutil").arg("detach").arg("-quiet").arg(&mnt).status();
    let _ = fs::remove_file(src);
    let _ = fs::remove_dir(&mnt);
    result
}

/// Start a native app.
pub fn run(path: &Path, _kind: &str) -> Result<(), String> {
    let r = if cfg!(target_os = "macos") {
        Command::new("open").arg(path).spawn()
    } else if cfg!(target_os = "linux") {
        // AppImages without FUSE
        Command::new(path).env("APPIMAGE_EXTRACT_AND_RUN", "1").current_dir(path.parent().unwrap_or(Path::new("."))).spawn()
    } else {
        Command::new(path).current_dir(path.parent().unwrap_or(Path::new("."))).spawn()
    };
    r.map(|_| ()).map_err(|_| "Couldn't start it.".to_string())
}
