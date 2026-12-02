use semver::Version;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use toolbox_core::{CoreError, DownloadSource};

pub const PROJECT_URL: &str = "https://github.com/PhysicalWorldDo/DNFtoolBox-Rust";
pub const CNB_PROJECT_URL: &str = "https://cnb.cool/PhysicalWorldDo/DNFtoolBox-Rust";
const RELEASE_API: &str =
    "https://api.github.com/repos/PhysicalWorldDo/DNFtoolBox-Rust/releases/latest";

#[derive(Debug, Clone)]
pub struct Package {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug)]
pub struct Release {
    version: String,
    page: String,
    notes: Vec<String>,
    package: Option<Package>,
}

#[derive(Default)]
pub enum ReleaseStatus {
    #[default]
    Unchecked,
    Checked(Option<Release>),
}

impl ReleaseStatus {
    pub fn view(&self, version: &str) -> Value {
        let release = match self {
            Self::Checked(release) => release.as_ref(),
            Self::Unchecked => None,
        };
        let has_update = release.is_some_and(|latest| newer(&latest.version, version));
        let package = release.and_then(|latest| latest.package.as_ref());
        json!({
            "version": version,
            "checked": matches!(self, Self::Checked(_)),
            "latestVersion": release.map(|latest| &latest.version),
            "releaseUrl": self.page(),
            "sizeBytes": package.map(|asset| asset.size),
            "changelog": release.map(|latest| &latest.notes),
            "hasUpdate": has_update,
            "canDownload": has_update && package.is_some(),
        })
    }

    pub fn package(&self, requested: &str, current: &str) -> Option<Package> {
        match self {
            Self::Checked(Some(release))
                if release.version == requested && newer(requested, current) =>
            {
                release.package.clone()
            }
            _ => None,
        }
    }

    pub fn page(&self) -> String {
        match self {
            Self::Checked(Some(release)) => release.page.clone(),
            _ => format!("{PROJECT_URL}/releases"),
        }
    }
}

pub fn newer(version: &str, current: &str) -> bool {
    let version = version.strip_prefix('v').unwrap_or(version);
    match (Version::parse(version), Version::parse(current)) {
        (Ok(version), Ok(current)) => {
            version.pre.is_empty() && version.build.is_empty() && version > current
        }
        _ => false,
    }
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

impl GitHubRelease {
    fn into_release(self) -> Option<Release> {
        let version = self.tag_name.strip_prefix('v')?;
        let parsed = Version::parse(version).ok()?;
        if self.draft || self.prerelease || !parsed.pre.is_empty() || !parsed.build.is_empty() {
            return None;
        }
        let filename = format!("PhysicalWorldToolbox-{version}-win-x64.zip");
        let url = format!(
            "{PROJECT_URL}/releases/download/{}/{filename}",
            self.tag_name
        );
        let package = self.assets.into_iter().find_map(|asset| {
            if asset.name != filename
                || asset.state != "uploaded"
                || asset.size == 0
                || asset.browser_download_url != url
            {
                return None;
            }
            let sha = asset.digest.as_deref()?.strip_prefix("sha256:")?;
            if sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            Some(Package {
                url: asset.browser_download_url,
                sha256: sha.to_ascii_lowercase(),
                size: asset.size,
            })
        });
        let notes = self
            .body
            .as_deref()
            .unwrap_or_default()
            .lines()
            .map(|line| line.trim().trim_start_matches("- "))
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        Some(Release {
            version: version.into(),
            page: format!("{PROJECT_URL}/releases/tag/{}", self.tag_name),
            notes,
            package,
        })
    }
}

#[derive(Deserialize)]
struct CnbRelease {
    tag_ref: String,
    is_draft: bool,
    is_prerelease: bool,
    body: Option<String>,
    assets: Vec<CnbAsset>,
}

#[derive(Deserialize)]
struct CnbAsset {
    name: String,
    path: String,
    size_in_byte: u64,
    hash_algo: Option<String>,
    hash_value: Option<String>,
}

impl CnbRelease {
    fn into_release(self) -> Option<Release> {
        let tag = self.tag_ref.strip_prefix("refs/tags/")?;
        let version = tag.strip_prefix('v')?;
        let parsed = Version::parse(version).ok()?;
        if self.is_draft || self.is_prerelease || !parsed.pre.is_empty() || !parsed.build.is_empty()
        {
            return None;
        }
        let filename = format!("PhysicalWorldToolbox-{version}-win-x64.zip");
        let expected_path =
            format!("/PhysicalWorldDo/DNFtoolBox-Rust/-/releases/download/{tag}/{filename}");
        let package = self.assets.into_iter().find_map(|asset| {
            if asset.name != filename
                || asset.path != expected_path
                || asset.size_in_byte == 0
                || asset.hash_algo.as_deref() != Some("sha256")
            {
                return None;
            }
            let sha = asset.hash_value?;
            if sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            Some(Package {
                url: format!("{PROJECT_URL}/releases/download/{tag}/{filename}"),
                sha256: sha.to_ascii_lowercase(),
                size: asset.size_in_byte,
            })
        });
        Some(Release {
            version: version.into(),
            page: format!("{CNB_PROJECT_URL}/-/releases/tag/{tag}"),
            package,
            notes: self
                .body
                .as_deref()
                .unwrap_or_default()
                .lines()
                .map(|line| line.trim().trim_start_matches("- "))
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .collect(),
        })
    }
}

fn cnb_release_page(html: &str) -> Result<ReleaseStatus, CoreError> {
    let invalid = || CoreError::new("INVALID_RELEASE", "CNB 发布信息格式无效。");
    // Public release pages embed the same release and SHA-256 metadata shown by CNB.
    // Reading this JSON needs neither an API token nor script execution.
    let marker = html
        .find("id=\"__NEXT_DATA__\"")
        .or_else(|| html.find("id='__NEXT_DATA__'"))
        .ok_or_else(invalid)?;
    let start = marker + html[marker..].find('>').ok_or_else(invalid)? + 1;
    let end = start + html[start..].find("</script>").ok_or_else(invalid)?;
    let state: Value = serde_json::from_str(&html[start..end]).map_err(|_| invalid())?;
    let raw = state
        .pointer("/props/pageProps/initialState/slug/repo/releases/list/data/releases")
        .ok_or_else(invalid)?;
    let releases: Vec<CnbRelease> = serde_json::from_value(raw.clone()).map_err(|_| invalid())?;
    let release = releases
        .into_iter()
        .filter_map(CnbRelease::into_release)
        .max_by(|left, right| toolbox_core::compare_versions(&left.version, &right.version));
    Ok(ReleaseStatus::Checked(release))
}

async fn check_cnb() -> Result<ReleaseStatus, CoreError> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("PhysicalWorldToolbox/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| CoreError::new("NETWORK", e.to_string()))?;
    let mut response = client
        .get(format!("{CNB_PROJECT_URL}/-/releases"))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| CoreError::new("NETWORK", format!("无法查询 CNB Releases。{e}")))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| CoreError::new("NETWORK", e.to_string()))?
    {
        if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
            return Err(CoreError::new("INVALID_RELEASE", "CNB 发布信息过大。"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let html = std::str::from_utf8(&bytes)
        .map_err(|_| CoreError::new("INVALID_RELEASE", "CNB 发布信息编码无效。"))?;
    cnb_release_page(html)
}

pub async fn check(settings: &Value) -> Result<ReleaseStatus, CoreError> {
    match DownloadSource::from_settings(settings) {
        DownloadSource::Github => check_github().await,
        DownloadSource::Cnb => check_cnb().await,
        DownloadSource::Auto => match check_cnb().await {
            Ok(
                status @ ReleaseStatus::Checked(Some(Release {
                    package: Some(_), ..
                })),
            ) => Ok(status),
            Ok(status @ ReleaseStatus::Checked(Some(_))) => match check_github().await {
                Ok(github @ ReleaseStatus::Checked(Some(_))) => Ok(github),
                _ => Ok(status),
            },
            _ => check_github().await,
        },
    }
}

async fn check_github() -> Result<ReleaseStatus, CoreError> {
    let error = |message: &dyn std::fmt::Display| {
        CoreError::new("NETWORK", format!("无法查询 GitHub Releases。{message}"))
    };
    let response = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("PhysicalWorldToolbox/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| error(&e))?
        .get(RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| error(&e))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(ReleaseStatus::Checked(None));
    }
    let body = response
        .error_for_status()
        .map_err(|e| error(&e))?
        .bytes()
        .await
        .map_err(|e| error(&e))?;
    let release: GitHubRelease = serde_json::from_slice(&body)
        .map_err(|e| CoreError::new("INVALID_RELEASE", format!("GitHub 发布信息格式无效。{e}")))?;
    Ok(ReleaseStatus::Checked(release.into_release()))
}

pub async fn download_package(
    client: &reqwest::Client,
    candidates: &[String],
    part: &Path,
    package: &Package,
    cancel: &AtomicBool,
    mut progress: impl FnMut(u64),
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncWriteExt;
    let mut last = "没有可用更新源。".to_string();
    for address in candidates {
        if cancel.load(Ordering::Relaxed) {
            return Err("任务已取消。".into());
        }
        progress(0);
        let result: Result<(), String> = async {
            let mut response = client
                .get(address)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status)
                .map_err(|e| e.to_string())?;
            if response
                .content_length()
                .is_some_and(|size| size != package.size)
            {
                return Err("更新包大小与发布记录不一致。".into());
            }
            let mut file = tokio::fs::File::create_new(part)
                .await
                .map_err(|e| e.to_string())?;
            let mut done = 0;
            let mut digest = Sha256::new();
            let mut emitted = std::time::Instant::now();
            while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
                if cancel.load(Ordering::Relaxed) {
                    return Err("任务已取消。".into());
                }
                done += chunk.len() as u64;
                if done > package.size {
                    return Err("更新包大小与发布记录不一致。".into());
                }
                digest.update(&chunk);
                file.write_all(&chunk).await.map_err(|e| e.to_string())?;
                if emitted.elapsed() >= Duration::from_millis(100) {
                    progress(done);
                    emitted = std::time::Instant::now();
                }
            }
            if done != package.size {
                return Err("更新包大小与发布记录不一致。".into());
            }
            if hex::encode(digest.finalize()) != package.sha256.to_ascii_lowercase() {
                return Err("HASH_MISMATCH: 更新包 SHA-256 校验失败。".into());
            }
            file.sync_all().await.map_err(|e| e.to_string())?;
            if cancel.load(Ordering::Relaxed) {
                return Err("任务已取消。".into());
            }
            progress(done);
            Ok(())
        }
        .await;
        match result {
            Ok(()) => return Ok(()),
            Err(error) => {
                let _ = tokio::fs::remove_file(part).await;
                if cancel.load(Ordering::Relaxed) {
                    return Err("任务已取消。".into());
                }
                last = error;
            }
        }
    }
    Err(last)
}

#[cfg(test)]
mod cnb_tests {
    use super::*;

    fn page(releases: Value) -> String {
        let state = json!({"props":{"pageProps":{"initialState":{"slug":{"repo":{"releases":{"list":{"data":{"releases":releases}}}}}}}}});
        format!(
            "<html><script id=\"__NEXT_DATA__\" type=\"application/json\">{state}</script></html>"
        )
    }

    fn release(tag: &str) -> Value {
        let version = tag.trim_start_matches('v');
        json!({
            "tag_ref":format!("refs/tags/{tag}"),"is_draft":false,"is_prerelease":false,
            "is_latest":false,"body":"- 国内下载源",
            "assets":[{"name":format!("PhysicalWorldToolbox-{version}-win-x64.zip"),
                "path":format!("/PhysicalWorldDo/DNFtoolBox-Rust/-/releases/download/{tag}/PhysicalWorldToolbox-{version}-win-x64.zip"),
                "hash_algo":"sha256","hash_value":"a".repeat(64),"size_in_byte":6400000}]
        })
    }

    #[test]
    fn cnb_selects_the_newest_stable_release_with_a_verified_portable_asset() {
        let mut draft = release("v0.5.0");
        draft["is_draft"] = json!(true);
        let status =
            cnb_release_page(&page(json!([release("v0.4.9"), draft, release("v0.4.10")]))).unwrap();
        let view = status.view("0.4.9");
        assert_eq!(view["latestVersion"], "0.4.10");
        assert_eq!(view["canDownload"], true);
        assert_eq!(
            view["releaseUrl"],
            format!("{CNB_PROJECT_URL}/-/releases/tag/v0.4.10")
        );
        let package = status.package("0.4.10", "0.4.9").unwrap();
        assert_eq!(package.sha256, "a".repeat(64));
        assert_eq!(
            package.url,
            format!(
                "{PROJECT_URL}/releases/download/v0.4.10/PhysicalWorldToolbox-0.4.10-win-x64.zip"
            )
        );
    }

    #[test]
    fn cnb_refuses_unverified_or_foreign_assets() {
        for change in [
            json!({"hash_value":""}),
            json!({"hash_algo":"md5"}),
            json!({"size_in_byte":0}),
            json!({"path":"/another/repo/package.zip"}),
        ] {
            let mut raw = release("v0.4.10");
            for (key, value) in change.as_object().unwrap() {
                raw["assets"][0][key] = value.clone();
            }
            let status = cnb_release_page(&page(json!([raw]))).unwrap();
            assert_eq!(status.view("0.4.9")["canDownload"], false);
        }
        assert!(cnb_release_page("<html>登录</html>").is_err());
    }

    #[tokio::test]
    async fn update_download_retries_a_bad_mirror_before_preparing_the_transaction() {
        use sha2::{Digest, Sha256};
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let good = b"valid-package";
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            let mut served = 0;
            while served < 2 && std::time::Instant::now() < deadline {
                if let Ok((mut stream, _)) = listener.accept() {
                    let mut request = [0; 1024];
                    let _ = stream.read(&mut request);
                    let body = if served == 0 {
                        b"wrong-package".as_slice()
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
                    served += 1;
                } else {
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
            served
        });
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../.work/host-tests")
            .join(format!("source-fallback-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let part = root.join("update.part");
        let package = Package {
            url: format!("{url}/github"),
            sha256: hex::encode(Sha256::digest(good)),
            size: good.len() as u64,
        };
        let result = download_package(
            &reqwest::Client::new(),
            &[format!("{url}/cnb"), package.url.clone()],
            &part,
            &package,
            &AtomicBool::new(false),
            |_| {},
        )
        .await;
        let served = server.join().unwrap();
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(served, 2);
        assert_eq!(std::fs::read(&part).unwrap(), good);
        std::fs::remove_file(part).unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_view(raw_release: Value, version: &str) -> Value {
        let release: GitHubRelease = serde_json::from_value(raw_release).unwrap();
        ReleaseStatus::Checked(release.into_release()).view(version)
    }

    fn github_release() -> Value {
        json!({
            "tag_name": "v0.4.10",
            "draft": false,
            "prerelease": false,
            "body": "- 初次发布",
            "assets": [{
                "name": "PhysicalWorldToolbox-0.4.10-win-x64.zip",
                "state": "uploaded",
                "size": 6400000,
                "digest": format!("sha256:{}", "a".repeat(64)),
                "browser_download_url": "https://github.com/PhysicalWorldDo/DNFtoolBox-Rust/releases/download/v0.4.10/PhysicalWorldToolbox-0.4.10-win-x64.zip"
            }]
        })
    }

    #[test]
    fn selects_the_newer_stable_portable_release_with_githubs_digest() {
        let view = release_view(github_release(), "0.4.9");
        assert_eq!(view["latestVersion"], "0.4.10");
        assert_eq!(view["hasUpdate"], true);
        assert_eq!(view["canDownload"], true);
        assert_eq!(view["sizeBytes"], 6400000);
    }

    #[test]
    fn a_missing_digest_only_offers_the_release_page() {
        let mut release = github_release();
        release["assets"][0]["digest"] = Value::Null;
        let view = release_view(release, "0.4.9");
        assert_eq!(view["hasUpdate"], true);
        assert_eq!(view["canDownload"], false);
        assert_eq!(
            view["releaseUrl"],
            "https://github.com/PhysicalWorldDo/DNFtoolBox-Rust/releases/tag/v0.4.10"
        );
    }

    #[test]
    fn ignores_drafts_prereleases_and_nondeterministic_tag_names() {
        for change in [
            json!({"draft": true}),
            json!({"prerelease": true}),
            json!({"tag_name": "v0.4.10-beta.1"}),
            json!({"tag_name": "v0.4.10+local"}),
        ] {
            let mut release = github_release();
            release
                .as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            assert_eq!(release_view(release, "0.4.9")["hasUpdate"], false);
        }
    }

    #[test]
    fn refuses_to_download_equal_or_older_versions() {
        for version in ["0.4.10", "0.5.0"] {
            let view = release_view(github_release(), version);
            assert_eq!(view["hasUpdate"], false);
            assert_eq!(view["canDownload"], false);
        }
    }

    #[test]
    fn requires_the_portable_asset_from_the_expected_repository() {
        for change in [
            json!({"name": "source.zip"}),
            json!({"browser_download_url": "https://example.invalid/portable.zip"}),
            json!({"state": "starter"}),
            json!({"size": 0}),
        ] {
            let mut release = github_release();
            release["assets"][0]
                .as_object_mut()
                .unwrap()
                .extend(change.as_object().unwrap().clone());
            assert_eq!(release_view(release, "0.4.9")["canDownload"], false);
        }
    }
}
