//! Symlinks are stored and compared as links, never followed.
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use crate::types::Runtime;

const PREFIX: &[u8] = b"symlink:";

pub(crate) fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

/// Absolute links that stay inside home become relative, so another user name still works.
pub(crate) fn portable(runtime: &Runtime, link: &Path, target: &Path) -> PathBuf {
    let (Some(parent), true) = (
        link.parent(),
        target.starts_with(&runtime.home_dir) && link.starts_with(&runtime.home_dir),
    ) else {
        return target.to_path_buf();
    };
    let from: Vec<_> = parent.components().collect();
    let to: Vec<_> = target.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut relative: PathBuf = from[shared..]
        .iter()
        .map(|_| Component::ParentDir)
        .collect();
    relative.extend(&to[shared..]);
    if relative.as_os_str().is_empty() {
        relative.push(".");
    }
    relative
}

pub(crate) fn link_bytes(target: &Path) -> Vec<u8> {
    [PREFIX, target.as_os_str().as_encoded_bytes()].concat()
}

/// What is at `path`: the portable link text for a symlink, otherwise the contents.
pub(crate) fn fingerprint(runtime: &Runtime, path: &Path) -> io::Result<Vec<u8>> {
    if is_link(path) {
        let target = fs::read_link(path)?;
        return Ok(link_bytes(&portable(runtime, path, &target)));
    }
    fs::read(path)
}

/// Creates or replaces the symlink at `path`. Refuses to replace a directory.
pub(crate) fn make_link(target: &Path, path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::symlink_metadata(path).is_ok() {
        fs::remove_file(path)?;
    }
    std::os::unix::fs::symlink(target, path)
}
