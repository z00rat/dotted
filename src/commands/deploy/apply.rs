/// CLI Command: `deploy apply [artifact] [-y]`
///
/// What it does:
/// Applies planned file and generated-environment changes, and prints copyable commands for external installs.
///
/// Variations:
/// 1. `artifact` provided: Applies only changes and dependencies associated with that specific artifact.
/// 2. `-y` / `--yes` provided: Skips every confirmation prompt.
/// 3. `-y` not provided: Asks per artifact, and before replacing a differing or hand-edited file.
///    Only an explicit yes proceeds; Enter or end of input declines.
///
/// Decisions & Logic Branches:
/// - Builds the deployment plan and checks for changes:
///   - Compares target file bytes against planned source bytes.
///   - Verifies missing native packages, Flatpaks, and downloads for command output.
/// - Leaves files only you edited, unless `--force`.
/// - Exits early with "No changes to apply" if the system is fully up to date.
/// - Never installs packages; it prints those commands.
/// - Lists missing downloads and service changes, and runs them after one confirmation.
/// - Copies/deploys pending files to their targets.
/// - Prints shell-ready commands for missing packages and Flatpaks.
/// - Writes generated environment variables to the configured environment path.
use color_eyre::eyre::Result;

use crate::commands::deploy::files::{self, FileChange};
use crate::commands::deployment::{apply_file, print_package_commands, write_env_file};
use crate::commands::external;
use crate::commands::lib::print_plan_extras;
use crate::plan::build_plan;
use crate::types::{DownloadInstall, DownloadState, Runtime};
use crate::utils::state::DeployState;
use crate::utils::{confirm, style};

fn print_artifact_changes(
    runtime: &Runtime,
    state: &DeployState,
    art: &crate::types::Artifact,
    plan: &crate::types::Plan,
) -> Result<()> {
    println!("Changes for {}:", art.id);
    for file in plan.files.iter().filter(|file| file.artifact_id == art.id) {
        if let Some(change) = files::classify(runtime, state, file)? {
            let (label, color) = change.label();
            println!(
                "  {} {} -> {}",
                style(label, color, runtime),
                runtime.display_path(&file.source).display(),
                runtime.display_path(&file.display_target).display()
            );
        }
    }

    let mut missing_pkgs = Vec::new();
    for (distro, pkg_set) in &art.bin.distro {
        for pkg in &pkg_set.packages {
            if !crate::utils::is_package_installed(distro, pkg) {
                missing_pkgs.push(format!("native ({distro}): {pkg}"));
            }
        }
    }
    for flatpak in &art.bin.flatpak.packages {
        if !crate::utils::is_flatpak_installed(flatpak) {
            missing_pkgs.push(format!("flatpak: {flatpak}"));
        }
    }
    for download in plan.downloads.iter().filter(|d| d.artifact_id == art.id) {
        if download.state() != DownloadState::Installed {
            let install = match download.install {
                DownloadInstall::Local => "local",
                DownloadInstall::System => "system",
            };
            missing_pkgs.push(format!(
                "download ({install}): {}",
                runtime.display_path(&download.display_path).display()
            ));
        }
    }

    if !missing_pkgs.is_empty() {
        println!("  Packages/Downloads to install:");
        for pkg in missing_pkgs {
            println!("    - {pkg}");
        }
    }
    Ok(())
}

pub fn run(runtime: &Runtime, args: &crate::cli::ApplyArgs) -> Result<()> {
    let plan = build_plan(runtime, args.artifact.as_deref())?;

    let mut state = DeployState::load(runtime)?;

    // Remember files that already match, and leave your own edits alone.
    for file in &plan.files {
        match files::classify(runtime, &state, file)? {
            None => state.record(&file.display_target, &file.artifact_id, &file.bytes),
            Some(change) if change.is_yours() && !args.force => println!(
                "kept your change: {} {} (`dotted sync` saves it, `--force` undoes it)",
                change.label().0,
                runtime.display_path(&file.display_target).display()
            ),
            Some(_) => {}
        }
    }
    state.save(runtime)?;

    let mut artifacts_to_apply = Vec::new();
    for art in &plan.artifacts {
        if files::has_changes(runtime, &state, &plan, &art.id, args.force)? {
            artifacts_to_apply.push(art.clone());
        }
    }

    if artifacts_to_apply.is_empty() {
        let packages = print_package_commands(runtime, &plan)?;
        write_env_file(runtime, &plan, args.yes)?;
        let actions = external::run(runtime, &plan, args.yes)?;
        if !packages && !actions {
            println!("No changes to apply.");
        }
        return Ok(());
    }

    for art in artifacts_to_apply {
        if !args.yes {
            print_artifact_changes(runtime, &state, &art, &plan)?;
        }

        if !args.yes && !confirm(&format!("apply {}?", art.id), runtime.no_color)? {
            continue;
        }

        for file in plan.files.iter().filter(|file| file.artifact_id == art.id) {
            let change = files::classify(runtime, &state, file)?;
            if change.is_some_and(FileChange::is_yours) && !args.force {
                continue;
            }
            if change == Some(FileChange::Conflict) && args.yes && !args.force {
                println!(
                    "skip conflict: {} (run without -y to choose, or use --force)",
                    runtime.display_path(&file.display_target).display()
                );
                continue;
            }
            let update = change == Some(FileChange::Update);
            if let Some(bytes) = apply_file(runtime, file, args.yes, update)? {
                state.record(&file.display_target, &file.artifact_id, &bytes);
                state.save(runtime)?;
            }
        }
    }
    print_package_commands(runtime, &plan)?;
    write_env_file(runtime, &plan, args.yes)?;
    external::run(runtime, &plan, args.yes)?;
    print_plan_extras(runtime, &plan, None);
    Ok(())
}
