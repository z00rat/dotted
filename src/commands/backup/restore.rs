/// CLI Command: `backup restore <timestamp> [path]`
///
/// What it does:
/// Restores backed up files from a specific backup version back to their original target locations on the filesystem.
///
/// Variations:
/// 1. `path` provided: Restores only the single specified file from the backup version.
/// 2. `path` not provided: Restores all files contained in the backup snapshot.
///
/// Decisions & Logic Branches:
/// - Asks before overwriting a differing file (`-y` skips), and backs that file up first.
/// - Fails if the backup snapshot directory matching the `timestamp` does not exist.
/// - Resolves destination target paths relative to the current system environment.
/// - Restores files using `restore_one`, which copies the file content back, creates any required parent directories, and preserves permissions.
use color_eyre::eyre::{Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::commands::lib::restore_one;
use crate::types::Runtime;
use crate::utils::{backup_file, confirm};

/// Maps a path inside a snapshot (or one typed by the user) to its system path.
/// Older snapshots stored home paths under a literal `~` folder.
fn logical_path(runtime: &Runtime, path: &Path) -> PathBuf {
    if path.starts_with("~") {
        return runtime.resolve_tilde(&path.to_string_lossy());
    }
    PathBuf::from("/").join(path)
}

fn is_same(source: &Path, target: &Path) -> bool {
    match (fs::read_link(source), fs::read_link(target)) {
        (Ok(a), Ok(b)) => a == b,
        (Err(_), Err(_)) => {
            matches!((fs::read(source), fs::read(target)), (Ok(a), Ok(b)) if a == b)
        }
        _ => false,
    }
}

fn restore_checked(runtime: &Runtime, source: &Path, logical: &Path, yes: bool) -> Result<()> {
    let target = runtime.resolve_logical(logical);
    if fs::symlink_metadata(&target).is_ok() {
        if is_same(source, &target) {
            println!("same {}", target.display());
            return Ok(());
        }
        let prompt = format!("Overwrite {}?", target.display());
        if !yes && !confirm(&prompt, runtime.no_color)? {
            println!("skip {}", target.display());
            return Ok(());
        }
        backup_file(runtime, &target, logical)?;
    }
    restore_one(source, &target)
}

pub fn run(runtime: &Runtime, timestamp: &str, path: Option<&Path>, yes: bool) -> Result<()> {
    let root = runtime.backup_root().join(timestamp);
    if !root.exists() {
        bail!("backup timestamp not found: {timestamp}");
    }

    if let Some(single) = path {
        let mut logical = logical_path(runtime, single);
        // A relative path means relative to home, as in the help examples.
        let in_home = runtime.home_dir.join(single);
        if single.is_relative()
            && !single.starts_with("~")
            && fs::symlink_metadata(root.join(in_home.strip_prefix("/").unwrap_or(&in_home)))
                .is_ok()
        {
            logical = in_home;
        }
        let mut source = root.join(logical.strip_prefix("/").unwrap_or(&logical));
        if fs::symlink_metadata(&source).is_err() {
            source = root.join(single.strip_prefix("/").unwrap_or(single));
        }
        if fs::symlink_metadata(&source).is_err() {
            bail!("{} is not in backup {timestamp}", single.display());
        }
        restore_checked(runtime, &source, &logical, yes)?;
    } else {
        for entry in WalkDir::new(&root) {
            let entry = entry?;
            if !entry.file_type().is_file() && !entry.file_type().is_symlink() {
                continue;
            }
            let logical = logical_path(runtime, entry.path().strip_prefix(&root)?);
            restore_checked(runtime, entry.path(), &logical, yes)?;
        }
    }
    Ok(())
}
