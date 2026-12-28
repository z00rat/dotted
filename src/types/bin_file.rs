use crate::types::IgnoreSection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct BinFile {
    #[serde(default)]
    pub(crate) download: BTreeMap<String, DownloadSpec>,
    #[serde(default)]
    pub(crate) distro: BTreeMap<String, PackageSet>,
    #[serde(default)]
    pub(crate) flatpak: PackageSet,
    #[serde(default)]
    pub(crate) services: BTreeMap<String, ServiceSet>,
    #[serde(default)]
    pub(crate) env: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) ignore: IgnoreSection,
    #[serde(default)]
    pub(crate) config: BinConfig,
    #[serde(flatten)]
    pub(crate) extra: BTreeMap<String, toml::Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct ServiceSet {
    /// Units that should be enabled.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) units: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) disabled: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) masked: Vec<String>,
}

impl ServiceSet {
    pub(crate) fn all(&self) -> impl Iterator<Item = &String> {
        self.units.iter().chain(&self.disabled).chain(&self.masked)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct BinConfig {
    #[serde(default)]
    pub(crate) remove: Vec<String>,
    /// Artifact folders adopted whole, so `sync` can find new files in them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) folders: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct PackageSet {
    #[serde(default)]
    pub(crate) packages: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct DownloadSpec {
    pub(crate) url: Option<String>,
    pub(crate) zip: Option<String>,
    pub(crate) path: Option<String>,
    pub(crate) hash: Option<String>,
    pub(crate) install: DownloadInstall,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DownloadInstall {
    Local,
    System,
}
