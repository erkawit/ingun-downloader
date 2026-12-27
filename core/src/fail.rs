//! What can go wrong, in terms that the interface has words for.

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub struct Fail {
    /// "network", "refused", "gone", "server", "busy", "disk", "changed", "drm", "live", "unsupported", "address" or "stopped".
    pub code: &'static str,
    pub detail: String,
}

pub type Result<T> = std::result::Result<T, Fail>;

impl Fail {
    pub fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self { code, detail: detail.into() }
    }

    /// Trying again later may help.
    pub fn may_pass(&self) -> bool {
        matches!(self.code, "network" | "server" | "busy")
    }

    /// What an answer of a server means for the file.
    pub fn status(status: u16) -> Self {
        let code = match status {
            401 | 403 | 407 => "refused",
            404 | 410 => "gone",
            408 | 425 | 429 | 503 => "busy",
            500.. => "server",
            _ => "refused",
        };
        Self::new(code, format!("HTTP {status}"))
    }

    pub fn disk(e: std::io::Error) -> Self {
        Self::new("disk", e.to_string())
    }
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl From<ureq::Error> for Fail {
    fn from(e: ureq::Error) -> Self {
        let code = if matches!(e, ureq::Error::BadUri(_)) { "address" } else { "network" };
        Self::new(code, e.to_string())
    }
}
