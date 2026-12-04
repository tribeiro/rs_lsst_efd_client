//! Retrieve connection credentials for the LSST Engineering Facilities
//! Database (EFD), mirroring the authentication logic of the Python
//! `lsst-efd-client` package (`NotebookAuth`).
//!
//! Credentials are looked up in the following order:
//!
//! 1. RSP Repertoire service discovery. Used when the discovery file
//!    (`/etc/nublado/discovery/v1.json` by default) exists and an access
//!    token is available (explicitly or via the `ACCESS_TOKEN` environment
//!    variable).
//! 2. A local JSON file pointed to by the `EFDAUTH` environment variable,
//!    containing the response of the Repertoire `/discovery/influxdb`
//!    endpoint.
//! 3. The (deprecated) Segwarides web service.
//!
//! If a source is available but does not know the requested alias, an
//! [`EfdAuthError::UnknownAlias`] error is returned and the remaining
//! sources are not consulted.

mod error;

use std::collections::BTreeMap;
use std::env;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserialize as _, Deserializer};
use serde_derive::Deserialize;

pub use error::EfdAuthError;

/// Default Segwarides credentials service endpoint.
pub const DEFAULT_SEGWARIDES_ENDPOINT: &str = "https://roundtable.lsst.codes/segwarides/";
/// Default location of the RSP (Nublado) service discovery file.
pub const DEFAULT_DISCOVERY_PATH: &str = "/etc/nublado/discovery/v1.json";
/// Environment variable pointing to a local InfluxDB credentials file.
pub const EFDAUTH_ENV: &str = "EFDAUTH";
/// Environment variable holding a Gafaelfawr access token.
pub const ACCESS_TOKEN_ENV: &str = "ACCESS_TOKEN";

/// Where to look for EFD credentials.
///
/// [`EfdAuthConfig::from_env`] (used by [`EfdAuth::new`]) fills `token`
/// and `efdauth_path` from the `ACCESS_TOKEN` and `EFDAUTH` environment
/// variables. [`EfdAuthConfig::default`] does not read the environment.
#[derive(Debug, Clone)]
pub struct EfdAuthConfig {
    /// Segwarides service endpoint.
    pub segwarides_endpoint: String,
    /// Path of the RSP service discovery file.
    pub discovery_path: PathBuf,
    /// Gafaelfawr token used to request credentials from Repertoire.
    pub token: Option<String>,
    /// Path of a local JSON file mapping aliases to InfluxDB credentials.
    pub efdauth_path: Option<PathBuf>,
}

impl Default for EfdAuthConfig {
    fn default() -> Self {
        EfdAuthConfig {
            segwarides_endpoint: DEFAULT_SEGWARIDES_ENDPOINT.to_string(),
            discovery_path: PathBuf::from(DEFAULT_DISCOVERY_PATH),
            token: None,
            efdauth_path: None,
        }
    }
}

impl EfdAuthConfig {
    /// Default configuration with `token` and `efdauth_path` taken from the
    /// `ACCESS_TOKEN` and `EFDAUTH` environment variables.
    pub fn from_env() -> Self {
        EfdAuthConfig {
            token: non_empty_env(ACCESS_TOKEN_ENV),
            efdauth_path: non_empty_env(EFDAUTH_ENV).map(PathBuf::from),
            ..Default::default()
        }
    }

    /// Use an explicit access token for Repertoire discovery.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(token.into());
        self
    }

    /// Use an explicit local credentials file.
    pub fn with_efdauth_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.efdauth_path = Some(path.into());
        self
    }

    /// Use a different discovery file location.
    pub fn with_discovery_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.discovery_path = path.into();
        self
    }

    /// Use a different Segwarides endpoint.
    pub fn with_segwarides_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.segwarides_endpoint = endpoint.into();
        self
    }

    fn segwarides_url(&self, suffix: &str) -> String {
        let base = self.segwarides_endpoint.trim_end_matches('/');
        format!("{base}/{suffix}")
    }
}

fn non_empty_env(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

/// Connection information for an EFD InfluxDB instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EfdAuth {
    host: String,
    schema_registry: String,
    port: u16,
    username: String,
    password: String,
    path: String,
    database: Option<String>,
}

/// Credentials as returned by Repertoire or stored in an EFDAUTH file.
#[derive(Deserialize, Debug)]
struct InfluxDbCreds {
    url: String,
    username: String,
    password: String,
    schema_registry: String,
    #[serde(default)]
    database: Option<String>,
}

/// Credentials as returned by Segwarides.
#[derive(Deserialize, Debug)]
struct SegwaridesCreds {
    host: String,
    schema_registry: String,
    #[serde(deserialize_with = "port_from_str_or_int")]
    port: u16,
    username: String,
    password: String,
    path: String,
}

fn port_from_str_or_int<'de, D>(deserializer: D) -> Result<u16, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Port {
        Int(u16),
        Str(String),
    }
    match Port::deserialize(deserializer)? {
        Port::Int(port) => Ok(port),
        Port::Str(s) if s.trim().is_empty() => Ok(443),
        Port::Str(s) => s.trim().parse().map_err(de::Error::custom),
    }
}

/// Entry of the `influxdb_databases` section of the discovery file.
#[derive(Deserialize, Debug)]
struct DiscoveryEntry {
    credentials_url: String,
}

#[derive(Deserialize, Debug, Default)]
struct Discovery {
    #[serde(default)]
    influxdb_databases: BTreeMap<String, DiscoveryEntry>,
}

/// Make sure a URL path starts and ends with a `/`.
fn normalize_path(path: &str) -> String {
    let trimmed = path.trim_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        format!("/{trimmed}/")
    }
}

impl TryFrom<InfluxDbCreds> for EfdAuth {
    type Error = EfdAuthError;

    fn try_from(creds: InfluxDbCreds) -> Result<Self, Self::Error> {
        let url = url::Url::parse(&creds.url)
            .map_err(|err| EfdAuthError::Url(format!("{}: {err}", creds.url)))?;
        let host = url
            .host_str()
            .ok_or_else(|| EfdAuthError::Url(format!("{}: missing host", creds.url)))?
            .to_string();
        Ok(EfdAuth {
            host,
            schema_registry: creds.schema_registry,
            port: url.port_or_known_default().unwrap_or(443),
            username: creds.username,
            password: creds.password,
            path: normalize_path(url.path()),
            database: creds.database,
        })
    }
}

impl From<SegwaridesCreds> for EfdAuth {
    fn from(creds: SegwaridesCreds) -> Self {
        EfdAuth {
            host: creds.host,
            schema_registry: creds.schema_registry,
            port: creds.port,
            username: creds.username,
            password: creds.password,
            path: normalize_path(&creds.path),
            database: None,
        }
    }
}

/// Read the discovery file, if present.
fn read_discovery(path: &Path) -> Result<Option<Discovery>, EfdAuthError> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.into()),
    }
}

/// Return the credentials URL and token to use for Repertoire discovery,
/// or `None` if discovery is not available.
fn discovery_request(
    alias: &str,
    config: &EfdAuthConfig,
) -> Result<Option<(String, String)>, EfdAuthError> {
    let Some(token) = config.token.clone() else {
        return Ok(None);
    };
    let Some(discovery) = read_discovery(&config.discovery_path)? else {
        return Ok(None);
    };
    match discovery.influxdb_databases.get(alias) {
        Some(entry) => Ok(Some((entry.credentials_url.clone(), token))),
        None => Err(EfdAuthError::UnknownAlias(alias.to_string())),
    }
}

/// Read the EFDAUTH file as a map of alias to credentials.
fn read_efdauth(path: &Path) -> Result<BTreeMap<String, InfluxDbCreds>, EfdAuthError> {
    let text = std::fs::read_to_string(path)?;
    Ok(serde_json::from_str(&text)?)
}

/// Look up credentials in the EFDAUTH file, if configured.
fn from_efdauth_file(alias: &str, config: &EfdAuthConfig) -> Result<Option<EfdAuth>, EfdAuthError> {
    let Some(path) = &config.efdauth_path else {
        return Ok(None);
    };
    let mut creds = read_efdauth(path)?;
    match creds.remove(alias) {
        Some(creds) => Ok(Some(EfdAuth::try_from(creds)?)),
        None => Err(EfdAuthError::UnknownAlias(alias.to_string())),
    }
}

fn parse_discovery_response(url: &str, status: u16, text: &str) -> Result<EfdAuth, EfdAuthError> {
    if status != 200 {
        return Err(EfdAuthError::Http {
            url: url.to_string(),
            status,
        });
    }
    let creds: InfluxDbCreds = serde_json::from_str(text)?;
    EfdAuth::try_from(creds)
}

fn parse_segwarides_response(
    alias: &str,
    url: &str,
    status: u16,
    text: &str,
) -> Result<EfdAuth, EfdAuthError> {
    match status {
        200 => {
            let creds: SegwaridesCreds = serde_json::from_str(text)?;
            Ok(creds.into())
        }
        404 => Err(EfdAuthError::UnknownAlias(alias.to_string())),
        status => Err(EfdAuthError::Http {
            url: url.to_string(),
            status,
        }),
    }
}

/// List aliases from discovery or the EFDAUTH file, if either is available.
fn list_local(config: &EfdAuthConfig) -> Result<Option<Vec<String>>, EfdAuthError> {
    if let Some(discovery) = read_discovery(&config.discovery_path)? {
        return Ok(Some(discovery.influxdb_databases.into_keys().collect()));
    }
    if let Some(path) = &config.efdauth_path {
        return Ok(Some(read_efdauth(path)?.into_keys().collect()));
    }
    Ok(None)
}

impl EfdAuth {
    /// Retrieve credentials for `efd_name`, configured from the environment.
    pub async fn new(efd_name: &str) -> Result<EfdAuth, EfdAuthError> {
        Self::with_config(efd_name, &EfdAuthConfig::from_env()).await
    }

    /// Blocking version of [`EfdAuth::new`].
    pub fn new_blocking(efd_name: &str) -> Result<EfdAuth, EfdAuthError> {
        Self::with_config_blocking(efd_name, &EfdAuthConfig::from_env())
    }

    /// Retrieve credentials for `efd_name` using an explicit configuration.
    pub async fn with_config(efd_name: &str, config: &EfdAuthConfig) -> Result<EfdAuth, EfdAuthError> {
        let client = reqwest::Client::new();

        if let Some((url, token)) = discovery_request(efd_name, config)? {
            let response = client.get(&url).bearer_auth(token).send().await?;
            let status = response.status().as_u16();
            let text = response.text().await?;
            return parse_discovery_response(&url, status, &text);
        }

        if let Some(auth) = from_efdauth_file(efd_name, config)? {
            return Ok(auth);
        }

        let url = config.segwarides_url(&format!("creds/{efd_name}"));
        let response = client.get(&url).send().await?;
        let status = response.status().as_u16();
        let text = response.text().await?;
        parse_segwarides_response(efd_name, &url, status, &text)
    }

    /// Blocking version of [`EfdAuth::with_config`].
    pub fn with_config_blocking(efd_name: &str, config: &EfdAuthConfig) -> Result<EfdAuth, EfdAuthError> {
        let client = reqwest::blocking::Client::new();

        if let Some((url, token)) = discovery_request(efd_name, config)? {
            let response = client.get(&url).bearer_auth(token).send()?;
            let status = response.status().as_u16();
            let text = response.text()?;
            return parse_discovery_response(&url, status, &text);
        }

        if let Some(auth) = from_efdauth_file(efd_name, config)? {
            return Ok(auth);
        }

        let url = config.segwarides_url(&format!("creds/{efd_name}"));
        let response = client.get(&url).send()?;
        let status = response.status().as_u16();
        let text = response.text()?;
        parse_segwarides_response(efd_name, &url, status, &text)
    }

    /// List the available credential aliases.
    pub async fn list(config: &EfdAuthConfig) -> Result<Vec<String>, EfdAuthError> {
        if let Some(aliases) = list_local(config)? {
            return Ok(aliases);
        }
        let url = config.segwarides_url("list");
        let response = reqwest::get(&url).await?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(EfdAuthError::Http { url, status });
        }
        Ok(serde_json::from_str(&response.text().await?)?)
    }

    /// Blocking version of [`EfdAuth::list`].
    pub fn list_blocking(config: &EfdAuthConfig) -> Result<Vec<String>, EfdAuthError> {
        if let Some(aliases) = list_local(config)? {
            return Ok(aliases);
        }
        let url = config.segwarides_url("list");
        let response = reqwest::blocking::get(&url)?;
        let status = response.status().as_u16();
        if status != 200 {
            return Err(EfdAuthError::Http { url, status });
        }
        Ok(serde_json::from_str(&response.text()?)?)
    }

    pub fn get_host(&self) -> &str {
        &self.host
    }
    pub fn get_schema_registry(&self) -> &str {
        &self.schema_registry
    }
    pub fn get_port(&self) -> u16 {
        self.port
    }
    pub fn get_username(&self) -> &str {
        &self.username
    }
    pub fn get_password(&self) -> &str {
        &self.password
    }
    /// URL path of the InfluxDB API, always starting and ending with `/`.
    pub fn get_path(&self) -> &str {
        &self.path
    }
    /// InfluxDB database name, when provided by the credentials source.
    pub fn get_database(&self) -> Option<&str> {
        self.database.as_deref()
    }
    /// Base URL of the InfluxDB API, e.g. `https://host:443/influxdb/`.
    pub fn influxdb_url(&self) -> String {
        format!("https://{}:{}{}", self.host, self.port, self.path)
    }
    /// URL of the InfluxDB `query` endpoint.
    pub fn query_url(&self) -> String {
        format!("{}query", self.influxdb_url())
    }
}
