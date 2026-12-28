//! What differs between the systems.

use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use tao::window::Window;

/// The page of IngUn Browser, for those who do not have it.
const BROWSER_PAGE: &str = "https://ingun-browser.vercel.app/";

#[cfg(windows)]
mod system {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        System::Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };

    fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        text.as_ref().encode_wide().chain([0]).collect()
    }

    fn shell(target: &str, arguments: Option<&str>) {
        let (verb, target, arguments) = (wide("open"), wide(target), arguments.map(wide));
        unsafe {
            ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), target.as_ptr(), arguments.as_ref().map_or(std::ptr::null(), |a| a.as_ptr()), std::ptr::null(), SW_SHOWNORMAL);
        }
    }

    pub fn open(target: &str) {
        shell(target, None);
    }

    pub fn reveal(path: &Path) {
        shell("explorer.exe", Some(&format!("/select,\"{}\"", path.display())));
    }

    /// Where the installer of an app put it.
    pub fn installed(root: HKEY, id: &str) -> Option<PathBuf> {
        let key = wide(format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{id}_is1"));
        let name = wide("InstallLocation");
        let mut text = [0_u16; 1024];
        let mut size = size_of_val(&text) as u32;
        let read = unsafe { RegGetValueW(root, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), text.as_mut_ptr().cast(), &mut size) };
        let end = text.iter().position(|c| *c == 0)?;
        (read == 0).then(|| PathBuf::from(String::from_utf16_lossy(&text[..end])))
    }

    pub fn start_browser() -> bool {
        let program = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().filter_map(|r| installed(r, "{6F0E0E7C-6C0B-4E57-9C51-6E1F7B1B5A11}")).map(|f| f.join("IngUnBrowser.exe")).find(|p| p.is_file());
        program.is_some_and(|p| std::process::Command::new(p).spawn().is_ok())
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;

    pub fn open(target: &str) {
        let _ = Command::new("/usr/bin/open").arg("--").arg(target).spawn();
    }

    pub fn reveal(path: &Path) {
        let _ = Command::new("/usr/bin/open").arg("-R").arg(path).spawn();
    }

    pub fn start_browser() -> bool {
        Command::new("/usr/bin/open").args(["-b", "com.erkawit.ingunbrowser"]).status().is_ok_and(|s| s.success())
    }
}

#[cfg(target_os = "linux")]
mod system {
    use super::*;

    pub fn open(target: &str) {
        // Waiting keeps ended processes from piling up.
        if let Ok(mut child) = Command::new("xdg-open").arg(target).spawn() {
            std::thread::spawn(move || child.wait());
        }
    }

    /// File managers select the file when they are asked over D-Bus. Not all of them listen there.
    pub fn reveal(path: &Path) {
        let Some(folder) = path.parent().map(|p| p.to_string_lossy().into_owned()) else { return };
        let address: String = path.to_string_lossy().bytes().map(|b| if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        std::thread::spawn(move || {
            let shown = Command::new("dbus-send")
                .args(["--session", "--print-reply", "--reply-timeout=2000", "--dest=org.freedesktop.FileManager1", "/org/freedesktop/FileManager1", "org.freedesktop.FileManager1.ShowItems"])
                .args([format!("array:string:file://{address}"), "string:".into()])
                .output()
                .is_ok_and(|o| o.status.success());
            if !shown {
                open(&folder);
            }
        });
    }

    /// The browser has no version for Linux yet.
    pub fn start_browser() -> bool {
        false
    }
}

pub use system::*;

/// Asks IngUn Browser to offer this app as its downloader. The browser decides together with the user.
pub fn ask_browser(dir: &Path) {
    let wish = serde_json::json!({"v": 1, "wants": "default", "at": ingun_core::store::now()});
    if let Err(e) = std::fs::write(dir.join("browser.json"), wish.to_string()) {
        eprintln!("could not leave the wish: {e}");
    }
    if !start_browser() {
        open(BROWSER_PAGE);
    }
}

#[cfg(not(target_os = "linux"))]
pub fn pick_folder(window: &Window, start: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_parent(window).set_directory(start).pick_folder()
}

#[cfg(target_os = "linux")]
pub fn pick_folder(window: &Window, start: &str) -> Option<PathBuf> {
    use gtk::prelude::*;
    use tao::platform::unix::WindowExtUnix;
    let dialog = gtk::FileChooserNative::new(None, Some(window.gtk_window()), gtk::FileChooserAction::SelectFolder, None, None);
    dialog.set_current_folder(start);
    (dialog.run() == gtk::ResponseType::Accept).then(|| dialog.filename()).flatten()
}

pub fn notify(title: &str, text: &str) {
    let mut note = notify_rust::Notification::new();
    note.appname("IngUn Downloader").summary(title).body(text);
    #[cfg(windows)]
    note.app_id("com.ingun.downloader");
    #[cfg(target_os = "linux")]
    note.icon("ingun-downloader");
    // It waits for the system, which may be slow or have no notifications at all.
    std::thread::spawn(move || drop(note.show()));
}

/// Whether the user's language is Thai.
pub fn is_thai() -> bool {
    #[cfg(windows)]
    let names = [windows_language()];
    #[cfg(target_os = "macos")]
    let names = [Command::new("/usr/bin/defaults").args(["read", "-g", "AppleLocale"]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()];
    #[cfg(target_os = "linux")]
    let names = ["LC_ALL", "LC_MESSAGES", "LANG"].map(|n| std::env::var(n).unwrap_or_default());
    names.iter().find(|n| !n.is_empty()).is_some_and(|n| n.trim().starts_with("th"))
}

#[cfg(windows)]
fn windows_language() -> String {
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // The lower ten bits are the language, and 0x1e is Thai.
    if unsafe { GetUserDefaultUILanguage() } & 0x3ff == 0x1e { "th".into() } else { "en".into() }
}
