use serde_json::Value;

pub const CNB_INDEX_URL: &str =
    "https://cnb.cool/PhysicalWorldDo/DNFTOOLBOX-Registry/-/git/raw/main/index.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadSource {
    Auto,
    Cnb,
    Github,
}

impl DownloadSource {
    pub fn from_settings(settings: &Value) -> Self {
        match settings["downloadSource"].as_str() {
            Some("cnb") => Self::Cnb,
            Some("github") => Self::Github,
            _ => Self::Auto,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cnb => "cnb",
            Self::Github => "github",
        }
    }
}

/// Map this publisher's GitHub files and release assets to the same CNB repository.
pub fn cnb_url(address: &str) -> Option<String> {
    let parsed = url::Url::parse(address).ok()?;
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
    {
        return None;
    }
    let parts: Vec<_> = parsed.path_segments()?.collect();
    if parts.len() < 4 || !parts[0].eq_ignore_ascii_case("PhysicalWorldDo") || parts[1].is_empty() {
        return None;
    }
    let tail = match parsed.host_str()? {
        "raw.githubusercontent.com" => {
            let raw = &parts[2..];
            let raw = raw.strip_prefix(&["refs", "heads"]).unwrap_or(raw);
            format!("git/raw/{}", raw.join("/"))
        }
        "github.com" if parts[2] == "raw" && parts.len() >= 5 => {
            let raw = &parts[3..];
            let raw = raw.strip_prefix(&["refs", "heads"]).unwrap_or(raw);
            format!("git/raw/{}", raw.join("/"))
        }
        "github.com" if parts.len() == 6 && parts[2] == "releases" && parts[3] == "download" => {
            format!("releases/download/{}/{}", parts[4], parts[5])
        }
        _ => return None,
    };
    let mut mapped = url::Url::parse(&format!(
        "https://cnb.cool/PhysicalWorldDo/{}/-/{tail}",
        parts[1]
    ))
    .ok()?;
    mapped.set_query(parsed.query());
    mapped.set_fragment(parsed.fragment());
    Some(mapped.into())
}

/// Ordered source candidates. GitHub proxies apply only to the GitHub fallback.
pub fn source_candidates(address: &str, settings: &Value) -> Vec<String> {
    let source = DownloadSource::from_settings(settings);
    if source != DownloadSource::Github {
        if let Some(mirror) = cnb_url(address) {
            let mut candidates = vec![mirror];
            if source == DownloadSource::Auto {
                candidates.extend(github_candidates(address, settings));
            }
            return candidates;
        }
    }
    github_candidates(address, settings)
}

pub(crate) fn github_candidates(address: &str, settings: &Value) -> Vec<String> {
    let github = url::Url::parse(address).ok().is_some_and(|url| {
        [
            "github.com",
            "raw.githubusercontent.com",
            "objects.githubusercontent.com",
            "api.github.com",
            "release-assets.githubusercontent.com",
        ]
        .contains(&url.host_str().unwrap_or(""))
    });
    if !github || settings["githubProxy"]["enabled"] != true {
        return vec![address.into()];
    }
    let encoded: String = url::form_urlencoded::byte_serialize(address.as_bytes()).collect();
    let mut candidates: Vec<_> = settings["githubProxy"]["urls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|proxy| {
            if proxy.contains("{encoded_url}") {
                proxy.replace("{encoded_url}", &encoded)
            } else if proxy.contains("{url}") {
                proxy.replace("{url}", address)
            } else {
                format!("{proxy}{address}")
            }
        })
        .collect();
    candidates.push(address.into());
    candidates
}
