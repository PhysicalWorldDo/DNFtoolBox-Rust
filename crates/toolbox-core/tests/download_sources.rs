use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};
use tempfile::TempDir;
use toolbox_core::{cnb_url, source_candidates, DownloadSource, Request, Service, CNB_INDEX_URL};

fn sandbox() -> TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-work");
    fs::create_dir_all(&base).unwrap();
    tempfile::tempdir_in(base).unwrap()
}

fn write_settings(root: &Path, settings: Value) {
    fs::create_dir_all(root.join("config")).unwrap();
    fs::write(
        root.join("config/app.json"),
        serde_json::to_vec(&settings).unwrap(),
    )
    .unwrap();
}

async fn update(service: &Arc<Service>, source: Value) -> toolbox_core::Response {
    service
        .dispatch(Request {
            v: 1,
            id: uuid::Uuid::new_v4().to_string(),
            method: "settings.update".into(),
            params: json!({
                "revision": service.bootstrap()["settings"]["revision"],
                "patch": {"downloadSource": source}
            }),
        })
        .await
}

async fn refresh(service: &Arc<Service>) -> String {
    let response = service
        .dispatch(Request {
            v: 1,
            id: uuid::Uuid::new_v4().to_string(),
            method: "catalog.refresh".into(),
            params: json!({}),
        })
        .await;
    assert!(response.ok, "{response:?}");
    response.result.unwrap()["operationId"]
        .as_str()
        .unwrap()
        .into()
}

async fn finished(service: &Arc<Service>, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let response = service
            .dispatch(Request {
                v: 1,
                id: uuid::Uuid::new_v4().to_string(),
                method: "operation.list".into(),
                params: json!({}),
            })
            .await;
        let operation = response
            .result
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .find(|operation| operation["id"] == id)
            .unwrap()
            .clone();
        if !["queued", "running"].contains(&operation["state"].as_str().unwrap()) {
            return operation;
        }
        assert!(Instant::now() < deadline, "{operation}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn delayed_index() -> (
    String,
    mpsc::Receiver<()>,
    mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    delayed_metadata(r#"{"schemaVersion":1,"tools":[]}"#)
}

fn delayed_metadata(
    body: &'static str,
) -> (
    String,
    mpsc::Receiver<()>,
    mpsc::Sender<()>,
    std::thread::JoinHandle<()>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/index.json", listener.local_addr().unwrap());
    let (requested, request) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut headers = [0; 4096];
        stream.read(&mut headers).unwrap();
        requested.send(()).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    (address, request, release, server)
}

#[tokio::test]
async fn download_source_invalid_remote_empty_object_keeps_the_existing_catalog() {
    let dir = sandbox();
    let (address, requested, release, server) = delayed_metadata("{}");
    write_settings(
        dir.path(),
        json!({"indexUrl":address,"downloadSource":"auto"}),
    );
    let cache = dir.path().join("config/registry-cache");
    fs::create_dir_all(cache.join("tools")).unwrap();
    fs::write(
        cache.join("index.json"),
        serde_json::to_vec(&json!({"schemaVersion":1,"tools":[{
            "id":"keep","name":"Keep","manifestUrl":"tools/keep.json"
        }]}))
        .unwrap(),
    )
    .unwrap();
    fs::write(cache.join("tools/keep.json"), serde_json::to_vec(&json!({
        "schemaVersion":1,"id":"keep","name":"Keep","entry":"run.cmd","versions":[{"version":"1.0.0"}]
    })).unwrap()).unwrap();
    let service = Service::open(dir.path(), "0.4.6").unwrap();
    let before = service.bootstrap()["catalog"].clone();
    assert_eq!(before["tools"][0]["id"], "keep");
    let operation = refresh(&service).await;
    requested.recv_timeout(Duration::from_secs(5)).unwrap();
    release.send(()).unwrap();
    server.join().unwrap();
    assert_eq!(finished(&service, &operation).await["state"], "failed");
    let current = service.bootstrap()["catalog"].clone();
    assert_eq!(current["tools"], before["tools"]);
    assert_eq!(current["revision"], before["revision"]);
    assert_eq!(current["source"], "cached");
    assert!(!cache.join("current.json").exists());
}

#[test]
fn download_source_defaults_to_auto_and_normalizes_old_invalid_values_without_writing() {
    for old in [
        json!({}),
        json!({"downloadSource":"invalid"}),
        json!({"downloadSource":7}),
    ] {
        let dir = sandbox();
        write_settings(dir.path(), old);
        let original = fs::read(dir.path().join("config/app.json")).unwrap();
        let service = Service::open_read_only(dir.path(), "0.4.6").unwrap();
        assert_eq!(service.bootstrap()["settings"]["downloadSource"], "auto");
        assert_eq!(
            fs::read(dir.path().join("config/app.json")).unwrap(),
            original
        );
    }
}

#[tokio::test]
async fn download_source_selection_is_saved_with_legacy_settings_preserved() {
    let dir = sandbox();
    write_settings(
        dir.path(),
        json!({"indexUrl":"https://example.com/index.json","custom":{"keep":7}}),
    );
    let service = Service::open(dir.path(), "0.4.6").unwrap();
    for source in ["cnb", "github", "auto"] {
        let response = update(&service, json!(source)).await;
        assert!(response.ok, "{response:?}");
        assert_eq!(response.result.unwrap()["downloadSource"], source);
        let disk: Value =
            serde_json::from_slice(&fs::read(dir.path().join("config/app.json")).unwrap()).unwrap();
        assert_eq!(disk["downloadSource"], source);
        assert_eq!(disk["indexUrl"], "https://example.com/index.json");
        assert_eq!(disk["custom"]["keep"], 7);
    }
}

#[tokio::test]
async fn download_source_update_rejects_unknown_values_without_changing_settings() {
    let dir = sandbox();
    let service = Service::open(dir.path(), "0.4.6").unwrap();
    for source in [json!("CNB"), json!("unknown"), json!(true), Value::Null] {
        let before = service.bootstrap()["settings"].clone();
        let response = update(&service, source).await;
        assert_eq!(response.error.unwrap().code, "INVALID_ARGUMENT");
        assert_eq!(service.bootstrap()["settings"], before);
    }
}

#[tokio::test]
async fn download_source_change_does_not_reuse_an_in_progress_refresh() {
    let dir = sandbox();
    let (address, requested, release, server) = delayed_index();
    write_settings(
        dir.path(),
        json!({"indexUrl":address,"downloadSource":"cnb"}),
    );
    let service = Service::open(dir.path(), "0.4.6").unwrap();
    let first = refresh(&service).await;
    requested.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(update(&service, json!("github")).await.ok);
    let second = refresh(&service).await;
    release.send(()).unwrap();
    server.join().unwrap();
    assert_ne!(first, second, "a changed source requires its own refresh");
    finished(&service, &first).await;
    finished(&service, &second).await;
}

#[tokio::test]
async fn download_source_change_discards_an_old_refresh_result() {
    let dir = sandbox();
    let (address, requested, release, server) = delayed_index();
    write_settings(
        dir.path(),
        json!({"indexUrl":address,"downloadSource":"cnb"}),
    );
    let service = Service::open(dir.path(), "0.4.6").unwrap();
    let first = refresh(&service).await;
    requested.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(update(&service, json!("github")).await.ok);
    release.send(()).unwrap();
    server.join().unwrap();
    let operation = finished(&service, &first).await;
    assert_eq!(operation["state"], "failed");
    assert_eq!(operation["error"]["code"], "STALE_REVISION");
    assert!(!dir
        .path()
        .join("config/registry-cache/current.json")
        .exists());
}

#[tokio::test]
async fn download_source_old_slow_refresh_cannot_overwrite_a_new_successful_catalog() {
    let dir = sandbox();
    let (address, requested, release, server) = delayed_index();
    write_settings(
        dir.path(),
        json!({"indexUrl":address,"downloadSource":"cnb"}),
    );
    let service = Service::open(dir.path(), "0.4.6").unwrap();
    let old = refresh(&service).await;
    requested.recv_timeout(Duration::from_secs(5)).unwrap();
    let new_index = dir.path().join("new-index.json");
    fs::write(&new_index, r#"{"schemaVersion":1,"tools":[]}"#).unwrap();
    let updated = service
        .dispatch(Request {
            v: 1,
            id: uuid::Uuid::new_v4().to_string(),
            method: "settings.update".into(),
            params: json!({
                "revision":service.bootstrap()["settings"]["revision"],
                "patch":{"downloadSource":"github","indexUrl":new_index.to_string_lossy()}
            }),
        })
        .await;
    assert!(updated.ok, "{updated:?}");
    let mut new_events = service.subscribe();
    let new = refresh(&service).await;
    assert_eq!(finished(&service, &new).await["state"], "succeeded");
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut new_finished = false;
    loop {
        if let Ok(event) = new_events.try_recv() {
            if event.event == "operation.changed"
                && event.data["id"] == new
                && event.data["state"] == "succeeded"
            {
                new_finished = true;
            } else if new_finished && event.event == "catalog.changed" {
                break;
            }
        } else {
            assert!(
                Instant::now() < deadline,
                "new refresh did not finish broadcasting"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let current = service.bootstrap()["catalog"].clone();
    assert!(current["error"].is_null());
    let mut events = service.subscribe();
    release.send(()).unwrap();
    server.join().unwrap();
    assert_eq!(
        finished(&service, &old).await["error"]["code"],
        "STALE_REVISION"
    );
    assert_eq!(service.bootstrap()["catalog"], current);
    while let Ok(event) = events.try_recv() {
        assert_ne!(
            event.event, "catalog.changed",
            "obsolete refresh broadcast a catalog change"
        );
    }
}

#[test]
fn download_source_maps_both_github_raw_url_forms_to_the_same_cnb_file() {
    for address in [
        "https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/main/index.json",
        "https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/refs/heads/main/index.json",
        "https://github.com/PhysicalWorldDo/DNFTOOLBOX-Registry/raw/main/index.json",
        "https://github.com/PhysicalWorldDo/DNFTOOLBOX-Registry/raw/refs/heads/main/index.json",
    ] {
        assert_eq!(cnb_url(address).as_deref(), Some(CNB_INDEX_URL), "{address}");
    }
}

#[test]
fn download_source_keeps_other_publishers_custom_sources_and_local_files_unchanged() {
    for address in [
        "https://raw.githubusercontent.com/another-owner/repo/main/index.json",
        "https://github.com/another-owner/repo/releases/download/v1/tool.zip",
        "https://example.com/index.json",
        "https://cnb.cool/PhysicalWorldDo/Custom/-/git/raw/main/index.json",
        "file:///E:/tools/index.json",
        "E:/tools/index.json",
        "https://github.com/PhysicalWorldDo/repo",
        "https://github.com/PhysicalWorldDo/repo/blob/main/index.json",
    ] {
        assert!(cnb_url(address).is_none(), "{address}");
        for source in ["auto", "cnb", "github"] {
            assert_eq!(
                source_candidates(
                    address,
                    &json!({"downloadSource":source,"githubProxy":{"enabled":false}})
                ),
                vec![address]
            );
        }
    }
}

#[test]
fn download_source_github_mode_preserves_proxy_templates_and_original_url() {
    let address = "https://github.com/PhysicalWorldDo/repo/releases/download/v1/tool.zip";
    let encoded: String = url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
    let settings = json!({"downloadSource":"github","githubProxy":{"enabled":true,"urls":[
        "https://first.example/{url}", "https://second.example/?url={encoded_url}"
    ]}});
    assert_eq!(
        source_candidates(address, &settings),
        vec![
            format!("https://first.example/{address}"),
            format!("https://second.example/?url={encoded}"),
            address.into(),
        ]
    );
    assert_eq!(
        DownloadSource::from_settings(&settings),
        DownloadSource::Github
    );
    assert_eq!(DownloadSource::Cnb.as_str(), "cnb");
    assert_eq!(
        DownloadSource::from_settings(&json!({})),
        DownloadSource::Auto
    );
}

#[test]
fn download_source_preserves_proxy_support_for_github_release_asset_redirects() {
    let address =
        "https://release-assets.githubusercontent.com/github-production-release-asset/123/tool.zip";
    let settings = json!({"downloadSource":"auto","githubProxy":{"enabled":true,"urls":["https://proxy.example/"]}});
    assert!(cnb_url(address).is_none());
    assert_eq!(
        source_candidates(address, &settings),
        vec![format!("https://proxy.example/{address}"), address.into(),]
    );
}
