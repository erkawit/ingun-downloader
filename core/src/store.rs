//! Settings and the list of downloads, kept as small JSON files that only this user can read.

use crate::{disk, transfer::Part};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// How many finished downloads the list remembers.
const REMEMBERED: usize = 1000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// system, light or dark
    pub theme: String,
    /// auto, th or en
    pub lang: String,
    /// Empty means the download folder of the system.
    pub folder: String,
    /// Put videos, music and so on into folders of their own.
    pub sort: bool,
    pub connections: usize,
    /// How many downloads run at once.
    pub parallel: usize,
    /// In KiB per second, 0 for no limit.
    pub limit: u64,
    pub notify: bool,
    /// Offer an address that was copied when the window comes to the front.
    pub clipboard: bool,
    /// The queue only runs between these times.
    pub schedule: bool,
    pub from: String,
    pub until: String,
    pub proxy: String,
    pub auto_update: bool,
    /// Proves that IngUn Browser may start downloads without a question. Empty while it may not.
    pub token: String,
    /// The user turned that on in the settings, and the browser does not have the token yet.
    pub token_new: bool,
    /// What the browser last said about being the default, "yes", "no" or empty.
    pub browser_default: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "system".into(),
            lang: "auto".into(),
            folder: String::new(),
            sort: false,
            connections: 8,
            parallel: 3,
            limit: 0,
            notify: true,
            clipboard: false,
            schedule: false,
            from: "00:00".into(),
            until: "06:00".into(),
            proxy: String::new(),
            auto_update: true,
            token: String::new(),
            token_new: false,
            browser_default: String::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    pub id: u64,
    /// "file" or "stream"
    pub kind: String,
    pub url: String,
    pub name: String,
    pub folder: PathBuf,
    pub referrer: String,
    pub user_agent: String,
    /// The page the user was on.
    pub page: String,
    pub title: String,
    pub size: u64,
    pub got: u64,
    /// "queued", "active", "paused", "done" or "failed"
    pub state: String,
    pub error: String,
    pub added: u64,
    pub ended: u64,
    pub parts: Vec<Part>,
    pub mark: String,
    pub height: u32,
    pub bandwidth: u64,
    pub only_sound: bool,
    pub thousandths: u64,
    /// What IngUn Antivirus said.
    pub verdict: String,
    /// Where the file is on Android, once it is in the shared folder.
    pub uri: String,
    /// Starts outside of the schedule too.
    #[serde(skip)]
    pub now: bool,
    /// Never written to the disk.
    #[serde(skip)]
    pub private: bool,
}

impl Item {
    pub fn path(&self) -> PathBuf {
        self.folder.join(&self.name)
    }

    pub fn is_open(&self) -> bool {
        self.state != "done"
    }
}

pub struct Store {
    dir: PathBuf,
    pub settings: Settings,
    pub items: Vec<Item>,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let Ok(text) = std::fs::read(path) else { return T::default() };
    serde_json::from_slice(&text).unwrap_or_else(|e| {
        eprintln!("{} could not be read: {e}", path.display());
        // Kept for a look, instead of being written over.
        let _ = std::fs::rename(path, path.with_extension("broken"));
        T::default()
    })
}

impl Store {
    pub fn open(dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(dir);
        let mut items: Vec<Item> = load(&dir.join("downloads.json"));
        // What ran when the app ended goes on.
        items.iter_mut().filter(|i| i.state == "active").for_each(|i| i.state = "queued".into());
        Self { dir: dir.into(), settings: load(&dir.join("settings.json")), items }
    }

    pub fn save_settings(&self) {
        self.write("settings.json", &self.settings);
    }

    pub fn save_items(&mut self) {
        let done = self.items.iter().filter(|i| !i.is_open()).count();
        let mut extra = done.saturating_sub(REMEMBERED);
        self.items.retain(|i| i.is_open() || extra == 0 || {
            extra -= 1;
            false
        });
        self.write("downloads.json", &self.items.iter().filter(|i| !i.private).collect::<Vec<_>>());
    }

    fn write(&self, name: &str, value: &impl Serialize) {
        let done = serde_json::to_vec(value).map_err(std::io::Error::other).and_then(|data| disk::replace(&self.dir.join(name), &data));
        if let Err(e) = done {
            eprintln!("{name} could not be saved: {e}");
        }
    }
}
