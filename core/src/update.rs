//! New versions of the app: what the latest one is, and fetching it. Putting it in place differs from system to system.
//!
//! The list and the files come from the project's releases over HTTPS, and a file is only used when its size and SHA-256
//! are those in the list.

use crate::http::{Client, Who};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES: &str = "https://github.com/erkawit/ingun-downloader/releases";
/// No update is larger than this, whatever the list says.
const LARGEST: u64 = 200 << 20;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

/// The latest release, as `package/update.py` describes it.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Release {
    pub version: String,
    pub date: String,
    /// What changed, by language.
    pub notes: Value,
    pub files: HashMap<String, Asset>,
}

fn number(version: &str) -> Option<[u32; 3]> {
    let parts: Vec<u32> = version.split('.').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    parts.try_into().ok()
}

impl Release {
    pub fn is_new(&self) -> bool {
        matches!((number(VERSION), number(&self.version)), (Some(own), Some(new)) if own < new)
    }

    /// The file for this kind of installation, if its description makes sense.
    pub fn asset(&self, kind: &str) -> Option<&Asset> {
        let plain = |n: &str| !n.is_empty() && !n.starts_with('.') && n.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
        self.files.get(kind).filter(|a| plain(&a.name) && (1..=LARGEST).contains(&a.size) && a.sha256.len() == 64)
    }
}

/// Where the releases are. Tests bring their own.
fn base() -> String {
    std::env::var("INGUN_UPDATES").ok().filter(|_| cfg!(feature = "testing")).unwrap_or_else(|| RELEASES.into())
}

pub fn page() -> String {
    format!("{RELEASES}/latest")
}

fn who() -> Who {
    Who::new("", "IngUn-Downloader", "", "")
}

fn other(e: impl ToString) -> io::Error {
    io::Error::other(e.to_string())
}

pub fn check(client: &Client) -> io::Result<Release> {
    let (_, _, text) = client.text(&format!("{}/latest/download/update.json", base()), &who(), 1 << 20).map_err(other)?;
    Ok(serde_json::from_str(&text)?)
}

/// Fetches the file of a release and says how many bytes there are.
pub fn load(client: &Client, folder: &Path, release: &Release, kind: &str, mut say: impl FnMut(u64)) -> io::Result<PathBuf> {
    let asset = release.asset(kind).ok_or_else(|| other("no file for this system"))?;
    let _ = fs::remove_dir_all(folder);
    fs::create_dir_all(folder)?;
    let part = folder.join("part");
    // The version is in the address, so a release made meanwhile cannot be mixed up with this one.
    let url = format!("{}/download/v{}/{}", base(), release.version, asset.name);
    let mut reply = client.get(&url, &who(), None, None).and_then(|r| r.ok()).map_err(other)?;
    let mut file = File::create(&part)?;
    let (mut size, mut block) = (0, vec![0; 64 * 1024]);
    loop {
        let read = reply.body.read(&mut block)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        if size > asset.size {
            return Err(other("the file is not the one in the list"));
        }
        file.write_all(&block[..read])?;
        say(size);
    }
    drop(file);
    verify(&mut File::open(&part)?, asset)?;
    let path = folder.join(&asset.name);
    fs::rename(part, &path)?;
    // Written last: the release counts as loaded once this is there.
    fs::write(folder.join("release.json"), serde_json::to_vec(release)?)?;
    Ok(path)
}

pub fn verify(file: &mut File, asset: &Asset) -> io::Result<()> {
    let mut hash = Sha256::new();
    let (mut size, mut block) = (0, vec![0; 64 * 1024]);
    while size <= asset.size {
        let read = file.read(&mut block)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        hash.update(&block[..read]);
    }
    let hash: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if size == asset.size && hash.eq_ignore_ascii_case(&asset.sha256) { Ok(()) } else { Err(other("the file is not the one in the list")) }
}

/// The release that was loaded before and still waits to be installed.
pub fn waiting(folder: &Path, kind: &str) -> Option<Release> {
    let release: Release = serde_json::from_slice(&fs::read(folder.join("release.json")).ok()?).ok()?;
    let there = release.is_new() && release.asset(kind).is_some_and(|a| folder.join(&a.name).metadata().is_ok_and(|m| m.len() == a.size));
    if !there {
        let _ = fs::remove_dir_all(folder);
    }
    there.then_some(release)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release { version: version.into(), ..Release::default() }
    }

    #[test]
    fn versions_are_compared_by_number() {
        assert!(release("99.0.0").is_new() && !release(VERSION).is_new() && !release("0.0.1").is_new());
        assert!(!release("newest").is_new() && !release("99.9").is_new() && !release("").is_new());
        assert!(number("0.9.0") < number("0.10.0"));
    }

    #[test]
    fn a_file_name_cannot_leave_the_folder() {
        let with = |name: &str| {
            let asset = Asset { name: name.into(), size: 5, sha256: "0".repeat(64) };
            Release { files: [("x".to_owned(), asset)].into(), ..Release::default() }.asset("x").is_some()
        };
        assert!(with("IngUn-Downloader-Setup-x64.exe"));
        assert!(!with("../setup.exe") && !with(r"a\b.exe") && !with("") && !with("..") && !with("a b"));
    }

    #[test]
    fn a_changed_file_is_refused() {
        let path = std::env::temp_dir().join(format!("ingun-update-{}", std::process::id()));
        fs::write(&path, "hello").unwrap();
        let mut asset = Asset { name: "a".into(), size: 5, sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824".into() };
        assert!(verify(&mut File::open(&path).unwrap(), &asset).is_ok());
        for text in ["hellO", "hello!"] {
            fs::write(&path, text).unwrap();
            assert!(verify(&mut File::open(&path).unwrap(), &asset).is_err());
        }
        asset.sha256.clear();
        assert!(verify(&mut File::open(&path).unwrap(), &asset).is_err());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn the_notes_belong_to_this_version() {
        let release: Release = serde_json::from_str(include_str!("../../package/release.json")).unwrap();
        assert_eq!(release.version, VERSION);
        assert!(["th", "en"].iter().all(|lang| release.notes[lang].as_array().is_some_and(|n| !n.is_empty())));
    }
}
