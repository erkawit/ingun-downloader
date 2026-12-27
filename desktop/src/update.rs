//! Puts a loaded update in place. The core has checked the file against the list of the release.

use std::{
    io,
    path::Path,
    process::{Command, Stdio},
};

/// What to start once the app has ended.
pub type Next = Option<Command>;

/// A new version waits for the one that started it to end.
pub fn wait_for_old(arguments: &[String]) {
    if arguments.iter().any(|a| a == "--updated") {
        // The lock of the old one is the sign. It ends within a moment.
        let dir = crate::data_dir();
        for _ in 0..100 {
            match std::fs::File::options().write(true).open(dir.join("lock")) {
                Ok(lock) if lock.try_lock().is_err() => std::thread::sleep(std::time::Duration::from_millis(100)),
                _ => break,
            }
        }
    }
}

#[cfg(unix)]
fn run(command: &mut Command) -> io::Result<()> {
    let status = command.stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if status.success() { Ok(()) } else { Err(io::Error::other(format!("{command:?} ended with {status}"))) }
}

#[cfg(windows)]
pub use windows::*;
#[cfg(windows)]
mod windows {
    use super::*;
    use crate::platform::installed;
    use std::{fs, path::PathBuf};
    use windows_sys::Win32::System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    const ID: &str = "{A3D5B0F4-6E0C-4C1B-8B57-2F9D61C7E48A}";

    fn is_ours(root: HKEY) -> bool {
        let own = std::env::current_exe().ok().and_then(|p| p.parent()?.canonicalize().ok());
        own.is_some() && installed(root, ID).and_then(|p: PathBuf| p.canonicalize().ok()) == own
    }

    pub fn kind() -> &'static str {
        if is_ours(HKEY_CURRENT_USER) || is_ours(HKEY_LOCAL_MACHINE) { "windows" } else { "windows-portable" }
    }

    pub fn install(path: &Path) -> io::Result<Next> {
        if kind() == "windows" {
            // It waits until this app has ended, installs without questions and opens the new version.
            let mut next = Command::new(path);
            next.args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/UPDATE=1", if is_ours(HKEY_CURRENT_USER) { "/CURRENTUSER" } else { "/ALLUSERS" }]);
            return Ok(Some(next));
        }
        // A running program cannot be written to, but it can be moved out of the way.
        let own = std::env::current_exe()?;
        let (new, old) = (own.with_extension("new"), own.with_extension("old"));
        fs::copy(path, &new)?;
        let _ = fs::remove_file(&old);
        fs::rename(&own, &old)?;
        if let Err(e) = fs::rename(&new, &own) {
            let _ = fs::rename(&old, &own);
            return Err(e);
        }
        let mut next = Command::new(own);
        next.arg("--updated").stdin(Stdio::null());
        Ok(Some(next))
    }

    pub fn tidy() {
        if let Ok(own) = std::env::current_exe() {
            let _ = fs::remove_file(own.with_extension("old"));
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use std::{fs, path::PathBuf};

    pub fn kind() -> &'static str {
        "macos"
    }

    /// Lets go of the disk image however the work ends.
    struct Mounted(PathBuf);

    impl Drop for Mounted {
        fn drop(&mut self) {
            let _ = run(Command::new("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&self.0));
        }
    }

    pub fn install(path: &Path) -> io::Result<Next> {
        let own = std::env::current_exe()?;
        let app = own.ancestors().nth(3).filter(|p| p.extension().is_some_and(|e| e == "app")).ok_or_else(|| io::Error::other("not in an app bundle"))?;
        let folder = app.parent().ok_or_else(|| io::Error::other("no folder"))?;
        let mount = path.with_extension("mounted");
        fs::create_dir_all(&mount)?;
        run(Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(path))?;
        let mounted = Mounted(mount);
        // The new app is complete before it takes the place of the old one.
        let (new, old) = (folder.join(".new IngUn Downloader.app"), folder.join(".old IngUn Downloader.app"));
        for left in [&new, &old] {
            if left.exists() {
                fs::remove_dir_all(left)?;
            }
        }
        let copied = run(Command::new("/usr/bin/ditto").arg(mounted.0.join("IngUn Downloader.app")).arg(&new)).and_then(|()| run(Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(&new)));
        if let Err(e) = copied {
            let _ = fs::remove_dir_all(&new);
            return Err(e);
        }
        fs::rename(app, &old)?;
        if let Err(e) = fs::rename(&new, app) {
            let _ = fs::rename(&old, app);
            return Err(e);
        }
        let _ = fs::remove_dir_all(old);
        let mut next = Command::new("/bin/sh");
        next.args(["-c", "while kill -0 $0 2>/dev/null; do sleep 0.2; done; exec /usr/bin/open \"$1\""]).arg(std::process::id().to_string()).arg(app);
        Ok(Some(next))
    }

    pub fn tidy() {}
}

#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    pub fn kind() -> &'static str {
        if std::env::current_exe().is_ok_and(|p| p.starts_with("/usr/")) { "linux-deb" } else { "linux" }
    }

    pub fn install(path: &Path) -> io::Result<Next> {
        let own = std::env::current_exe()?;
        if kind() == "linux-deb" {
            // The system asks for the password, because the package is for everyone on the computer.
            run(Command::new("pkexec").args(["/usr/bin/apt-get", "install", "-y", "--allow-downgrades"]).arg(path))?;
            let mut next = Command::new("/usr/bin/ingun-downloader");
            next.arg("--updated").stdin(Stdio::null());
            return Ok(Some(next));
        }
        let folder = path.with_extension("unpacked");
        fs::create_dir_all(&folder)?;
        run(Command::new("tar").arg("-xzf").arg(path).arg("-C").arg(&folder))?;
        // Next to the old one, so that taking its place is a single step.
        let new = own.with_extension("new");
        fs::copy(folder.join("ingun-downloader/ingun-downloader"), &new)?;
        fs::set_permissions(&new, fs::Permissions::from_mode(0o755))?;
        fs::rename(&new, &own)?;
        let mut next = Command::new(own);
        next.arg("--updated").stdin(Stdio::null());
        Ok(Some(next))
    }

    pub fn tidy() {}
}
