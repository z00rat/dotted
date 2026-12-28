use color_eyre::eyre::{Result, WrapErr};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::commands::lib::matches_any_glob;
use crate::plan::{build_plan, map_artifact_path};
use crate::types::{Artifact, BIN_TOML, Plan, PlannedFile, Runtime};
use crate::utils::blake2_hex;
use crate::utils::state::DeployState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileChange {
    New,
    /// Only the artifact changed since dotted last wrote the file.
    Update,
    /// Only the system file changed.
    Edited,
    /// You deleted a file dotted had written.
    Deleted,
    /// Both changed, or dotted has no record of the file.
    Conflict,
}

impl FileChange {
    pub(crate) fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::New => ("[new]", "32"),
            Self::Update => ("[update]", "33"),
            Self::Edited => ("[edited]", "36"),
            Self::Deleted => ("[deleted]", "36"),
            Self::Conflict => ("[conflict]", "31"),
        }
    }

    /// Changes made only on the system, which `apply` leaves alone.
    pub(crate) fn is_yours(self) -> bool {
        matches!(self, Self::Edited | Self::Deleted)
    }
}

pub(crate) fn read_current(runtime: &Runtime, file: &PlannedFile) -> Result<Option<Vec<u8>>> {
    let current = if file.link.is_some() {
        crate::utils::link::fingerprint(runtime, &file.target)
    } else {
        fs::read(&file.target)
    };
    match current {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => {
            Err(error).wrap_err_with(|| format!("read {}", file.display_target.display()))
        }
    }
}

pub(crate) fn classify(
    runtime: &Runtime,
    state: &DeployState,
    file: &PlannedFile,
) -> Result<Option<FileChange>> {
    let Some(current) = read_current(runtime, file)? else {
        let deleted = state
            .hash(&file.display_target)
            .is_some_and(|last| blake2_hex(&file.bytes) == last);
        return Ok(Some(if deleted {
            FileChange::Deleted
        } else {
            FileChange::New
        }));
    };
    if current == file.bytes {
        return Ok(None);
    }
    let Some(last) = state.hash(&file.display_target) else {
        return Ok(Some(FileChange::Conflict));
    };
    Ok(Some(if blake2_hex(&current) == last {
        FileChange::Update
    } else if blake2_hex(&file.bytes) == last {
        FileChange::Edited
    } else {
        FileChange::Conflict
    }))
}

/// True when `deploy apply` has something to write for the artifact.
pub(crate) fn has_changes(
    runtime: &Runtime,
    state: &DeployState,
    plan: &Plan,
    artifact_id: &str,
    include_edited: bool,
) -> Result<bool> {
    for file in plan.files.iter().filter(|f| f.artifact_id == artifact_id) {
        let change = classify(runtime, state, file)?;
        if change.is_some_and(|change| include_edited || !change.is_yours()) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Targets that enabled artifacts other than `artifact_id` already deploy.
pub(crate) fn owned_by_others(
    runtime: &Runtime,
    artifact_id: &str,
) -> Result<BTreeMap<PathBuf, String>> {
    // Without a workspace config nothing is enabled yet.
    if !runtime.dotted_path().exists() {
        return Ok(BTreeMap::new());
    }
    Ok(build_plan(runtime, None)?
        .files
        .into_iter()
        .filter(|file| file.artifact_id != artifact_id)
        .map(|file| (file.display_target, file.artifact_id))
        .collect())
}

/// Files dotted generates or keeps for itself; adopting them would feed back into itself.
pub(crate) fn is_own_path(runtime: &Runtime, path: &Path) -> bool {
    path.starts_with(&runtime.dotted_dir)
        || path.starts_with(runtime.backup_root())
        || path.starts_with(runtime.home_dir.join(".local/state/dotted"))
        || runtime
            .dotted
            .config
            .env_path
            .iter()
            .any(|env| path == runtime.resolve_tilde(env))
}

pub(crate) struct NewFile {
    /// Where the file is on the system.
    pub(crate) path: PathBuf,
    pub(crate) display: PathBuf,
    /// Where it would be stored in the artifact.
    pub(crate) source: PathBuf,
}

/// Files added inside folders the artifact adopted as a whole.
pub(crate) fn new_in_folders(
    runtime: &Runtime,
    plan: &Plan,
    artifact: &Artifact,
) -> Result<Vec<NewFile>> {
    let managed: BTreeSet<&Path> = plan
        .files
        .iter()
        .map(|file| file.display_target.as_path())
        .collect();
    let others = owned_by_others(runtime, &artifact.id)?;
    let ignored = |path: &Path| {
        matches_any_glob(path, &plan.ignored_files)
            || path
                .ancestors()
                .any(|parent| matches_any_glob(parent, &plan.ignored_folders))
    };
    let mut found = BTreeMap::new();
    for folder in &artifact.bin.config.folders {
        let (root, _) = map_artifact_path(runtime, Path::new(folder))?;
        let walk = walkdir::WalkDir::new(&root)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| entry.file_name() != ".git");
        for entry in walk {
            // A missing folder simply has no new files.
            let Ok(entry) = entry else { continue };
            let kind = entry.file_type();
            if !(kind.is_file() || kind.is_symlink()) || entry.file_name() == BIN_TOML {
                continue;
            }
            let relative = Path::new(folder).join(entry.path().strip_prefix(&root)?);
            let source = artifact.dir.join(&relative);
            let (_, display) = map_artifact_path(runtime, &relative)?;
            if fs::symlink_metadata(&source).is_ok()
                || managed.contains(display.as_path())
                || others.contains_key(&display)
                || is_own_path(runtime, &display)
                || ignored(&display)
            {
                continue;
            }
            found.insert(
                display.clone(),
                NewFile {
                    path: entry.path().to_path_buf(),
                    display,
                    source,
                },
            );
        }
    }
    Ok(found.into_values().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn planned_file(target: PathBuf, bytes: &[u8]) -> PlannedFile {
        PlannedFile {
            artifact_id: "/test".to_owned(),
            source: PathBuf::from("source"),
            target: target.clone(),
            display_target: target,
            text: None,
            link: None,
            bytes: bytes.to_vec(),
        }
    }

    fn runtime() -> Runtime {
        Runtime {
            dotted_dir: PathBuf::from("/nonexistent"),
            home_dir: PathBuf::from("/nonexistent"),
            root_dir: PathBuf::from("/"),
            user: "user".to_owned(),
            device: "device".to_owned(),
            distro: "archlinux".to_owned(),
            no_color: true,
            dotted: crate::types::DottedFile::default(),
        }
    }

    #[test]
    fn classifies_missing_and_equal_files() {
        let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
        let target = temp.path().join("file");
        let file = planned_file(target.clone(), b"content");
        assert_eq!(
            classify(&runtime(), &DeployState::default(), &file)
                .unwrap_or_else(|error| panic!("classify: {error}")),
            Some(FileChange::New)
        );

        std::fs::write(&target, b"content").unwrap_or_else(|error| panic!("write: {error}"));
        assert_eq!(
            classify(&runtime(), &DeployState::default(), &file)
                .unwrap_or_else(|error| panic!("classify: {error}")),
            None
        );
    }

    #[test]
    fn classifies_changed_files() {
        let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
        let target = temp.path().join("file");
        std::fs::write(&target, b"old").unwrap_or_else(|error| panic!("write: {error}"));
        let file = planned_file(target, b"new");
        assert_eq!(
            classify(&runtime(), &DeployState::default(), &file)
                .unwrap_or_else(|error| panic!("classify: {error}")),
            Some(FileChange::Conflict)
        );
    }

    #[test]
    fn classifies_who_changed_a_file() {
        let temp = TempDir::new().unwrap_or_else(|error| panic!("temp dir: {error}"));
        let target = temp.path().join("file");
        let mut state = DeployState::default();
        state.record(&target, "/test", b"old");
        let change = |current: &[u8], planned: &[u8]| {
            std::fs::write(&target, current).unwrap_or_else(|error| panic!("write: {error}"));
            classify(&runtime(), &state, &planned_file(target.clone(), planned))
                .unwrap_or_else(|error| panic!("classify: {error}"))
        };
        assert_eq!(change(b"old", b"new"), Some(FileChange::Update));
        assert_eq!(change(b"mine", b"old"), Some(FileChange::Edited));
        assert_eq!(change(b"mine", b"new"), Some(FileChange::Conflict));
        assert_eq!(change(b"new", b"new"), None);
    }
}
