//! What dotted last wrote to (or adopted from) each system path, kept per machine.
use color_eyre::eyre::{Result, WrapErr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::types::Runtime;
use crate::utils::{blake2_hex, chown_path_tree_if_root};

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    artifact: String,
    hash: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct DeployState(BTreeMap<PathBuf, Record>);

fn state_path(runtime: &Runtime) -> PathBuf {
    runtime.home_dir.join(".local/state/dotted/deployed.json")
}

impl DeployState {
    pub(crate) fn load(runtime: &Runtime) -> Result<Self> {
        let path = state_path(runtime);
        match fs::read(&path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                // Without a record every difference is asked about, so starting over is safe.
                let aside = path.with_extension("json.corrupt");
                eprintln!(
                    "warning: unreadable record {} ({error}), moved to {}",
                    path.display(),
                    aside.display()
                );
                let _ = fs::rename(&path, aside);
                Self::default()
            })),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).wrap_err_with(|| format!("read {}", path.display())),
        }
    }

    pub(crate) fn save(&self, runtime: &Runtime) -> Result<()> {
        let path = state_path(runtime);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temp = path.with_extension("json.tmp");
        fs::write(&temp, serde_json::to_vec_pretty(self)?)
            .and_then(|()| fs::rename(&temp, &path))
            .wrap_err_with(|| format!("write {}", path.display()))?;
        chown_path_tree_if_root(runtime, &path)
    }

    pub(crate) fn record(&mut self, target: &Path, artifact: &str, bytes: &[u8]) {
        self.0.insert(
            target.to_path_buf(),
            Record {
                artifact: artifact.to_string(),
                hash: blake2_hex(bytes),
            },
        );
    }

    pub(crate) fn forget(&mut self, target: &Path) {
        self.0.remove(target);
    }

    pub(crate) fn hash(&self, target: &Path) -> Option<&str> {
        self.0.get(target).map(|record| record.hash.as_str())
    }

    /// Forgets files of `artifact` that are gone, so enabling it again deploys them.
    pub(crate) fn forget_missing(&mut self, runtime: &Runtime, artifact: &str) {
        self.0.retain(|target, record| {
            record.artifact != artifact
                || std::fs::symlink_metadata(runtime.resolve_logical(target)).is_ok()
        });
    }

    /// Recorded paths of `artifact` that still exist and are not in `managed`.
    pub(crate) fn left_on_disk(
        &self,
        runtime: &Runtime,
        artifact: &str,
        managed: &[&Path],
    ) -> Vec<PathBuf> {
        self.0
            .iter()
            .filter(|(target, record)| {
                record.artifact == artifact
                    && !managed.contains(&target.as_path())
                    && std::fs::symlink_metadata(runtime.resolve_logical(target)).is_ok()
            })
            .map(|(target, _)| target.clone())
            .collect()
    }
}
