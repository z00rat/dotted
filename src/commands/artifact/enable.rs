/// CLI Command: `artifact enable <artifact_ids...>`
///
/// What it does:
/// Enables one or more artifacts on the current device for the current user.
///
/// Variations:
/// None (requires one or more `artifact_id` arguments).
///
/// Decisions & Logic Branches:
/// - Fails if any specified `artifact_id` does not exist in the workspace.
/// - Reads the current user's settings file (creating a default template if it does not exist).
/// - Inserts all `artifact_ids` into the settings' `enable` list and removes them from the `disable` list.
/// - Writes the updated settings back to the TOML file.
use color_eyre::eyre::{Result, bail};
use std::collections::{BTreeMap, BTreeSet};

use crate::commands::lib::settings_path;
use crate::plan::build_plan;
use crate::plan::discover_artifacts;
use crate::types::{Runtime, SettingsFile};
use crate::utils::state::DeployState;
use crate::utils::style;

pub fn run(runtime: &Runtime, artifact_ids: &[String]) -> Result<()> {
    let artifacts = discover_artifacts(runtime)?;
    for artifact_id in artifact_ids {
        if !artifacts.contains_key(artifact_id) {
            bail!("artifact not found: {artifact_id}");
        }
    }
    // Refuse before writing anything if two artifacts would deploy the same path.
    let mut owners: BTreeMap<_, _> = build_plan(runtime, None)?
        .files
        .into_iter()
        .map(|file| (file.display_target, file.artifact_id))
        .collect();
    for artifact_id in artifact_ids {
        for file in build_plan(runtime, Some(artifact_id))?.files {
            if let Some(owner) = owners.insert(file.display_target.clone(), artifact_id.clone())
                && owner != *artifact_id
            {
                bail!(
                    "cannot enable {artifact_id}: {} already belongs to {owner}",
                    runtime.display_path(&file.display_target).display()
                );
            }
        }
    }
    let path = settings_path(runtime);
    let mut file: SettingsFile = if path.exists() {
        crate::types::read_toml(&path)?
    } else {
        SettingsFile::default()
    };
    let mut enable: BTreeSet<String> = file.artifacts.enable.into_iter().collect();
    let mut disable: BTreeSet<String> = file.artifacts.disable.into_iter().collect();

    for artifact_id in artifact_ids {
        enable.insert(artifact_id.clone());
        disable.remove(artifact_id);
    }

    let mut state = DeployState::load(runtime)?;
    for artifact_id in artifact_ids {
        state.forget_missing(runtime, artifact_id);
    }
    state.save(runtime)?;

    file.artifacts.enable = enable.into_iter().collect();
    file.artifacts.disable = disable.into_iter().collect();
    crate::types::write_toml(&path, &file)?;
    for artifact_id in artifact_ids {
        println!("Enabled {}", style(artifact_id, "32;1", runtime));
    }
    Ok(())
}
