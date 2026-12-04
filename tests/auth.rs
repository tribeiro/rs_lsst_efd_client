use std::path::PathBuf;

use tempfile::TempDir;

use lsst_efd_client::{EfdAuth, EfdAuthConfig, EfdAuthError};

/// Path of a file in `tests/data`.
fn data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)
}

/// Contents of a file in `tests/data`.
fn fixture(name: &str) -> String {
    std::fs::read_to_string(data_path(name)).unwrap()
}

/// Check that `auth` matches the `idfdev_efd` test credentials.
fn assert_influx_auth(auth: &EfdAuth) {
    assert_eq!(auth.get_host(), "data.example.com");
    assert_eq!(
        auth.get_schema_registry(),
        "http://sasquatch-schema-registry.sasquatch:8081/"
    );
    assert_eq!(auth.get_port(), 443);
    assert_eq!(auth.get_username(), "efdreader");
    assert_eq!(auth.get_password(), "some-password");
    assert_eq!(auth.get_path(), "/influxdb/");
    assert_eq!(auth.get_database(), Some("efd"));
}

/// Discovery file contents, with `credentials_url` pointing at `server_url`.
fn discovery_json(server_url: &str) -> String {
    fixture("discovery/v1.json").replace("{server_url}", server_url)
}

fn write_file(dir: &TempDir, name: &str, content: &str) -> PathBuf {
    let path = dir.path().join(name);
    std::fs::write(&path, content).unwrap();
    path
}

/// A config that only talks to the given mock server and has no
/// discovery file or EFDAUTH file.
fn isolated_config(dir: &TempDir, server_url: &str) -> EfdAuthConfig {
    EfdAuthConfig::default()
        .with_discovery_path(dir.path().join("missing-discovery.json"))
        .with_segwarides_endpoint(format!("{server_url}/segwarides/"))
}

#[tokio::test]
async fn efdauth_file() {
    let mut server = mockito::Server::new_async().await;
    let segwarides = server.mock("GET", mockito::Matcher::Any).expect(0).create_async().await;
    let dir = TempDir::new().unwrap();
    let config = isolated_config(&dir, &server.url())
        .with_efdauth_path(data_path("efdauth.json"));

    let auth = EfdAuth::with_config("idfdev_efd", &config).await.unwrap();
    assert_influx_auth(&auth);
    assert_eq!(auth.influxdb_url(), "https://data.example.com:443/influxdb/");
    assert_eq!(auth.query_url(), "https://data.example.com:443/influxdb/query");
    assert_eq!(auth.get_database(), Some("efd"));

    assert_eq!(EfdAuth::list(&config).await.unwrap(), vec!["idfdev_efd"]);

    // If EFDAUTH is set, we shouldn't fall back on Segwarides.
    let err = EfdAuth::with_config("test_efd", &config).await.unwrap_err();
    assert!(matches!(err, EfdAuthError::UnknownAlias(alias) if alias == "test_efd"));
    segwarides.assert_async().await;
}

#[tokio::test]
async fn efdauth_file_explicit_port() {
    let server = mockito::Server::new_async().await;
    let dir = TempDir::new().unwrap();
    let json = fixture("efdauth.json").replace("data.example.com/influxdb/", "data.example.com:8443/influx");
    let config = isolated_config(&dir, &server.url())
        .with_efdauth_path(write_file(&dir, "efdauth.json", &json));

    let auth = EfdAuth::with_config("idfdev_efd", &config).await.unwrap();
    assert_eq!(auth.get_port(), 8443);
    assert_eq!(auth.get_path(), "/influx/");
    assert_eq!(auth.query_url(), "https://data.example.com:8443/influx/query");
}

#[tokio::test]
async fn discovery() {
    let mut server = mockito::Server::new_async().await;
    let creds = server
        .mock("GET", "/repertoire/discovery/influxdb/idfdev_efd")
        .match_header("authorization", "Bearer some-token")
        .with_status(200)
        .with_body(fixture("discovery/idfdev_efd.json"))
        .expect(1)
        .create_async()
        .await;
    let dir = TempDir::new().unwrap();
    let config = isolated_config(&dir, &server.url())
        .with_discovery_path(write_file(&dir, "v1.json", &discovery_json(&server.url())))
        .with_token("some-token");

    let auth = EfdAuth::with_config("idfdev_efd", &config).await.unwrap();
    assert_influx_auth(&auth);
    creds.assert_async().await;

    assert_eq!(
        EfdAuth::list(&config).await.unwrap(),
        vec!["idfdev_efd", "idfdev_metrics"]
    );

    // If discovery is available, we shouldn't fall back on other sources.
    let segwarides = server
        .mock("GET", mockito::Matcher::Regex("^/segwarides/.*".to_string()))
        .expect(0)
        .create_async()
        .await;
    let err = EfdAuth::with_config("test_efd", &config).await.unwrap_err();
    assert!(matches!(err, EfdAuthError::UnknownAlias(_)));
    segwarides.assert_async().await;
}

#[tokio::test]
async fn discovery_without_token_falls_back_to_efdauth() {
    let mut server = mockito::Server::new_async().await;
    let creds = server.mock("GET", mockito::Matcher::Any).expect(0).create_async().await;
    let dir = TempDir::new().unwrap();
    let config = isolated_config(&dir, &server.url())
        .with_discovery_path(write_file(&dir, "v1.json", &discovery_json(&server.url())))
        .with_efdauth_path(data_path("efdauth.json"));

    let auth = EfdAuth::with_config("idfdev_efd", &config).await.unwrap();
    assert_influx_auth(&auth);
    creds.assert_async().await;
}

#[tokio::test]
async fn discovery_http_error() {
    let mut server = mockito::Server::new_async().await;
    let _creds = server
        .mock("GET", "/repertoire/discovery/influxdb/idfdev_efd")
        .with_status(403)
        .create_async()
        .await;
    let dir = TempDir::new().unwrap();
    let config = isolated_config(&dir, &server.url())
        .with_discovery_path(write_file(&dir, "v1.json", &discovery_json(&server.url())))
        .with_token("bad-token");

    let err = EfdAuth::with_config("idfdev_efd", &config).await.unwrap_err();
    assert!(matches!(err, EfdAuthError::Http { status: 403, .. }));
}

#[tokio::test]
async fn segwarides() {
    let mut server = mockito::Server::new_async().await;
    let _ok = server
        .mock("GET", "/segwarides/creds/test_efd")
        .with_status(200)
        .with_body(fixture("segwarides/test_efd.json"))
        .create_async()
        .await;
    let _int_port = server
        .mock("GET", "/segwarides/creds/int_port")
        .with_status(200)
        .with_body(fixture("segwarides/int_port.json"))
        .create_async()
        .await;
    let _missing = server
        .mock("GET", "/segwarides/creds/missing")
        .with_status(404)
        .create_async()
        .await;
    let _broken = server
        .mock("GET", "/segwarides/creds/broken")
        .with_status(500)
        .create_async()
        .await;
    let _list = server
        .mock("GET", "/segwarides/list")
        .with_status(200)
        .with_body(r#"["test_efd", "int_port"]"#)
        .create_async()
        .await;
    let dir = TempDir::new().unwrap();
    let config = isolated_config(&dir, &server.url());

    let auth = EfdAuth::with_config("test_efd", &config).await.unwrap();
    assert_eq!(auth.get_host(), "test.example.com");
    assert_eq!(auth.get_port(), 443);
    assert_eq!(auth.get_username(), "user");
    assert_eq!(auth.get_password(), "pass");
    assert_eq!(auth.get_schema_registry(), "https://registry.example.com");
    assert_eq!(auth.get_database(), None);
    assert_eq!(auth.query_url(), "https://test.example.com:443/influxdb/query");

    let auth = EfdAuth::with_config("int_port", &config).await.unwrap();
    assert_eq!(auth.query_url(), "https://test.example.com:8086/query");

    let err = EfdAuth::with_config("missing", &config).await.unwrap_err();
    assert!(matches!(err, EfdAuthError::UnknownAlias(_)));

    let err = EfdAuth::with_config("broken", &config).await.unwrap_err();
    assert!(matches!(err, EfdAuthError::Http { status: 500, .. }));

    assert_eq!(EfdAuth::list(&config).await.unwrap(), vec!["test_efd", "int_port"]);
}

#[test]
fn blocking() {
    let mut server = mockito::Server::new();
    let _creds = server
        .mock("GET", "/repertoire/discovery/influxdb/idfdev_efd")
        .match_header("authorization", "Bearer some-token")
        .with_status(200)
        .with_body(fixture("discovery/idfdev_efd.json"))
        .create();
    let dir = TempDir::new().unwrap();
    let config = isolated_config(&dir, &server.url())
        .with_discovery_path(write_file(&dir, "v1.json", &discovery_json(&server.url())))
        .with_token("some-token");

    let auth = EfdAuth::with_config_blocking("idfdev_efd", &config).unwrap();
    assert_influx_auth(&auth);
    assert_eq!(
        EfdAuth::list_blocking(&config).unwrap(),
        vec!["idfdev_efd", "idfdev_metrics"]
    );

    let config = isolated_config(&dir, &server.url())
        .with_efdauth_path(data_path("efdauth.json"));
    let auth = EfdAuth::with_config_blocking("idfdev_efd", &config).unwrap();
    assert_influx_auth(&auth);
}
