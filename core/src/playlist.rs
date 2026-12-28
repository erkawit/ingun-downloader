//! Reads HLS and DASH playlists into plain lists of pieces to fetch.

use crate::fail::{Fail, Result};
use roxmltree::{Document, Node};
use std::collections::HashMap;
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Video,
    Audio,
}

/// One quality of a video, as the user sees it.
#[derive(Clone, Debug)]
pub struct Variant {
    pub height: u32,
    /// Bits per second, sound included where the playlist says so.
    pub bandwidth: u64,
    pub video: Source,
    pub audio: Option<Source>,
}

#[derive(Clone, Debug)]
pub enum Source {
    /// An HLS playlist that still has to be read.
    Playlist(String),
    Pieces(Pieces),
}

#[derive(Clone, Debug, Default)]
pub struct Pieces {
    pub list: Vec<Piece>,
    /// When each group of pieces starts, in seconds. A new group has its own clock.
    pub groups: Vec<f64>,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub url: String,
    /// First and last byte.
    pub range: Option<(u64, u64)>,
    pub key: Option<Key>,
    pub seconds: f64,
    pub group: usize,
    /// The whole file is this one piece, however large it is.
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub url: String,
    pub iv: [u8; 16],
}

fn drm() -> Fail {
    Fail::new("drm", "the video is protected")
}

fn bad(what: &str) -> Fail {
    Fail::new("unsupported", what)
}

fn join(base: &Url, address: &str) -> Result<String> {
    let url = base.join(address.trim()).map_err(|e| Fail::new("address", e.to_string()))?;
    crate::http::web(url.as_str()).map(String::from)
}

pub fn is_hls(kind: &str, url: &Url, text: &[u8]) -> bool {
    text.trim_ascii_start().starts_with(b"#EXTM3U") || text.starts_with(b"\xef\xbb\xbf#EXTM3U") || text.is_empty() && (kind.ends_with("mpegurl") || url.path().to_ascii_lowercase().ends_with(".m3u8"))
}

pub fn is_dash(kind: &str, url: &Url) -> bool {
    kind == "application/dash+xml" || url.path().to_ascii_lowercase().ends_with(".mpd")
}

/// The attributes after the colon of an HLS tag.
fn attributes(text: &str) -> HashMap<&str, &str> {
    let mut found = HashMap::new();
    let mut rest = text;
    while let Some((name, after)) = rest.split_once('=') {
        let (value, next) = if let Some(quoted) = after.strip_prefix('"') {
            let (value, next) = quoted.split_once('"').unwrap_or((quoted, ""));
            (value, next.strip_prefix(',').unwrap_or(next))
        } else {
            after.split_once(',').unwrap_or((after, ""))
        };
        found.insert(name.trim(), value.trim());
        rest = next;
    }
    found
}

/// The qualities in an HLS playlist, the best first. A playlist without any is the video itself.
pub fn hls(text: &str, base: &Url) -> Result<Vec<Variant>> {
    let mut sounds: HashMap<&str, (bool, String)> = HashMap::new();
    let mut found = Vec::new();
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("#EXT-X-SESSION-KEY:") {
            check_key(&attributes(rest))?;
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA:") {
            let a = attributes(rest);
            // Without an address, the sound is in the video.
            if let (Some(&"AUDIO"), Some(group), Some(uri)) = (a.get("TYPE"), a.get("GROUP-ID"), a.get("URI")) {
                let main = a.get("DEFAULT") == Some(&"YES");
                if main && !sounds.get(group).is_some_and(|s| s.0) || !sounds.contains_key(group) {
                    sounds.insert(group, (main, join(base, uri)?));
                }
            }
        } else if let Some(rest) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let a = attributes(rest);
            let Some(uri) = lines.by_ref().find(|l| !l.is_empty() && !l.starts_with('#')) else { break };
            let height = a.get("RESOLUTION").and_then(|r| r.split_once('x')?.1.parse().ok()).unwrap_or(0);
            let bandwidth = a.get("AVERAGE-BANDWIDTH").or(a.get("BANDWIDTH")).and_then(|b| b.parse().ok()).unwrap_or(0);
            let video = join(base, uri)?;
            let audio = a.get("AUDIO").and_then(|g| sounds.get(g)).map(|(_, u)| u.clone()).filter(|u| *u != video);
            found.push(Variant { height, bandwidth, video: Source::Playlist(video), audio: audio.map(Source::Playlist) });
        }
    }
    if found.is_empty() {
        found.push(Variant { height: 0, bandwidth: 0, video: Source::Pieces(hls_pieces(text, base)?), audio: None });
    }
    Ok(tidy(found))
}

/// The best first, and each height only once: the same picture is often offered from several servers.
fn tidy(mut found: Vec<Variant>) -> Vec<Variant> {
    found.sort_by_key(|v| std::cmp::Reverse((v.height, v.bandwidth)));
    found.dedup_by(|next, last| next.height == last.height && next.height != 0 || next.bandwidth == last.bandwidth && next.height == last.height);
    found
}

/// Only keys that anyone who may watch gets as a plain file are used. The rest belongs to a protection system.
fn check_key(a: &HashMap<&str, &str>) -> Result<bool> {
    match a.get("METHOD") {
        None | Some(&"NONE") => Ok(false),
        Some(&"AES-128") if a.get("KEYFORMAT").is_none_or(|f| *f == "identity") && a.get("URI").is_some_and(|u| !u.starts_with("skd:")) => Ok(true),
        _ => Err(drm()),
    }
}

fn hex(text: &str) -> Option<[u8; 16]> {
    let digits = text.strip_prefix("0x").or(text.strip_prefix("0X"))?;
    Some(u128::from_str_radix(digits, 16).ok()?.to_be_bytes())
}

pub fn hls_pieces(text: &str, base: &Url) -> Result<Pieces> {
    let mut pieces = Pieces { groups: vec![0.0], ..Pieces::default() };
    let (mut number, mut seconds) = (0u128, 0.0f64);
    let mut key: Option<(String, Option<[u8; 16]>)> = None;
    let mut range = None;
    // Where the next range without a start begins, for each file.
    let mut ends: HashMap<String, u64> = HashMap::new();
    let mut ended = false;
    let mut place = |url: &str, text: Option<&str>| -> Result<Option<(u64, u64)>> {
        let Some(text) = text else { return Ok(None) };
        let (length, start) = text.split_once('@').map_or((text, None), |(l, s)| (l, Some(s)));
        let length: u64 = length.trim().parse().ok().filter(|l| *l > 0).ok_or_else(|| bad("a wrong range"))?;
        let start = start.map_or_else(|| Some(ends.get(url).copied().unwrap_or(0)), |s| s.trim().parse().ok()).ok_or_else(|| bad("a wrong range"))?;
        let end = start.checked_add(length).ok_or_else(|| bad("a wrong range"))?;
        ends.insert(url.into(), end);
        Ok(Some((start, end - 1)))
    };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(rest) = line.strip_prefix("#EXTINF:") {
            seconds = rest.split(',').next().and_then(|s| s.trim().parse().ok()).filter(|s: &f64| s.is_finite() && *s >= 0.0).unwrap_or(0.0);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            number = rest.trim().parse().unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            range = Some(rest);
        } else if let Some(rest) = line.strip_prefix("#EXT-X-KEY:") {
            let a = attributes(rest);
            key = if check_key(&a)? { Some((join(base, a["URI"])?, a.get("IV").and_then(|iv| hex(iv)))) } else { None };
        } else if let Some(rest) = line.strip_prefix("#EXT-X-MAP:") {
            let a = attributes(rest);
            let url = join(base, a.get("URI").ok_or_else(|| bad("a map without an address"))?)?;
            let range = place(&url, a.get("BYTERANGE").copied())?;
            let key = key.as_ref().map(|(url, iv)| Key { url: url.clone(), iv: iv.unwrap_or_default() });
            pieces.list.push(Piece { url, range, key, seconds: 0.0, group: pieces.groups.len() - 1, whole: false });
        } else if line == "#EXT-X-DISCONTINUITY" {
            if pieces.seconds > 0.0 {
                // A map that was already read belongs to the new group.
                let from = pieces.list.iter().rposition(|p| p.seconds > 0.0).map_or(0, |i| i + 1);
                pieces.groups.push(pieces.seconds);
                let group = pieces.groups.len() - 1;
                pieces.list[from..].iter_mut().for_each(|p| p.group = group);
            }
        } else if line == "#EXT-X-ENDLIST" {
            ended = true;
        } else if line.starts_with("#EXT-X-PLAYLIST-TYPE:VOD") {
            ended = true;
        } else if !line.starts_with('#') {
            let url = join(base, line)?;
            let range = place(&url, range.take())?;
            // Without a vector of its own, a piece uses its number.
            let key = key.as_ref().map(|(url, iv)| Key { url: url.clone(), iv: iv.unwrap_or(number.to_be_bytes()) });
            pieces.list.push(Piece { url, range, key, seconds, group: pieces.groups.len() - 1, whole: false });
            pieces.seconds += seconds;
            number += 1;
        }
    }
    if pieces.list.is_empty() {
        return Err(bad("an empty playlist"));
    }
    if !ended {
        return Err(Fail::new("live", "the broadcast is still running"));
    }
    Ok(pieces)
}

/// Seconds in a duration such as PT1H2M3.5S.
fn period(text: &str) -> Option<f64> {
    let (days, time) = text.strip_prefix('P')?.split_once('T').unwrap_or((text.strip_prefix('P')?, ""));
    let mut all = days.strip_suffix('D').and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0) * 86400.0;
    let mut number = String::new();
    for c in time.chars() {
        let unit = match c {
            'H' => 3600.0,
            'M' => 60.0,
            'S' => 1.0,
            _ => {
                number.push(c);
                continue;
            }
        };
        all += number.parse::<f64>().ok()? * unit;
        number.clear();
    }
    Some(all)
}

fn child<'a>(node: Node<'a, 'a>, name: &str) -> Option<Node<'a, 'a>> {
    node.children().find(|c| c.tag_name().name() == name)
}

fn number<T: std::str::FromStr>(node: Node, name: &str) -> Option<T> {
    node.attribute(name)?.parse().ok()
}

/// Fills $RepresentationID$, $Number%05d$ and the like in.
fn fill(template: &str, id: &str, bandwidth: u64, number: u64, time: u64) -> String {
    let mut text = String::new();
    for (i, part) in template.split('$').enumerate() {
        if i % 2 == 0 {
            text.push_str(part);
            continue;
        }
        let (name, width) = part.split_once('%').map_or((part, 0), |(n, f)| (n, f.trim_start_matches('0').trim_end_matches('d').parse().unwrap_or(0)));
        let width = usize::min(width, 32);
        match name {
            "" => text.push('$'),
            "RepresentationID" => text.push_str(id),
            "Number" => text.push_str(&format!("{number:0width$}")),
            "Time" => text.push_str(&format!("{time:0width$}")),
            "Bandwidth" => text.push_str(&format!("{bandwidth:0width$}")),
            _ => {}
        }
    }
    text
}

/// No sensible video has more pieces than this. A wrong playlist could ask for billions.
const MOST_PIECES: u64 = 200_000;

pub fn dash(text: &str, base: &Url) -> Result<Vec<Variant>> {
    let document = Document::parse(text).map_err(|e| bad(&e.to_string()))?;
    let root = document.root_element();
    if root.tag_name().name() != "MPD" {
        return Err(bad("not a DASH playlist"));
    }
    if root.descendants().any(|n| n.tag_name().name() == "ContentProtection") {
        return Err(drm());
    }
    if root.attribute("type") == Some("dynamic") {
        return Err(Fail::new("live", "the broadcast is still running"));
    }
    let mut periods = root.children().filter(|c| c.tag_name().name() == "Period");
    let period_node = periods.next().ok_or_else(|| bad("an empty playlist"))?;
    if periods.next().is_some() {
        return Err(bad("a playlist of several videos"));
    }
    let length = period_node.attribute("duration").or(root.attribute("mediaPresentationDuration")).and_then(period).unwrap_or(0.0);
    let base = base_of(period_node, &base_of(root, base)?)?;
    let (mut videos, mut sounds) = (Vec::new(), Vec::new());
    for set in period_node.children().filter(|c| c.tag_name().name() == "AdaptationSet") {
        let base = base_of(set, &base)?;
        for item in set.children().filter(|c| c.tag_name().name() == "Representation") {
            let of = |name| item.attribute(name).or(set.attribute(name)).unwrap_or_default();
            let mime = of("mimeType");
            let kind = match (set.attribute("contentType").unwrap_or_default(), mime.split('/').next().unwrap_or_default()) {
                ("video", _) | (_, "video") => Kind::Video,
                ("audio", _) | (_, "audio") => Kind::Audio,
                _ => continue,
            };
            // The parts are joined into an MP4, which the other format of the web does not fit in.
            if mime.ends_with("/webm") {
                continue;
            }
            let bandwidth = number(item, "bandwidth").unwrap_or(0);
            let pieces = dash_pieces(item, set, &base_of(item, &base)?, bandwidth, length)?;
            match kind {
                Kind::Video => videos.push((of("height").parse().unwrap_or(0), bandwidth, pieces)),
                Kind::Audio => sounds.push((bandwidth, pieces)),
            }
        }
    }
    let sound = sounds.into_iter().max_by_key(|s| s.0);
    if videos.is_empty() {
        let (bandwidth, pieces) = sound.ok_or_else(|| bad("no MP4 video in the playlist"))?;
        return Ok(vec![Variant { height: 0, bandwidth, video: Source::Pieces(pieces), audio: None }]);
    }
    let extra = sound.as_ref().map_or(0, |s| s.0);
    let audio = sound.map(|s| Source::Pieces(s.1));
    Ok(tidy(videos.into_iter().map(|(height, bandwidth, pieces)| Variant { height, bandwidth: bandwidth + extra, video: Source::Pieces(pieces), audio: audio.clone() }).collect()))
}

fn base_of(node: Node, base: &Url) -> Result<Url> {
    match child(node, "BaseURL").and_then(|b| b.text().map(str::to_owned)) {
        Some(text) => base.join(text.trim()).map_err(|e| Fail::new("address", e.to_string())),
        None => Ok(base.clone()),
    }
}

fn dash_pieces(item: Node, set: Node, base: &Url, bandwidth: u64, length: f64) -> Result<Pieces> {
    let mut pieces = Pieces { groups: vec![0.0], ..Pieces::default() };
    let mut add = |address: &str, range: Option<&str>, seconds: f64| -> Result<()> {
        let range = range.and_then(|r| r.split_once('-')).and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).filter(|(a, b)| a <= b);
        pieces.list.push(Piece { url: join(base, address)?, range, key: None, seconds, group: 0, whole: false });
        pieces.seconds += seconds;
        Ok(())
    };
    if let Some(template) = child(item, "SegmentTemplate").or(child(set, "SegmentTemplate")) {
        let shared = child(set, "SegmentTemplate");
        let of = |name| template.attribute(name).or(shared.and_then(|s| s.attribute(name)));
        let id = item.attribute("id").unwrap_or_default();
        let scale = of("timescale").and_then(|t| t.parse::<f64>().ok()).filter(|t| *t > 0.0).unwrap_or(1.0);
        let first: u64 = of("startNumber").and_then(|n| n.parse().ok()).unwrap_or(1);
        let media = of("media").ok_or_else(|| bad("a template without an address"))?;
        if let Some(start) = of("initialization") {
            add(&fill(start, id, bandwidth, 0, 0), None, 0.0)?;
        }
        if let Some(line) = child(template, "SegmentTimeline").or(shared.and_then(|s| child(s, "SegmentTimeline"))) {
            let (mut time, mut count) = (0u64, 0u64);
            let steps: Vec<Node> = line.children().filter(|c| c.tag_name().name() == "S").collect();
            for (i, step) in steps.iter().enumerate() {
                time = number(*step, "t").unwrap_or(time);
                let long: u64 = number(*step, "d").filter(|d| *d > 0).ok_or_else(|| bad("a step without a length"))?;
                let end = steps.get(i + 1).and_then(|n| number(*n, "t")).unwrap_or((length * scale) as u64 + of("presentationTimeOffset").and_then(|o| o.parse::<u64>().ok()).unwrap_or(0));
                let again = match number::<i64>(*step, "r").unwrap_or(0) {
                    // Until the next step, or the end.
                    ..0 => end.saturating_sub(time).div_ceil(long).max(1),
                    r => r as u64 + 1,
                };
                for _ in 0..again {
                    if count >= MOST_PIECES {
                        return Err(bad("too many pieces"));
                    }
                    add(&fill(media, id, bandwidth, first + count, time), None, long as f64 / scale)?;
                    time = time.saturating_add(long);
                    count += 1;
                }
            }
        } else {
            let long = of("duration").and_then(|d| d.parse::<f64>().ok()).filter(|d| *d > 0.0).ok_or_else(|| bad("pieces without a length"))? / scale;
            // A rounding error must not ask for one piece too many.
            let count = (length / long - 0.001).ceil().max(0.0) as u64;
            if count == 0 || count > MOST_PIECES {
                return Err(bad("the length is not known"));
            }
            for i in 0..count {
                add(&fill(media, id, bandwidth, first + i, (i as f64 * long * scale) as u64), None, long.min(length - i as f64 * long))?;
            }
        }
    } else if let Some(list) = child(item, "SegmentList").or(child(set, "SegmentList")) {
        let scale: f64 = number(list, "timescale").filter(|s| *s > 0.0).unwrap_or(1.0);
        let long = number::<f64>(list, "duration").unwrap_or(0.0) / scale;
        if let Some(start) = child(list, "Initialization") {
            add(start.attribute("sourceURL").unwrap_or_default(), start.attribute("range"), 0.0)?;
        }
        for segment in list.children().filter(|c| c.tag_name().name() == "SegmentURL") {
            add(segment.attribute("media").unwrap_or_default(), segment.attribute("mediaRange"), long.max(0.001))?;
        }
    } else {
        add("", None, length.max(0.001))?;
        pieces.list[0].whole = true;
    }
    if pieces.list.is_empty() { Err(bad("an empty playlist")) } else { Ok(pieces) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Url {
        Url::parse("https://a.example/v/main.m3u8?t=1").unwrap()
    }

    #[test]
    fn qualities_of_hls() {
        let found = hls("#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x, y\",DEFAULT=YES,URI=\"s.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=100,RESOLUTION=640x360,AUDIO=\"a\"\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=900,RESOLUTION=1920x1080,CODECS=\"avc1,mp4a\",AUDIO=\"a\"\n/high.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=800,RESOLUTION=1920x1080\nother.m3u8\n", &base()).unwrap();
        assert_eq!(found.iter().map(|v| v.height).collect::<Vec<_>>(), [1080, 360]);
        assert!(matches!(&found[0].video, Source::Playlist(u) if u == "https://a.example/high.m3u8"));
        assert!(matches!(&found[1].audio, Some(Source::Playlist(u)) if u == "https://a.example/v/s.m3u8"));
    }

    #[test]
    fn pieces_of_hls() {
        let text = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-MAP:URI=\"i.mp4\",BYTERANGE=\"10@0\"\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:4,\n#EXT-X-BYTERANGE:100@10\na.mp4\n#EXTINF:4,\n#EXT-X-BYTERANGE:50\na.mp4\n#EXT-X-KEY:METHOD=NONE\n#EXT-X-DISCONTINUITY\n#EXTINF:2.5,\nb.mp4\n#EXT-X-ENDLIST";
        let pieces = hls_pieces(text, &base()).unwrap();
        assert_eq!(pieces.list.iter().map(|p| p.range).collect::<Vec<_>>(), [Some((0, 9)), Some((10, 109)), Some((110, 159)), None]);
        assert_eq!(pieces.list[2].key.as_ref().unwrap().iv, 8u128.to_be_bytes());
        assert!(pieces.list[0].key.is_none() && pieces.list[3].key.is_none());
        assert_eq!((pieces.groups.as_slice(), pieces.list[3].group, pieces.seconds), ([0.0, 8.0].as_slice(), 1, 10.5));
    }

    #[test]
    fn what_cannot_be_loaded_is_refused() {
        let code = |text: &str| hls(text, &base()).unwrap_err().code;
        assert_eq!(code("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\"\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST"), "drm");
        assert_eq!(code("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\",KEYFORMAT=\"com.widevine\"\n#EXTINF:1,\na.ts\n#EXT-X-ENDLIST"), "drm");
        assert_eq!(code("#EXTM3U\n#EXTINF:1,\na.ts"), "live");
        assert_eq!(code("#EXTM3U\n#EXTINF:1,\nfile:///etc/passwd\n#EXT-X-ENDLIST"), "address");
        assert_eq!(dash("<MPD><Period><AdaptationSet><ContentProtection schemeIdUri='x'/></AdaptationSet></Period></MPD>", &base()).unwrap_err().code, "drm");
    }

    #[test]
    fn templates_of_dash() {
        let text = r#"<MPD mediaPresentationDuration="PT0H0M9.5S"><Period><BaseURL>x/</BaseURL>
            <AdaptationSet mimeType="video/mp4"><SegmentTemplate timescale="10" media="$RepresentationID$/$Number%03d$.m4s" initialization="$RepresentationID$/i.mp4" duration="40"/>
            <Representation id="v1" bandwidth="5" height="720"/><Representation id="v0" bandwidth="1" height="360"/></AdaptationSet>
            <AdaptationSet contentType="audio" mimeType="audio/mp4"><SegmentTemplate timescale="10" media="a$Time$$$.m4s"><SegmentTimeline><S t="5" d="40" r="1"/><S d="15"/></SegmentTimeline></SegmentTemplate><Representation id="a" bandwidth="2"/></AdaptationSet></Period></MPD>"#;
        let found = dash(text, &base()).unwrap();
        assert_eq!((found.len(), found[0].height, found[0].bandwidth), (2, 720, 7));
        let urls = |s: &Source| if let Source::Pieces(p) = s { p.list.iter().map(|p| p.url.rsplit_once("/x/").unwrap().1.to_owned()).collect::<Vec<_>>() } else { vec![] };
        assert_eq!(urls(&found[0].video), ["v1/i.mp4", "v1/001.m4s", "v1/002.m4s", "v1/003.m4s"]);
        assert_eq!(urls(found[0].audio.as_ref().unwrap()), ["a5$.m4s", "a45$.m4s", "a85$.m4s"]);
    }
}
