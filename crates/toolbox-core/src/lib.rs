//! Portable toolbox application services. All managed paths are relative to an explicit workspace.
mod catalog;
mod model;
mod network;
mod package;
mod paths;
mod service;
mod settings;
mod sources;
mod transaction;

pub use model::{CoreError, CoreResult, EventEnvelope, NativeAction, Request, Response};
pub use paths::validate_entry;
pub use service::Service;
pub use sources::{cnb_url, source_candidates, DownloadSource, CNB_INDEX_URL};

pub fn compare_versions(left: &str, right: &str) -> std::cmp::Ordering {
    match (semver::Version::parse(left), semver::Version::parse(right)) {
        (Ok(left), Ok(right)) => left.cmp(&right),
        _ => left.cmp(right),
    }
}
