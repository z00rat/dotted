/// CLI Command: `sync [artifact] [-y]`
///
/// What it does:
/// Saves system files you edited back into their artifacts.
///
/// Decisions & Logic Branches:
/// - Without an artifact, checks enabled artifacts. A named artifact may be disabled.
/// - Shows each diff and asks before saving; the old artifact copy is backed up.
/// - `-y` saves your edits but skips files where the artifact changed too.
/// - Files that use replacement values must be edited by hand.
/// - Offers to add files that are new in a folder adopted as a whole, and to remove
///   files you deleted. `-y` does neither.
/// - Does not commit; `workspace push` does that.
use color_eyre::eyre::{Result, WrapErr};
use std::fs;

use crate::commands::deploy::files::{self, FileChange};
use crate::plan::build_plan;
use crate::types::{Plan, Runtime};
use crate::utils::state::DeployState;
use crate::utils::{backup_file, confirm, print_line_diff, style};

pub fn run(runtime: &Runtime, artifact: Option<&str>, yes: bool) -> Result<()> {
    let plan = build_plan(runtime, artifact)?;
    let mut state = DeployState::load(runtime)?;
    let mut found = false;

    for file in &plan.files {
        let change = files::classify(runtime, &state, file)?;
        if change == Some(FileChange::Deleted) {
            found = true;
            let target = runtime.display_path(&file.display_target);
            let prompt = format!(
                "You deleted {}. Remove it from {} too?",
                target.display(),
                file.artifact_id
            );
            // Removing is never automatic, so -y does not cover it.
            if yes {
                println!("skip deleted {}: run sync without -y", target.display());
            } else if confirm(&prompt, runtime.no_color)? {
                backup_file(runtime, &file.source, &file.source)?;
                fs::remove_file(&file.source)?;
                state.forget(&file.display_target);
                state.save(runtime)?;
                println!("{} {}", style("removed", "33", runtime), target.display());
            }
            continue;
        }
        let both = match change {
            Some(FileChange::Edited) => false,
            Some(FileChange::Conflict) => true,
            _ => continue,
        };
        let Some(current) = files::read_current(runtime, file)? else {
            continue;
        };
        found = true;
        let target = runtime.display_path(&file.display_target);
        let source = crate::utils::link::fingerprint(runtime, &file.source)?;
        let source = file.link.as_ref().map_or(source, |_| file.bytes.clone());
        if source != file.bytes {
            println!(
                "{} uses replacement values. Edit {} by hand.",
                target.display(),
                runtime.display_path(&file.source).display()
            );
            continue;
        }
        match (std::str::from_utf8(&source), std::str::from_utf8(&current)) {
            (Ok(old), Ok(new)) => print_line_diff("Artifact", "Yours", old, new, runtime),
            _ => println!("{}: binary content differs", target.display()),
        }
        if both && yes {
            println!(
                "skip {}: the artifact may have changed too. Run sync without -y.",
                target.display()
            );
            continue;
        }
        let note = if both {
            " This replaces the artifact copy, which may hold changes of its own."
        } else {
            ""
        };
        let prompt = format!("Save {} into {}?{note}", target.display(), file.artifact_id);
        if !yes && !confirm(&prompt, runtime.no_color)? {
            continue;
        }
        backup_file(runtime, &file.source, &file.source)?;
        if crate::utils::link::is_link(&file.target) {
            let target = fs::read_link(&file.target)?;
            let target = crate::utils::link::portable(runtime, &file.target, &target);
            crate::utils::link::make_link(&target, &file.source)?;
        } else {
            if crate::utils::link::is_link(&file.source) {
                fs::remove_file(&file.source)?;
            }
            fs::write(&file.source, &current)
                .wrap_err_with(|| format!("write {}", file.source.display()))?;
        }
        state.record(&file.display_target, &file.artifact_id, &current);
        state.save(runtime)?;
        println!("{} {}", style("saved", "32", runtime), target.display());
    }

    found |= add_new_files(runtime, &plan, &mut state, yes)?;

    if !found {
        println!("Nothing to sync.");
    }
    Ok(())
}

/// Offers files that appeared inside adopted folders. Returns whether any were found.
fn add_new_files(
    runtime: &Runtime,
    plan: &Plan,
    state: &mut DeployState,
    yes: bool,
) -> Result<bool> {
    let mut found = false;
    let replace = crate::plan::load_settings(runtime)?.replace;
    for artifact in &plan.artifacts {
        for new in files::new_in_folders(runtime, plan, artifact)? {
            found = true;
            let shown = runtime.display_path(&new.display);
            let bytes = crate::utils::link::fingerprint(runtime, &new.path)?;
            let text = String::from_utf8_lossy(&bytes);
            if replace
                .values()
                .any(|value| !value.is_empty() && text.contains(value))
            {
                println!(
                    "skip new {}: it contains a replacement value. Add it by hand.",
                    shown.display()
                );
                continue;
            }
            // New files may hold secrets or caches, so -y does not cover them.
            if yes {
                println!("skip new {}: run sync without -y", shown.display());
                continue;
            }
            let prompt = format!("Add new file {} to {}?", shown.display(), artifact.id);
            if !confirm(&prompt, runtime.no_color)? {
                continue;
            }
            if let Some(parent) = new.source.parent() {
                fs::create_dir_all(parent)?;
            }
            if crate::utils::link::is_link(&new.path) {
                let target = fs::read_link(&new.path)?;
                let target = crate::utils::link::portable(runtime, &new.path, &target);
                crate::utils::link::make_link(&target, &new.source)?;
            } else {
                fs::copy(&new.path, &new.source)?;
            }
            crate::utils::chown_path_tree_if_root(runtime, &new.source)?;
            state.record(&new.display, &artifact.id, &bytes);
            state.save(runtime)?;
            println!("{} {}", style("added", "32", runtime), shown.display());
        }
    }
    Ok(found)
}
