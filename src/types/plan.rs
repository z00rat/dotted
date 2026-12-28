use crate::types::{BinFile, DownloadInstall};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub(crate) struct Artifact {
    pub(crate) id: String,
    pub(crate) repo: String,
    pub(crate) name: String,
    pub(crate) dir: PathBuf,
    pub(crate) revision: i64,
    pub(crate) description: String,
    pub(crate) bin: BinFile,
}

#[derive(Clone, Debug)]
pub(crate) struct PlannedFile {
    pub(crate) artifact_id: String,
    pub(crate) source: PathBuf,
    pub(crate) target: PathBuf,
    pub(crate) display_target: PathBuf,
    pub(crate) text: Option<String>,
    /// Set for a symlink; `bytes` then holds its fingerprint.
    pub(crate) link: Option<PathBuf>,
    pub(crate) bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ServiceState {
    Enabled,
    Disabled,
    Masked,
}

impl ServiceState {
    /// The `systemctl` verb that reaches this state.
    pub(crate) fn verb(self) -> &'static str {
        match self {
            Self::Enabled => "enable",
            Self::Disabled => "disable",
            Self::Masked => "mask",
        }
    }
}

#[derive(Debug)]
pub(crate) struct Plan {
    pub(crate) artifacts: Vec<Artifact>,
    pub(crate) files: Vec<PlannedFile>,
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) env_overrides: Vec<String>,
    pub(crate) packages: BTreeMap<String, BTreeSet<String>>,
    pub(crate) flatpaks: BTreeSet<String>,
    pub(crate) services: BTreeMap<String, BTreeSet<String>>,
    pub(crate) downloads: Vec<PlannedDownload>,
    /// Wanted state per (scope, unit).
    pub(crate) service_states: BTreeMap<(String, String), ServiceState>,
    pub(crate) ignored_folders: BTreeSet<PathBuf>,
    pub(crate) ignored_files: BTreeSet<PathBuf>,
    pub(crate) ignored_packages: BTreeSet<String>,
    pub(crate) ignored_services: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct PlannedDownload {
    pub(crate) artifact_id: String,
    pub(crate) source: DownloadSource,
    pub(crate) install: DownloadInstall,
    pub(crate) install_path: PathBuf,
    pub(crate) display_path: PathBuf,
    pub(crate) hash: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownloadState {
    Missing,
    Installed,
    Mismatch,
}

#[derive(Clone, Debug)]
pub(crate) enum DownloadSource {
    Url(String),
    Zip { url: String, path: String },
}

impl PlannedDownload {
    pub(crate) fn is_system(&self) -> bool {
        matches!(self.install, DownloadInstall::System)
    }

    pub(crate) fn state(&self) -> DownloadState {
        if !self.install_path.exists() {
            return DownloadState::Missing;
        }
        let matches = self.hash.as_ref().is_none_or(|hash| {
            std::fs::read(&self.install_path)
                .is_ok_and(|bytes| *hash == crate::utils::blake2_hex(&bytes))
        });
        if matches {
            DownloadState::Installed
        } else {
            DownloadState::Mismatch
        }
    }

    pub(crate) fn url_or_zip_url(&self) -> &str {
        match &self.source {
            DownloadSource::Url(url) | DownloadSource::Zip { url, .. } => url.as_str(),
        }
    }
}
