use crate::{
    catalog::validate_index,
    cnb_url,
    model::{now, Index, Manifest, ToolVersion},
    paths::{atomic_json, hash_file, managed, read_json, replace_file, valid_hash},
    settings::Settings,
    sources::github_candidates,
    CoreError, CoreResult, DownloadSource,
};
use reqwest::blocking::Client;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

pub(crate) fn check_cancel(cancel: &AtomicBool) -> CoreResult<()> {
    if cancel.load(Ordering::Relaxed) {
        Err(CoreError::cancelled())
    } else {
        Ok(())
    }
}

fn client(timeout: u64) -> CoreResult<Client> {
    Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(timeout))
        .user_agent(concat!("PhysicalWorldToolbox/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::limited(5))
        .build()
        .map_err(|e| CoreError::new("NETWORK", e.to_string()))
}
pub(crate) fn resolve_url(base: &str, reference: &str) -> CoreResult<String> {
    if Path::new(reference).is_absolute() {
        return Ok(reference.into());
    }
    if let Ok(url) = url::Url::parse(reference) {
        if ["https", "http", "file"].contains(&url.scheme()) {
            return Ok(url.to_string());
        }
    }
    if let Ok(base) = url::Url::parse(base) {
        if ["https", "http", "file"].contains(&base.scheme()) {
            return base
                .join(reference)
                .map(|u| u.to_string())
                .map_err(|e| CoreError::invalid(e.to_string()));
        }
    }
    Ok(Path::new(base)
        .parent()
        .unwrap_or(Path::new("."))
        .join(reference)
        .to_string_lossy()
        .into_owned())
}
pub(crate) fn local_path(address: &str) -> Option<PathBuf> {
    if Path::new(address).is_absolute() {
        return Some(PathBuf::from(address));
    }
    if let Ok(parsed) = url::Url::parse(address) {
        if parsed.scheme() == "file" {
            return parsed.to_file_path().ok();
        }
        return None;
    }
    Some(PathBuf::from(address))
}
type Rankings = BTreeMap<String, (Instant, Vec<usize>)>;
static RANKINGS: OnceLock<Mutex<Rankings>> = OnceLock::new();
fn ranked_candidates(
    address: &str,
    settings: &Settings,
    cancel: &AtomicBool,
) -> CoreResult<Vec<String>> {
    let urls = github_candidates(address, &settings.raw);
    if urls.len() < 2 {
        return Ok(urls);
    }
    let key = format!(
        "{}|{}",
        url::Url::parse(address)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default(),
        settings.raw["githubProxy"]
    );
    let cache = RANKINGS.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Some((at, order)) = cache.lock().unwrap().get(&key) {
        if at.elapsed() < Duration::from_secs(60) {
            return Ok(order.iter().filter_map(|i| urls.get(*i).cloned()).collect());
        }
    }
    let cursor = AtomicUsize::new(0);
    let results = Mutex::new(vec![]);
    let probe = client(3)?;
    std::thread::scope(|scope| {
        for _ in 0..urls.len().min(8) {
            let urls = &urls;
            let probe = &probe;
            let cursor = &cursor;
            let results = &results;
            scope.spawn(move || loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let index = cursor.fetch_add(1, Ordering::Relaxed);
                if index >= urls.len() {
                    break;
                }
                let started = Instant::now();
                let elapsed = probe
                    .get(&urls[index])
                    .header("Range", "bytes=0-0")
                    .send()
                    .and_then(|r| r.error_for_status())
                    .ok()
                    .map(|_| started.elapsed());
                results.lock().unwrap().push((index, elapsed));
            });
        }
    });
    check_cancel(cancel)?;
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, time)| (time.is_none(), time.unwrap_or(Duration::MAX), *index));
    let order: Vec<usize> = results.iter().map(|(i, _)| *i).collect();
    cache
        .lock()
        .unwrap()
        .insert(key, (Instant::now(), order.clone()));
    Ok(order.iter().map(|i| urls[*i].clone()).collect())
}
fn request_candidates<'a>(
    address: &'a str,
    settings: &'a Settings,
    cancel: &'a AtomicBool,
) -> impl Iterator<Item = CoreResult<String>> + 'a {
    let source = settings.download_source();
    let mirror = (source != DownloadSource::Github)
        .then(|| cnb_url(address))
        .flatten();
    let fallback = mirror.is_none() || source == DownloadSource::Auto;
    // Start GitHub probing only after the CNB request has failed.
    mirror.into_iter().map(Ok).chain(
        std::iter::once_with(move || {
            if fallback {
                ranked_candidates(address, settings, cancel)
            } else {
                Ok(vec![])
            }
        })
        .flat_map(|result| match result {
            Ok(urls) => urls.into_iter().map(Ok).collect::<Vec<_>>(),
            Err(error) => vec![Err(error)],
        }),
    )
}
fn fetch_json<T>(
    address: &str,
    settings: &Settings,
    cancel: &AtomicBool,
    accept: impl Fn(Value) -> CoreResult<T>,
) -> CoreResult<T> {
    check_cancel(cancel)?;
    if let Some(path) = local_path(address) {
        return accept(read_json(&path)?);
    }
    let client = client(15)?;
    let mut last = CoreError::new("NETWORK", "没有可用下载节点");
    for candidate in request_candidates(address, settings, cancel) {
        let candidate = candidate?;
        check_cancel(cancel)?;
        let result = (|| -> CoreResult<T> {
            let mut response = client
                .get(candidate)
                .send()
                .and_then(|r| r.error_for_status())
                .map_err(|e| CoreError::new("NETWORK", e.to_string()))?;
            // Registry metadata is small; a bounded reader rejects accidental HTML/binary responses.
            let mut bytes = vec![];
            response
                .by_ref()
                .take(16 * 1024 * 1024 + 1)
                .read_to_end(&mut bytes)?;
            if bytes.len() > 16 * 1024 * 1024 {
                return Err(CoreError::invalid("Registry 清单过大"));
            }
            accept(serde_json::from_slice(&bytes)?)
        })();
        match result {
            Ok(value) => return Ok(value),
            Err(error) => last = error,
        }
    }
    Err(last)
}
pub(crate) fn refresh(
    workspace: &Path,
    settings: &Settings,
    cancel: &AtomicBool,
) -> CoreResult<(Index, BTreeMap<String, Manifest>, String, String)> {
    let mut index = fetch_json(settings.index_url(), settings, cancel, |value| {
        if local_path(settings.index_url()).is_none() && !value["tools"].is_array() {
            return Err(CoreError::invalid("远端 Registry 索引缺少 tools 数组"));
        }
        let index: Index = serde_json::from_value(value)?;
        validate_index(&index)?;
        Ok(index)
    })?;
    if !index.toolbox.release_url.is_empty() {
        index.toolbox.release_url = resolve_url(settings.index_url(), &index.toolbox.release_url)?;
    }
    if !index.toolbox.package_url.is_empty() {
        index.toolbox.package_url = resolve_url(settings.index_url(), &index.toolbox.package_url)?;
    }
    let cursor = AtomicUsize::new(0);
    let results = Mutex::new(Vec::<CoreResult<Manifest>>::new());
    std::thread::scope(|scope| {
        for _ in 0..index.tools.len().min(8) {
            let cursor = &cursor;
            let results = &results;
            let tools = &index.tools;
            scope.spawn(move || loop {
                let item = cursor.fetch_add(1, Ordering::Relaxed);
                if item >= tools.len() {
                    break;
                }
                let result = (|| -> CoreResult<Manifest> {
                    check_cancel(cancel)?;
                    let tool = &tools[item];
                    let address = resolve_url(settings.index_url(), &tool.manifest_url)?;
                    let mut manifest = fetch_json(&address, settings, cancel, |value| {
                        let manifest: Manifest = serde_json::from_value(value)?;
                        manifest.validate()?;
                        if manifest.id != tool.id {
                            return Err(CoreError::invalid(format!(
                                "索引与清单 ID 不一致：{}",
                                tool.id
                            )));
                        }
                        if manifest.versions.is_empty() {
                            return Err(CoreError::invalid("远端工具清单没有版本"));
                        }
                        Ok(manifest)
                    })?;
                    for version in &mut manifest.versions {
                        // Legacy Registry histories may retain release notes after a package
                        // was withdrawn. Eligibility is checked for the selected install target.
                        if !version.package_url.is_empty() {
                            version.package_url = resolve_url(&address, &version.package_url)?;
                        }
                    }
                    if !manifest.icon.is_empty() {
                        manifest.icon = resolve_url(&address, &manifest.icon)?;
                    }
                    Ok(manifest)
                })();
                results.lock().unwrap().push(result);
            });
        }
    });
    let mut manifests = BTreeMap::new();
    for result in results.into_inner().unwrap() {
        let manifest = result?;
        manifests.insert(manifest.id.clone(), manifest);
    }
    check_cancel(cancel)?;
    let checked = now();
    let root = managed(workspace, "config/registry-cache")?;
    let generation = format!("g-{}", uuid::Uuid::new_v4().simple());
    let generation_root = managed(&root, &format!("generations/{generation}"))?;
    for (id, manifest) in &manifests {
        atomic_json(
            &managed(&generation_root, &format!("tools/{id}.json"))?,
            manifest,
        )?;
    }
    let mut cached_index = index.clone();
    for tool in &mut cached_index.tools {
        tool.manifest_url = format!("tools/{}.json", tool.id);
    }
    let mut value = serde_json::to_value(cached_index)?;
    value["checkedAt"] = json!(checked);
    atomic_json(&managed(&generation_root, "index.json")?, &value)?;
    check_cancel(cancel)?;
    Ok((index, manifests, checked, generation))
}
pub(crate) fn publish_generation(workspace: &Path, generation: &str) -> CoreResult<()> {
    crate::paths::validate_id(generation)?;
    let root = managed(workspace, "config/registry-cache")?;
    let previous = read_json(&root.join("current.json"))
        .ok()
        .and_then(|p| p["generation"].as_str().map(str::to_string));
    atomic_json(
        &managed(&root, "current.json")?,
        &json!({"generation":generation,"previous":previous}),
    )?;
    Ok(())
}

pub(crate) fn download(
    workspace: &Path,
    version: &ToolVersion,
    settings: &Settings,
    operation_id: &str,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64, Option<u64>),
) -> CoreResult<PathBuf> {
    if !valid_hash(&version.sha256) {
        return Err(CoreError::invalid("缺少有效 SHA256"));
    }
    let target = managed(
        workspace,
        &format!("downloads/{}.zip", version.sha256.to_ascii_lowercase()),
    )?;
    fs::create_dir_all(target.parent().unwrap())?;
    if target.is_file() && hash_file(&target)?.eq_ignore_ascii_case(&version.sha256) {
        let size = fs::metadata(&target)?.len();
        progress(size, Some(size));
        return Ok(target);
    }
    let client = client(120)?;
    let mut last = CoreError::new("NETWORK", "没有可用下载节点");
    for address in request_candidates(&version.package_url, settings, cancel) {
        let address = address?;
        check_cancel(cancel)?;
        let partial = managed(workspace, &format!("downloads/{operation_id}.part"))?;
        let result = (|| -> CoreResult<()> {
            let (mut reader, total): (Box<dyn Read>, Option<u64>) =
                if let Some(path) = local_path(&address) {
                    let file = fs::File::open(path)?;
                    let size = file.metadata()?.len();
                    (Box::new(file), Some(size))
                } else {
                    let response = client
                        .get(&address)
                        .send()
                        .and_then(|r| r.error_for_status())
                        .map_err(|e| CoreError::new("NETWORK", e.to_string()))?;
                    let total = response.content_length();
                    (Box::new(response), total)
                };
            if let Some(total) = total {
                ensure_space(workspace, total.saturating_add(16 * 1024 * 1024))?;
            }
            let mut output = fs::File::create(&partial)?;
            let mut digest = Sha256::new();
            let mut buffer = vec![0; 256 * 1024];
            let mut done = 0;
            let mut last_progress = Instant::now() - Duration::from_secs(1);
            loop {
                check_cancel(cancel)?;
                let count = reader.read(&mut buffer)?;
                if count == 0 {
                    break;
                }
                output.write_all(&buffer[..count])?;
                digest.update(&buffer[..count]);
                done += count as u64;
                if last_progress.elapsed() >= Duration::from_millis(100) {
                    progress(done, total);
                    last_progress = Instant::now();
                }
            }
            output.sync_all()?;
            if total.is_some_and(|t| t != done) {
                return Err(CoreError::new(
                    "NETWORK",
                    "下载长度与 Content-Length 不一致",
                ));
            }
            if hex::encode(digest.finalize()) != version.sha256.to_ascii_lowercase() {
                return Err(CoreError::new(
                    "HASH_MISMATCH",
                    "安装包 SHA256 校验失败，旧工具未改动",
                ));
            }
            check_cancel(cancel)?;
            replace_file(&partial, &target)?;
            progress(done, total);
            Ok(())
        })();
        if partial.exists() {
            let _ = fs::remove_file(&partial);
        }
        match result {
            Ok(()) => return Ok(target),
            Err(error) if error.code == "CANCELLED" => return Err(error),
            Err(error) => last = error,
        }
    }
    Err(last)
}
pub(crate) fn ensure_space(workspace: &Path, required: u64) -> CoreResult<()> {
    if fs2::available_space(workspace)? < required {
        return Err(CoreError::new(
            "INSUFFICIENT_SPACE",
            format!("工作区至少需要 {} MB 可用空间", required / 1024 / 1024),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn metadata_candidates(bad: Value, good: Value) -> (Settings, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut headers = [0; 4096];
                let count = stream.read(&mut headers).unwrap();
                let request = String::from_utf8_lossy(&headers[..count]);
                let body = serde_json::to_vec(if request.starts_with("GET /first?") {
                    &bad
                } else {
                    &good
                })
                .unwrap();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        let settings = Settings {
            raw: json!({"downloadSource":"github","githubProxy":{"enabled":true,"urls":[
                format!("{base}/first?url={{encoded_url}}"),
                format!("{base}/second?url={{encoded_url}}")
            ]}}),
            revision: 1,
        };
        let key = format!("raw.githubusercontent.com|{}", settings.raw["githubProxy"]);
        RANKINGS
            .get_or_init(|| Mutex::new(BTreeMap::new()))
            .lock()
            .unwrap()
            .insert(key, (Instant::now(), vec![0, 1, 2]));
        (settings, server)
    }

    fn metadata_workspace() -> tempfile::TempDir {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-work");
        fs::create_dir_all(&root).unwrap();
        tempfile::tempdir_in(root).unwrap()
    }

    #[test]
    fn metadata_validation_falls_back_after_an_index_with_an_unsupported_schema() {
        let (mut settings, server) = metadata_candidates(
            json!({"schemaVersion":99,"tools":[]}),
            json!({"schemaVersion":1,"tools":[],"toolbox":{"latestVersion":"0.4.6"}}),
        );
        settings.raw["indexUrl"] = json!(
            "https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/main/index.json"
        );
        let workspace = metadata_workspace();
        let (index, _, _, _) =
            refresh(workspace.path(), &settings, &AtomicBool::new(false)).unwrap();
        server.join().unwrap();
        assert_eq!(index.toolbox.latest_version, "0.4.6");
    }

    #[test]
    fn metadata_validation_does_not_accept_an_empty_json_object_as_a_remote_index() {
        let (mut settings, server) = metadata_candidates(
            json!({}),
            json!({"schemaVersion":1,"tools":[],"toolbox":{"latestVersion":"0.4.6"}}),
        );
        settings.raw["indexUrl"] = json!(
            "https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/main/index.json"
        );
        let workspace = metadata_workspace();
        let (index, _, _, _) =
            refresh(workspace.path(), &settings, &AtomicBool::new(false)).unwrap();
        assert_eq!(index.toolbox.latest_version, "0.4.6");
        server.join().unwrap();
    }

    #[test]
    fn metadata_validation_falls_back_after_a_manifest_with_the_wrong_tool_id() {
        let valid = json!({"schemaVersion":1,"id":"fixture","name":"Fixture","entry":"run.cmd","versions":[{"version":"1.0.0"}]});
        let mut wrong = valid.clone();
        wrong["id"] = json!("another-tool");
        let (mut settings, server) = metadata_candidates(wrong, valid);
        let workspace = metadata_workspace();
        let index_path = workspace.path().join("index.json");
        fs::write(&index_path, serde_json::to_vec(&json!({"schemaVersion":1,"tools":[{
            "id":"fixture","name":"Fixture","manifestUrl":"https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/main/tools/fixture.json"
        }]})).unwrap()).unwrap();
        settings.raw["indexUrl"] = json!(index_path.to_string_lossy());
        let (_, manifests, _, _) =
            refresh(workspace.path(), &settings, &AtomicBool::new(false)).unwrap();
        server.join().unwrap();
        assert_eq!(manifests["fixture"].id, "fixture");
    }

    #[test]
    fn metadata_validation_preserves_legacy_local_empty_index_support() {
        let workspace = metadata_workspace();
        let index_path = workspace.path().join("index.json");
        fs::write(&index_path, "{}").unwrap();
        let settings = Settings {
            raw: json!({"indexUrl":index_path.to_string_lossy()}),
            revision: 1,
        };
        let (index, manifests, _, _) =
            refresh(workspace.path(), &settings, &AtomicBool::new(false)).unwrap();
        assert!(index.tools.is_empty());
        assert!(manifests.is_empty());
    }

    #[test]
    fn download_source_auto_prefers_the_cnb_resource_before_github_proxies() {
        let settings = Settings {
            raw: json!({"downloadSource":"auto","githubProxy":{"enabled":true,"urls":["https://proxy.example/"]}}),
            revision: 1,
        };
        let address =
            "https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/main/index.json";
        assert_eq!(crate::source_candidates(address, &settings.raw), vec![
            "https://cnb.cool/PhysicalWorldDo/DNFTOOLBOX-Registry/-/git/raw/main/index.json",
            "https://proxy.example/https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/main/index.json",
            address,
        ]);
    }

    #[test]
    fn download_source_cnb_uses_only_the_mapped_release_package() {
        let settings = Settings {
            raw: json!({"downloadSource":"cnb","githubProxy":{"enabled":true,"urls":["https://proxy.example/"]}}),
            revision: 1,
        };
        let address = "https://github.com/PhysicalWorldDo/DNFtoolBox-Rust/releases/download/v0.4.6/PhysicalWorldToolbox-0.4.6-win-x64.zip";
        assert_eq!(crate::source_candidates(address, &settings.raw), vec![
            "https://cnb.cool/PhysicalWorldDo/DNFtoolBox-Rust/-/releases/download/v0.4.6/PhysicalWorldToolbox-0.4.6-win-x64.zip",
        ]);
    }

    #[test]
    fn download_source_auto_does_not_probe_github_before_trying_cnb() {
        let settings = Settings {
            raw: json!({"downloadSource":"auto","githubProxy":{"enabled":true,"urls":["https://unused-probe.example/"]}}),
            revision: 1,
        };
        let cancel = AtomicBool::new(false);
        let address =
            "https://raw.githubusercontent.com/PhysicalWorldDo/DNFTOOLBOX-Registry/main/index.json";
        let key = format!("raw.githubusercontent.com|{}", settings.raw["githubProxy"]);
        let rankings = RANKINGS.get_or_init(|| Mutex::new(BTreeMap::new()));
        rankings.lock().unwrap().remove(&key);
        let mut candidates = request_candidates(address, &settings, &cancel);
        assert_eq!(candidates.next().unwrap().unwrap(), crate::CNB_INDEX_URL);
        assert!(!rankings.lock().unwrap().contains_key(&key));
    }

    #[test]
    fn download_source_retries_the_same_package_after_a_bad_checksum() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = std::sync::Arc::new(Mutex::new(vec![]));
        let observed = requests.clone();
        let good = b"verified package bytes";
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut buffer = [0; 4096];
                let count = stream.read(&mut buffer).unwrap();
                let request = String::from_utf8_lossy(&buffer[..count]);
                let path = request
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap();
                observed.lock().unwrap().push(path.to_string());
                let body = if path.starts_with("/bad") {
                    b"corrupt".as_slice()
                } else {
                    good.as_slice()
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .unwrap();
                stream.write_all(body).unwrap();
            }
        });
        let settings = Settings {
            raw: json!({"downloadSource":"github","githubProxy":{"enabled":true,"urls":[
                format!("{base}/bad?url={{encoded_url}}"),
                format!("{base}/good?url={{encoded_url}}")
            ]}}),
            revision: 1,
        };
        let key = format!("github.com|{}", settings.raw["githubProxy"]);
        RANKINGS
            .get_or_init(|| Mutex::new(BTreeMap::new()))
            .lock()
            .unwrap()
            .insert(key, (Instant::now(), vec![0, 1, 2]));
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-work");
        fs::create_dir_all(&root).unwrap();
        let workspace = tempfile::tempdir_in(root).unwrap();
        let version: ToolVersion = serde_json::from_value(json!({
            "version":"1.0.0",
            "packageUrl":"https://github.com/PhysicalWorldDo/example/releases/download/v1.0.0/example.zip",
            "sha256":hex::encode(Sha256::digest(good))
        })).unwrap();
        let path = download(
            workspace.path(),
            &version,
            &settings,
            "op-source-test",
            &AtomicBool::new(false),
            |_, _| {},
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(fs::read(path).unwrap(), good);
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].starts_with("/bad?"));
        assert!(requests[1].starts_with("/good?"));
        assert!(!workspace
            .path()
            .join("downloads/op-source-test.part")
            .exists());
    }
}
