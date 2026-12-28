//! Requests as a browser would make them: with its name, the page it came from, and cookies only for the host they are for.

use crate::fail::{Fail, Result};
use std::{io::Read, time::Duration};
use ureq::{
    Agent, Proxy,
    tls::{RootCerts, TlsConfig},
};
use url::Url;

/// Used when no browser says who it is. Many servers refuse unknown programs.
#[cfg(target_os = "android")]
const USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Mobile Safari/537.36";
#[cfg(target_os = "macos")]
const USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
#[cfg(not(any(target_os = "android", target_os = "macos")))]
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
const MOST_REDIRECTS: usize = 10;

/// Who asks. The cookie is never written to the disk.
#[derive(Clone, Default)]
pub struct Who {
    pub referrer: String,
    pub user_agent: String,
    cookie: String,
    /// The host the cookie is for, and whether it came over https.
    owner: Option<(String, bool)>,
}

impl Who {
    pub fn new(referrer: &str, user_agent: &str, cookie: &str, url: &str) -> Self {
        // A line break would start a header of its own.
        let clean = |text: &str| text.chars().filter(|c| !c.is_control()).collect::<String>();
        let owner = Url::parse(url).ok().and_then(|u| Some((u.host_str()?.to_owned(), u.scheme() == "https")));
        Self { referrer: clean(referrer), user_agent: clean(user_agent), cookie: clean(cookie), owner }
    }

    fn cookie_for(&self, url: &Url) -> Option<&str> {
        let (host, secure) = self.owner.as_ref()?;
        let fits = !self.cookie.is_empty() && url.host_str() == Some(host) && (!secure || url.scheme() == "https");
        fits.then_some(self.cookie.as_str())
    }

    fn referrer_for(&self, url: &Url) -> Option<&str> {
        let fits = self.referrer.starts_with("http") && !(self.referrer.starts_with("https:") && url.scheme() == "http");
        fits.then_some(self.referrer.as_str())
    }
}

#[derive(Clone)]
pub struct Client {
    agent: Agent,
}

pub struct Reply {
    pub status: u16,
    /// The address after redirects.
    pub url: Url,
    headers: ureq::http::HeaderMap,
    pub body: Box<dyn Read + Send>,
}

impl Client {
    /// `proxy` is empty for the one that the system names, if any.
    pub fn new(proxy: &str) -> Self {
        let roots = if cfg!(target_os = "android") { RootCerts::WebPki } else { RootCerts::PlatformVerifier };
        let proxy = if proxy.is_empty() { Proxy::try_from_env() } else { Proxy::new(proxy).ok() };
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(proxy)
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .timeout_per_write(Some(Duration::from_secs(30)))
            .max_idle_connections_per_host(16)
            .tls_config(TlsConfig::builder().root_certs(roots).build())
            .build()
            .new_agent();
        Self { agent }
    }

    /// Ends every transfer of this client at once.
    pub fn stop(&self) {
        self.agent.clone().shutdown();
    }

    /// Asks for an address, or for the bytes from the first to the last one of a range.
    pub fn get(&self, url: &str, who: &Who, range: Option<(u64, Option<u64>)>, only_if: Option<&str>) -> Result<Reply> {
        let mut url = web(url)?;
        for _ in 0..MOST_REDIRECTS {
            let mut request = self
                .agent
                .get(url.as_str())
                .header("User-Agent", if who.user_agent.is_empty() { USER_AGENT } else { &who.user_agent })
                .header("Accept", "*/*")
                .header("Accept-Language", "th,en;q=0.8")
                .header("Accept-Encoding", "identity");
            if let Some(referrer) = who.referrer_for(&url) {
                request = request.header("Referer", referrer);
            }
            if let Some(cookie) = who.cookie_for(&url) {
                request = request.header("Cookie", cookie);
            }
            if let Some((first, last)) = range {
                request = request.header("Range", format!("bytes={first}-{}", last.map(|l| l.to_string()).unwrap_or_default()));
                if let Some(mark) = only_if {
                    request = request.header("If-Range", mark);
                }
            }
            let answer = request.call()?;
            let status = answer.status().as_u16();
            let (parts, body) = answer.into_parts();
            if let (301 | 302 | 303 | 307 | 308, Some(next)) = (status, parts.headers.get("location")) {
                // Servers send addresses in raw UTF-8 too, which is not allowed but common.
                let next = String::from_utf8_lossy(next.as_bytes()).into_owned();
                let next = url.join(&next).map_err(|e| Fail::new("address", e.to_string()))?;
                url = web(next.as_str())?;
                continue;
            }
            return Ok(Reply { status, url, headers: parts.headers, body: Box::new(body.into_reader()) });
        }
        Err(Fail::new("refused", "too many redirects"))
    }

    /// A whole small answer, such as a playlist or a page.
    pub fn text(&self, url: &str, who: &Who, most: u64) -> Result<(Url, String, String)> {
        let reply = self.get(url, who, None, None)?.ok()?;
        let kind = reply.kind();
        let (url, bytes) = (reply.url.clone(), reply.bytes(most)?);
        Ok((url, kind, String::from_utf8_lossy(&bytes).into_owned()))
    }
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<String> {
        Some(String::from_utf8_lossy(self.headers.get(name)?.as_bytes()).into_owned())
    }

    /// The type without its parameters.
    pub fn kind(&self) -> String {
        self.header("content-type").unwrap_or_default().split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
    }

    pub fn ok(self) -> Result<Self> {
        if (200..300).contains(&self.status) { Ok(self) } else { Err(Fail::status(self.status)) }
    }

    /// The size of the whole file, and where this part of it begins.
    pub fn extent(&self) -> (Option<u64>, u64) {
        if self.status == 206 {
            let range = self.header("content-range").unwrap_or_default();
            let (part, all) = range.trim_start_matches("bytes").trim().split_once('/').unwrap_or_default();
            let first = part.split('-').next().and_then(|f| f.trim().parse().ok()).unwrap_or(0);
            return (all.trim().parse().ok(), first);
        }
        // The length of a compressed answer is not the length of the file.
        let plain = self.header("content-encoding").is_none_or(|e| e.eq_ignore_ascii_case("identity"));
        (self.header("content-length").filter(|_| plain).and_then(|l| l.trim().parse().ok()), 0)
    }

    /// Names this version of the file, for asking later whether it is still the same.
    pub fn mark(&self) -> String {
        self.header("etag").filter(|e| !e.starts_with("W/")).or_else(|| self.header("last-modified")).unwrap_or_default()
    }

    pub fn bytes(mut self, most: u64) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        (&mut self.body).take(most + 1).read_to_end(&mut all).map_err(|e| Fail::new("network", e.to_string()))?;
        if all.len() as u64 > most { Err(Fail::new("unsupported", "the answer is too large")) } else { Ok(all) }
    }
}

pub fn web(url: &str) -> Result<Url> {
    let mut url = Url::parse(url.trim()).map_err(|e| Fail::new("address", e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(Fail::new("address", "not a web address"));
    }
    url.set_fragment(None);
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookies_stay_with_their_host() {
        let who = Who::new("https://a.example/page", "", "k=1\r\nX: y", "https://a.example/f");
        let url = |u: &str| Url::parse(u).unwrap();
        assert_eq!(who.cookie_for(&url("https://a.example/other")), Some("k=1X: y"));
        assert_eq!(who.cookie_for(&url("https://b.a.example/f")), None);
        assert_eq!(who.cookie_for(&url("http://a.example/f")), None);
        assert_eq!(who.referrer_for(&url("http://a.example/f")), None);
        assert!(who.referrer_for(&url("https://b.example/f")).is_some());
    }

    #[test]
    fn only_web_addresses() {
        assert!(web("https://a.example/ไฟล์.zip#x").is_ok_and(|u| u.fragment().is_none()));
        assert!(web("file:///etc/passwd").is_err() && web("ingun:x").is_err() && web("hello").is_err());
    }
}
