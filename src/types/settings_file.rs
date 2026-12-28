use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct SettingsFile {
    #[serde(default)]
    pub(crate) artifacts: ArtifactsSection,
    #[serde(default)]
    pub(crate) ignore: IgnoreSection,
    #[serde(default)]
    pub(crate) replace: BTreeMap<String, String>,
    #[serde(default)]
    pub(crate) env: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct ArtifactsSection {
    #[serde(default)]
    pub(crate) enable: Vec<String>,
    #[serde(default)]
    pub(crate) disable: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct IgnoreSection {
    #[serde(default)]
    pub(crate) folder: Vec<String>,
    #[serde(default)]
    pub(crate) file: Vec<String>,
    #[serde(default)]
    pub(crate) package: Vec<String>,
    #[serde(default)]
    pub(crate) service: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub(crate) struct Settings {
    pub(crate) enable: BTreeSet<String>,
    pub(crate) disable: BTreeSet<String>,
    pub(crate) ignore_folders: BTreeSet<String>,
    pub(crate) ignore_files: BTreeSet<String>,
    pub(crate) ignore_packages: BTreeSet<String>,
    pub(crate) ignore_services: BTreeSet<String>,
    pub(crate) replace: BTreeMap<String, String>,
    pub(crate) env: BTreeMap<String, String>,
}

impl Settings {
    pub(crate) fn empty() -> Self {
        Self {
            enable: BTreeSet::new(),
            disable: BTreeSet::new(),
            ignore_folders: BTreeSet::new(),
            ignore_files: BTreeSet::new(),
            ignore_packages: BTreeSet::new(),
            ignore_services: BTreeSet::new(),
            replace: BTreeMap::new(),
            env: BTreeMap::new(),
        }
    }

    pub(crate) fn merge_file(&mut self, file: SettingsFile) {
        // Files merge from general to specific, so this file overrides earlier ones.
        // Within one file, disable wins.
        for id in file.artifacts.enable {
            self.disable.remove(&id);
            self.enable.insert(id);
        }
        for id in file.artifacts.disable {
            self.enable.remove(&id);
            self.disable.insert(id);
        }
        self.ignore_folders.extend(file.ignore.folder);
        self.ignore_files.extend(file.ignore.file);
        self.ignore_packages.extend(file.ignore.package);
        self.ignore_services.extend(file.ignore.service);
        self.replace.extend(file.replace);
        self.env.extend(file.env);
    }
}
