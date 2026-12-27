//! Finds the videos and music in the text of a web page.

use crate::{
    http::{Client, Who, web},
    names,
};
use std::collections::HashSet;
use url::Url;

const PAGE: u64 = 8 << 20;
const MOST_FRAMES: usize = 6;
const MOST_FOUND: usize = 40;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub url: String,
    /// "stream" for a playlist, otherwise "video" or "music".
    pub kind: &'static str,
}

/// Undoes the ways in which pages write addresses inside of scripts and attributes.
fn plain(text: &str) -> String {
    text.replace("\\/", "/").replace("\\u002F", "/").replace("\\u002f", "/").replace("\\u0026", "&").replace("&amp;", "&").replace("&#x2F;", "/").replace("&#47;", "/").replace("&quot;", "\"")
}

fn kind(url: &Url) -> Option<&'static str> {
    let name = url.path().rsplit('/').next().unwrap_or_default();
    match names::ending(name).as_str() {
        "m3u8" | "mpd" => Some("stream"),
        // Pieces of a stream and programs in TypeScript.
        "ts" => None,
        _ => Some(names::category(name)).filter(|c| matches!(*c, "video" | "music")),
    }
}

/// The value of an attribute in a tag.
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(name).map(|i| from + i) {
        from = at + name.len();
        let before = lower[..at].chars().next_back()?;
        let rest = tag[from..].trim_start();
        if let (true, Some(value)) = (before.is_whitespace() || before == '"' || before == '\'', rest.strip_prefix('=')) {
            let value = value.trim_start();
            return match value.chars().next()? {
                quote @ ('"' | '\'') => value[1..].split(quote).next(),
                _ => value.split(|c: char| c.is_whitespace() || c == '>').next(),
            };
        }
    }
    None
}

fn tags<'a>(text: &'a str, name: &'a str) -> impl Iterator<Item = &'a str> {
    text.match_indices('<').filter_map(move |(i, _)| {
        let rest = &text[i + 1..];
        let head = rest.get(..name.len())?;
        (head.eq_ignore_ascii_case(name) && rest[name.len()..].starts_with(|c: char| c.is_whitespace() || c == '>')).then(|| rest.split('>').next().unwrap_or(rest))
    })
}

/// What a page shows, and the pages inside of it.
pub fn read(text: &str, base: &Url) -> (Vec<Found>, Vec<String>) {
    let text = plain(text);
    let mut found: Vec<Found> = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |address: &str, known: Option<&'static str>| {
        let Some(url) = base.join(address.trim()).ok().and_then(|u| web(u.as_str()).ok()) else { return };
        if let Some(kind) = kind(&url).or(known)
            && found.len() < MOST_FOUND
            && seen.insert(url.to_string())
        {
            found.push(Found { url: url.into(), kind });
        }
    };
    for (tag, usual) in [("video", "video"), ("audio", "music"), ("source", "video")] {
        for tag in tags(&text, tag) {
            // A source of a picture is not a video.
            let known = match attribute(tag, "type") {
                Some(t) if t.starts_with("audio/") => Some("music"),
                Some(t) if t.ends_with("mpegurl") || t.contains("dash+xml") || t.contains("mpegURL") => Some("stream"),
                Some(t) if t.starts_with("video/") => Some("video"),
                None if !tag.starts_with("source") => Some(usual),
                _ => None,
            };
            if let Some(src) = attribute(tag, "src").filter(|s| !s.is_empty()) {
                add(src, known);
            }
        }
    }
    for tag in tags(&text, "meta") {
        let name = attribute(tag, "property").or(attribute(tag, "name")).unwrap_or_default();
        // These may also name a page with a player, so only the ending counts.
        if matches!(name, "og:video" | "og:video:url" | "og:video:secure_url" | "og:audio" | "twitter:player:stream")
            && let Some(content) = attribute(tag, "content")
        {
            add(content, None);
        }
    }
    // Everything else that looks like an address of a video, in scripts and data.
    for piece in text.split(['"', '\'', '`', '<', '>', ' ', '\n', '\t', ')', '(', '\\']) {
        if piece.len() < 4096 && (piece.starts_with("http://") || piece.starts_with("https://") || piece.starts_with('/')) {
            add(piece, None);
        }
    }
    let frames = tags(&text, "iframe").filter_map(|t| attribute(t, "src").or(attribute(t, "data-src"))).filter_map(|s| base.join(s.trim()).ok()).filter(|u| web(u.as_str()).is_ok()).map(String::from).take(MOST_FRAMES).collect();
    // A playlist has every quality, so it is the best choice.
    found.sort_by_key(|f| f.kind != "stream");
    (found, frames)
}

pub fn title(text: &str) -> String {
    let title = tags(text, "title").next().and_then(|t| text[t.as_ptr() as usize - text.as_ptr() as usize + t.len()..].strip_prefix('>')).and_then(|t| t.split('<').next()).unwrap_or_default();
    let title = title.replace("&amp;", "&").replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">");
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Looks into the frames of a page too, where most players are. Says which page showed each video.
pub fn page(client: &Client, who: &Who, text: &str, base: &Url) -> Vec<(Found, String)> {
    let (found, frames) = read(text, base);
    let mut all: Vec<(Found, String)> = found.into_iter().map(|f| (f, base.to_string())).collect();
    for frame in frames {
        let inside = Who::new(base.as_str(), &who.user_agent, "", &frame);
        if let Ok((url, kind, text)) = client.text(&frame, &inside, PAGE)
            && kind.contains("html")
        {
            all.extend(read(&text, &url).0.into_iter().map(|f| (f, url.to_string())));
        }
    }
    let mut seen = HashSet::new();
    all.retain(|(f, _)| seen.insert(f.url.clone()));
    all.sort_by_key(|(f, _)| f.kind != "stream");
    all.truncate(MOST_FOUND);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn videos_in_a_page() {
        let page = r#"<title>A &amp; B
            film</title><video poster=x.jpg src='/a.mp4'></video><picture><source srcset="x.webp" type="image/webp"></picture>
            <video><source src="live/i.m3u8?x=1&amp;y=2" type="application/x-mpegURL"></video><iframe src="//p.example/e/1"></iframe>
            <meta property="og:video" content="https://p.example/player.html"><audio src="/listen?id=3"></audio>
            <script>x={"file":"https:\/\/c.example\/v\/master.m3u8?t=1\u0026e=2","n":"/not/this.js"}</script>"#;
        let (found, frames) = read(page, &Url::parse("https://a.example/w/1").unwrap());
        let urls: Vec<_> = found.iter().map(|f| (f.url.as_str(), f.kind)).collect();
        assert_eq!(urls, [("https://a.example/w/live/i.m3u8?x=1&y=2", "stream"), ("https://c.example/v/master.m3u8?t=1&e=2", "stream"), ("https://a.example/a.mp4", "video"), ("https://a.example/listen?id=3", "music")]);
        assert_eq!(frames, ["https://p.example/e/1"]);
        assert_eq!(title(page), "A & B film");
    }
}
