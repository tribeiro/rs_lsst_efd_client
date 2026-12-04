use std::fmt;

/// Errors raised while retrieving EFD credentials.
#[derive(Debug)]
pub enum EfdAuthError {
    /// No credentials are available for the requested alias.
    UnknownAlias(String),
    /// A credentials service returned an unexpected HTTP status.
    Http { url: String, status: u16 },
    /// Failure reading a local credentials/discovery file.
    Io(std::io::Error),
    /// Failure decoding a JSON document.
    Json(serde_json::Error),
    /// Failure performing an HTTP request.
    Request(reqwest::Error),
    /// Failure parsing an InfluxDB URL.
    Url(String),
}

impl fmt::Display for EfdAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EfdAuthError::UnknownAlias(alias) => write!(
                f,
                "No credentials available for {alias}. Try EfdAuth::list to get a list of available keys."
            ),
            EfdAuthError::Http { url, status } => {
                write!(f, "Server at {url} returned {status}.")
            }
            EfdAuthError::Io(err) => write!(f, "I/O error reading credentials: {err}"),
            EfdAuthError::Json(err) => write!(f, "Invalid credentials JSON: {err}"),
            EfdAuthError::Request(err) => write!(f, "Credentials request failed: {err}"),
            EfdAuthError::Url(msg) => write!(f, "Invalid InfluxDB URL: {msg}"),
        }
    }
}

impl std::error::Error for EfdAuthError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            EfdAuthError::Io(err) => Some(err),
            EfdAuthError::Json(err) => Some(err),
            EfdAuthError::Request(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for EfdAuthError {
    fn from(err: std::io::Error) -> Self {
        EfdAuthError::Io(err)
    }
}

impl From<serde_json::Error> for EfdAuthError {
    fn from(err: serde_json::Error) -> Self {
        EfdAuthError::Json(err)
    }
}

impl From<reqwest::Error> for EfdAuthError {
    fn from(err: reqwest::Error) -> Self {
        EfdAuthError::Request(err)
    }
}
