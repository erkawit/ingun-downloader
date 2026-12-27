//! Names and kinds of files.

use percent_encoding::percent_decode_str;
use std::path::{Path, PathBuf};
use url::Url;

/// The end of the name of a file that is not complete yet.
pub const PART: &str = ".ingundl";

const ENDINGS: [(&str, &str); 5] = [
    ("video", "3g2 3gp asf avi divx f4v flv m2ts m4v mkv mov mp4 mpeg mpg mts ogv rm rmvb ts vob webm wmv m3u8 mpd"),
    ("music", "aac ac3 aif aiff alac amr ape flac m4a m4b mid mka mp2 mp3 oga ogg opus wav weba wma"),
    ("document", "csv doc docx epub htm html key md mobi numbers odp ods odt pages pdf ppt pptx rtf txt xls xlsx xml json srt"),
    ("program", "apk apks appimage bat bin deb dmg exe flatpak img ipa iso jar msi msix pkg rpm run sh snap xapk"),
    ("archive", "001 7z arj bz2 cab gz ingun lz lzh lzma rar tar tbz2 tgz txz xz z zip zst"),
];
const PICTURES: &str = "ai avif bmp gif heic ico jpeg jpg png psd raw svg tif tiff webp";

const TYPES: [(&str, &str); 39] = [
    ("application/epub+zip", "epub"), ("application/gzip", "gz"), ("application/java-archive", "jar"), ("application/json", "json"),
    ("application/msword", "doc"), ("application/pdf", "pdf"), ("application/rtf", "rtf"), ("application/vnd.android.package-archive", "apk"),
    ("application/vnd.ms-excel", "xls"), ("application/vnd.ms-powerpoint", "ppt"), ("application/vnd.rar", "rar"),
    ("application/vnd.openxmlformats-officedocument.presentationml.presentation", "pptx"),
    ("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx"),
    ("application/vnd.openxmlformats-officedocument.wordprocessingml.document", "docx"),
    ("application/x-7z-compressed", "7z"), ("application/x-apple-diskimage", "dmg"), ("application/x-bittorrent", "torrent"),
    ("application/x-msdownload", "exe"), ("application/x-rar-compressed", "rar"), ("application/x-tar", "tar"),
    ("application/x-zip-compressed", "zip"), ("application/zip", "zip"), ("audio/aac", "aac"), ("audio/flac", "flac"), ("audio/mp4", "m4a"),
    ("audio/mpeg", "mp3"), ("audio/ogg", "ogg"), ("audio/wav", "wav"), ("image/gif", "gif"), ("image/jpeg", "jpg"), ("image/png", "png"),
    ("image/svg+xml", "svg"), ("image/webp", "webp"), ("text/csv", "csv"), ("text/html", "html"), ("text/plain", "txt"), ("video/mp4", "mp4"),
    ("video/quicktime", "mov"), ("video/webm", "webm"),
];

pub fn ending(name: &str) -> String {
    name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// "video", "music", "document", "program", "archive", "picture" or "other".
pub fn category(name: &str) -> &'static str {
    let ending = ending(name);
    let has = |list: &str| list.split(' ').any(|e| e == ending);
    if has(PICTURES) {
        return "picture";
    }
    ENDINGS.iter().find(|(_, list)| has(list)).map_or("other", |(kind, _)| kind)
}

fn from_type(kind: &str) -> Option<&'static str> {
    TYPES.iter().find(|(t, _)| *t == kind).map(|(_, e)| *e)
}

/// A name that every system accepts and that stays in its folder.
pub fn clean(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { '_' } else { c })
        // These turn the visible order of letters around, which can hide the real ending.
        .filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let name = name.trim().trim_start_matches('.').trim_end_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or_default().trim().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    let name = if device { format!("_{name}") } else { name.to_owned() };
    shorten(&name, 180)
}

/// Cuts the part before the ending, because file systems limit the bytes of a name.
fn shorten(name: &str, most: usize) -> String {
    if name.len() <= most {
        return name.into();
    }
    let ending = ending(name);
    let ending = if ending.is_empty() || ending.len() > 12 { String::new() } else { format!(".{}", &name[name.len() - ending.len()..]) };
    let mut cut = most - ending.len();
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{ending}", name[..cut].trim_end())
}

/// The name in a Content-Disposition header.
fn from_header(header: &str) -> Option<String> {
    let mut plain = None;
    let mut rest = header;
    while let Some(at) = rest.find(';') {
        rest = rest[at + 1..].trim_start();
        let Some((key, value)) = rest.split_once('=') else { break };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim_start();
        let (text, end) = if let Some(quoted) = value.strip_prefix('"') {
            let mut text = String::new();
            let (mut escaped, mut length) = (false, quoted.len());
            for (i, c) in quoted.char_indices() {
                match c {
                    _ if escaped => (text.push(c), escaped = false).1,
                    '\\' => escaped = true,
                    '"' => {
                        length = i + 1;
                        break;
                    }
                    _ => text.push(c),
                }
            }
            (text, &quoted[length.min(quoted.len())..])
        } else {
            let end = value.find(';').unwrap_or(value.len());
            (value[..end].trim().to_owned(), &value[end..])
        };
        if key == "filename*"
            && let Some((charset, name)) = text.split_once('\'').and_then(|(c, r)| Some((c, r.split_once('\'')?.1)))
        {
            let bytes: Vec<u8> = percent_decode_str(name).collect();
            return Some(if charset.eq_ignore_ascii_case("iso-8859-1") { bytes.iter().map(|b| *b as char).collect() } else { String::from_utf8_lossy(&bytes).into_owned() });
        }
        if key == "filename" {
            plain = Some(percent_decode_str(&text).decode_utf8().map(|t| t.into_owned()).unwrap_or(text));
        }
        rest = end;
    }
    plain.filter(|n| !n.is_empty())
}

fn from_url(url: &Url) -> String {
    let last = url.path_segments().and_then(|mut s| s.next_back()).unwrap_or_default();
    percent_decode_str(last).decode_utf8_lossy().into_owned()
}

/// The best name for a file. `known` is what the browser or the user calls it.
pub fn of(known: &str, disposition: Option<&str>, url: &Url, kind: &str) -> String {
    let candidates = [known.to_owned(), disposition.and_then(from_header).unwrap_or_default(), from_url(url)];
    let better = from_type(kind);
    let Some(name) = candidates.iter().map(|n| clean(n)).find(|n| !n.is_empty()) else {
        let host = clean(url.host_str().unwrap_or("download"));
        return better.map_or(host.clone(), |b| format!("{host}.{b}"));
    };
    let ending = ending(&name);
    // Addresses such as /download.php say nothing about the file.
    let program = matches!(ending.as_str(), "php" | "asp" | "aspx" | "jsp" | "cgi");
    let none = ending.is_empty() || ending.len() > 8 || ending.contains(' ');
    match better {
        Some(better) if program => format!("{}.{better}", &name[..name.len() - ending.len() - 1]),
        Some(better) if none => format!("{name}.{better}"),
        _ => name,
    }
}

pub fn part(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(PART);
    name.into()
}

/// A path that neither a file nor an unfinished download has.
pub fn free(folder: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let is_free = |p: &Path| !p.exists() && !part(p).exists() && !taken(p);
    let first = folder.join(name);
    if is_free(&first) {
        return first;
    }
    let ending = ending(name);
    let mut stem = if ending.is_empty() { name } else { &name[..name.len() - ending.len() - 1] };
    let mut tail = &name[stem.len()..];
    if stem.to_ascii_lowercase().ends_with(".tar") {
        stem = &stem[..stem.len() - 4];
        tail = &name[stem.len()..];
    }
    (1..).map(|n| folder.join(format!("{stem} ({n}){tail}"))).find(|p| is_free(p)).unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(known: &str, header: Option<&str>, url: &str, kind: &str) -> String {
        of(known, header, &Url::parse(url).unwrap(), kind)
    }

    #[test]
    fn names_come_from_the_best_source() {
        assert_eq!(name("", None, "https://a.example/x/%E0%B8%81.zip?y=1", ""), "ก.zip");
        assert_eq!(name("", Some("attachment; filename=\"a \\\"b\\\".pdf\""), "https://a.example/d", ""), "a _b_.pdf");
        assert_eq!(name("", Some("attachment; filename=x.txt; filename*=UTF-8''%E0%B8%81.txt"), "https://a.example/d", ""), "ก.txt");
        assert_eq!(name("mine.zip", Some("attachment; filename=x.zip"), "https://a.example/d", ""), "mine.zip");
        assert_eq!(name("", None, "https://a.example/get.php?id=4", "application/pdf"), "get.pdf");
        assert_eq!(name("", None, "https://a.example/", "text/html"), "a.example.html");
        assert_eq!(name("", None, "https://a.example/v1.2", "application/zip"), "v1.2");
    }

    #[test]
    fn names_stay_in_their_folder() {
        assert_eq!(clean("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(clean("..\\a.exe"), "_a.exe");
        assert_eq!(clean("con.txt"), "_con.txt");
        assert_eq!(clean("photo\u{202e}gpj.exe"), "photogpj.exe");
        assert_eq!(clean(" a. "), "a");
        let long = clean(&format!("{}.mp4", "ก".repeat(200)));
        assert!(long.len() <= 180 && long.ends_with(".mp4"));
    }

    #[test]
    fn existing_files_are_kept() {
        let dir = std::env::temp_dir().join(format!("ingun-names-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.tar.gz"), "").unwrap();
        std::fs::write(dir.join("b.zip.ingundl"), "").unwrap();
        assert_eq!(free(&dir, "a.tar.gz", |_| false), dir.join("a (1).tar.gz"));
        assert_eq!(free(&dir, "b.zip", |p| p.ends_with("b (1).zip")), dir.join("b (2).zip"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn kinds() {
        assert_eq!((category("a.MP4"), category("a.tar.gz"), category("x"), category("a.jpg")), ("video", "archive", "other", "picture"));
    }
}
