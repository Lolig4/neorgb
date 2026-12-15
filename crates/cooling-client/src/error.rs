use std::fmt;

/// Everything that can go wrong talking to the daemon.
#[derive(Debug)]
pub enum Error {
    /// Connection refused, timeout, malformed URL, unreadable response.
    Transport(String),
    /// The daemon answered with a non-2xx status. `body` is its text (often a JSON
    /// `{"error": "..."}`), `status` the HTTP code: 401 no/invalid credentials,
    /// 403 read-only token used for a write, 404 unknown uid, 429 login throttled.
    Status { status: u16, body: String },
    /// The response was 2xx but did not match the expected shape.
    Decode(serde_json::Error),
}

impl Error {
    /// True for HTTP 401 and 403.
    pub fn is_auth(&self) -> bool {
        matches!(
            self,
            Error::Status {
                status: 401 | 403,
                ..
            }
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Transport(m) => write!(f, "cannot reach coolercontrold: {m}"),
            Error::Status { status, body } => {
                write!(f, "coolercontrold returned HTTP {status}: {body}")
            }
            Error::Decode(e) => write!(f, "unexpected response from coolercontrold: {e}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Decode(e) => Some(e),
            _ => None,
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Decode(e)
    }
}

pub type Result<T> = std::result::Result<T, Error>;
