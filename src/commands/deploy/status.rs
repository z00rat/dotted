/// CLI Command: `deploy status [artifact] [--filter <artifacts|files|env|packages|downloads>]`
///
/// What it does:
/// Displays host information, active artifacts, pending file changes (new or modified files), and required package installations.
///
/// Variations:
/// 1. `artifact` filter provided: Restricts status checks to files and packages from that specific artifact.
/// 2. `--filter` provided: Limits output to the selected status category.
///
/// Decisions & Logic Branches:
/// - Builds the deployment plan based on current settings and active artifacts.
/// - Iterates over all planned files:
///   - Skips files that are already deployed and have identical contents.
///   - Marks differing files by who changed them: `[update]`, `[edited]` or `[conflict]`.
///   - Marks non-existent files as `[new]`.
/// - Prints the status of environment variables, packages, flatpaks, and downloads matching the filter.
use color_eyre::eyre::Result;

use crate::cli::OutputFormat;

use crate::commands::deploy::files::{self, FileChange};
use crate::commands::lib::print_plan_extras;
use crate::plan::build_plan;
use crate::types::{DownloadState, Runtime};
use crate::utils::state::DeployState;
use crate::utils::style;

fn print_artifact_files_status(
    runtime: &Runtime,
    state: &DeployState,
    plan: &crate::types::Plan,
    art_id: &str,
    indent: &str,
) -> Result<()> {
    let art_files: Vec<_> = plan
        .files
        .iter()
        .filter(|f| f.artifact_id == art_id)
        .collect();
    for file in art_files {
        if let Some(change) = files::classify(runtime, state, file)? {
            let (label, color) = change.label();
            println!(
                "{indent}{} {} -> {}",
                style(label, color, runtime),
                runtime.display_path(&file.source).display(),
                runtime.display_path(&file.display_target).display()
            );
        }
    }
    Ok(())
}

fn print_artifact_environment(artifact: &crate::types::Artifact) {
    if artifact.bin.env.is_empty() {
        return;
    }
    println!("    env:");
    for (key, value) in &artifact.bin.env {
        println!("      {key} = \"{value}\"");
    }
}

fn print_artifact_packages(runtime: &Runtime, artifact: &crate::types::Artifact) {
    if artifact.bin.distro.is_empty() && artifact.bin.flatpak.packages.is_empty() {
        return;
    }
    println!("    packages:");
    for (distro, package_set) in &artifact.bin.distro {
        for package in &package_set.packages {
            let tag = if crate::utils::is_package_installed(distro, package) {
                style("[installed]", "34", runtime)
            } else {
                style("[missing]", "32", runtime)
            };
            println!("      {tag} native ({distro}): {package}");
        }
    }
    for flatpak in &artifact.bin.flatpak.packages {
        let tag = if crate::utils::is_flatpak_installed(flatpak) {
            style("[installed]", "34", runtime)
        } else {
            style("[missing]", "32", runtime)
        };
        println!("      {tag} flatpak: {flatpak}");
    }
}

fn print_artifact_services(runtime: &Runtime, artifact: &crate::types::Artifact) {
    if artifact.bin.services.is_empty() {
        return;
    }
    println!("    services:");
    for (scope, service_set) in &artifact.bin.services {
        if service_set.all().next().is_none() {
            continue;
        }
        println!("      {scope}:");
        for unit in service_set.all() {
            let enabled = crate::utils::is_service_enabled(scope, unit);
            let active = crate::utils::is_service_active(scope, unit);
            let status = match (enabled, active) {
                (true, true) => style("[active & enabled]", "34", runtime),
                (true, false) => style("[inactive & enabled]", "33", runtime),
                (false, true) => style("[active & disabled]", "33", runtime),
                (false, false) => style("[disabled]", "32", runtime),
            };
            println!("        {status} {unit}");
        }
    }
}

fn print_artifact_downloads(runtime: &Runtime, plan: &crate::types::Plan, artifact_id: &str) {
    let downloads: Vec<_> = plan
        .downloads
        .iter()
        .filter(|download| download.artifact_id == artifact_id)
        .collect();
    if downloads.is_empty() {
        return;
    }
    println!("    downloads:");
    for download in downloads {
        let tag = match download.state() {
            DownloadState::Installed => style("[installed]", "34", runtime),
            DownloadState::Missing => style("[missing]", "32", runtime),
            DownloadState::Mismatch => style("[mismatch]", "31", runtime),
        };
        println!(
            "      {tag} {} -> {}",
            download.url_or_zip_url(),
            download.display_path.display()
        );
    }
}

fn print_artifacts_section(
    runtime: &Runtime,
    state: &DeployState,
    plan: &crate::types::Plan,
    show: impl Fn(&str) -> bool,
) -> Result<()> {
    println!("artifacts:");
    for artifact in &plan.artifacts {
        println!(
            "  {} r{} ({}) - {}",
            style(&artifact.id, "36;1", runtime),
            artifact.revision,
            artifact.name,
            artifact.description
        );
        if show("files")
            && plan
                .files
                .iter()
                .filter(|file| file.artifact_id == artifact.id)
                .try_fold(false, |any, file| {
                    Ok::<_, color_eyre::eyre::Report>(
                        any || files::classify(runtime, state, file)?.is_some(),
                    )
                })?
        {
            println!("    files:");
            print_artifact_files_status(runtime, state, plan, &artifact.id, "      ")?;
        }
        if show("env") {
            print_artifact_environment(artifact);
        }
        if show("packages") {
            print_artifact_packages(runtime, artifact);
        }
        if show("services") {
            print_artifact_services(runtime, artifact);
        }
        if show("downloads") {
            print_artifact_downloads(runtime, plan, &artifact.id);
        }
    }
    Ok(())
}

/// Files an enabled artifact once deployed but no longer contains.
fn print_left_on_disk(runtime: &Runtime, state: &DeployState, plan: &crate::types::Plan) {
    let managed: Vec<_> = plan
        .files
        .iter()
        .map(|file| file.display_target.as_path())
        .collect();
    for artifact in &plan.artifacts {
        for path in state.left_on_disk(runtime, &artifact.id, &managed) {
            println!(
                "warning: {} was removed from {} but is still on disk",
                runtime.display_path(&path).display(),
                artifact.id
            );
        }
    }
}

fn structured_files(runtime: &Runtime, plan: &crate::types::Plan) -> Result<serde_json::Value> {
    let state = DeployState::load(runtime)?;
    let mut files = Vec::new();
    for file in &plan.files {
        let (status, changed_by) = match files::classify(runtime, &state, file)? {
            Some(FileChange::New) => ("new", "artifact"),
            Some(FileChange::Update) => ("change", "artifact"),
            Some(FileChange::Edited) => ("change", "you"),
            Some(FileChange::Deleted) => ("deleted", "you"),
            Some(FileChange::Conflict) => ("change", "unknown"),
            None => continue,
        };
        files.push(serde_json::json!({
            "artifact": file.artifact_id,
            "status": status,
            "changed_by": changed_by,
            "source": runtime.display_path(&file.source).display().to_string(),
            "target": runtime.display_path(&file.display_target).display().to_string(),
        }));
    }
    Ok(serde_json::json!(files))
}

fn structured_env(plan: &crate::types::Plan) -> serde_json::Value {
    let values = plan
        .artifacts
        .iter()
        .flat_map(|artifact| {
            artifact.bin.env.iter().map(|(key, value)| {
                serde_json::json!({"artifact": artifact.id, "key": key, "value": value})
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!(values)
}

fn structured_packages(plan: &crate::types::Plan) -> serde_json::Value {
    let mut packages = Vec::new();
    for artifact in &plan.artifacts {
        for (distro, set) in &artifact.bin.distro {
            for name in &set.packages {
                packages.push(serde_json::json!({
                    "artifact": artifact.id,
                    "manager": distro,
                    "name": name,
                    "installed": crate::utils::is_package_installed(distro, name),
                }));
            }
        }
        for name in &artifact.bin.flatpak.packages {
            packages.push(serde_json::json!({
                "artifact": artifact.id,
                "manager": "flatpak",
                "name": name,
                "installed": crate::utils::is_flatpak_installed(name),
            }));
        }
    }
    serde_json::json!(packages)
}

fn structured_services(plan: &crate::types::Plan) -> serde_json::Value {
    let services = plan
        .artifacts
        .iter()
        .flat_map(|artifact| {
            artifact.bin.services.iter().flat_map(move |(scope, set)| {
                set.all().map(move |unit| {
                    serde_json::json!({
                        "artifact": artifact.id,
                        "scope": scope,
                        "unit": unit,
                        "enabled": crate::utils::is_service_enabled(scope, unit),
                        "active": crate::utils::is_service_active(scope, unit),
                    })
                })
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!(services)
}

fn structured_downloads(runtime: &Runtime, plan: &crate::types::Plan) -> serde_json::Value {
    let downloads = plan
        .downloads
        .iter()
        .map(|download| {
            let (url, archive_entry) = match &download.source {
                crate::types::DownloadSource::Url(url) => (url.as_str(), ""),
                crate::types::DownloadSource::Zip { url, path } => (url.as_str(), path.as_str()),
            };
            let install = match download.install {
                crate::types::DownloadInstall::Local => "local",
                crate::types::DownloadInstall::System => "system",
            };
            serde_json::json!({
                "artifact": download.artifact_id,
                "url": url,
                "archive_entry": archive_entry,
                "path": runtime.display_path(&download.display_path).display().to_string(),
                "install": install,
                "installed": download.install_path.exists(),
                "hash_mismatch": download.state() == DownloadState::Mismatch,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!(downloads)
}

fn print_structured_status(
    runtime: &Runtime,
    plan: &crate::types::Plan,
    filter: Option<&str>,
    format: &OutputFormat,
) -> Result<()> {
    let show = |section: &str| filter.is_none_or(|value| value == section);
    let mut output = serde_json::Map::new();
    output.insert("device".into(), serde_json::json!(runtime.device));
    output.insert("user".into(), serde_json::json!(runtime.user));
    output.insert(
        "workspace".into(),
        serde_json::json!(
            runtime
                .display_path(&runtime.dotted_dir)
                .display()
                .to_string()
        ),
    );
    if show("artifacts") {
        output.insert(
            "artifacts".into(),
            serde_json::json!(
                plan.artifacts
                    .iter()
                    .map(|item| serde_json::json!({
                        "id": item.id,
                        "name": item.name,
                        "revision": item.revision,
                        "description": item.description,
                    }))
                    .collect::<Vec<_>>()
            ),
        );
    }
    if show("files") {
        output.insert("files".into(), structured_files(runtime, plan)?);
    }
    if show("env") {
        output.insert("env".into(), structured_env(plan));
    }
    if show("packages") {
        output.insert("packages".into(), structured_packages(plan));
    }
    if show("services") {
        output.insert("services".into(), structured_services(plan));
    }
    if show("downloads") {
        output.insert("downloads".into(), structured_downloads(runtime, plan));
    }
    crate::utils::output::print_structured(format, &output)
}

pub fn run(
    runtime: &Runtime,
    artifact: Option<&str>,
    filter: Option<&str>,
    format: &OutputFormat,
) -> Result<()> {
    let plan = build_plan(runtime, artifact)?;

    let show = |section: &str| filter.is_none_or(|f| f == section);

    if !matches!(format, OutputFormat::Human) {
        return print_structured_status(runtime, &plan, filter, format);
    }

    let state = DeployState::load(runtime)?;
    println!("device: {}", runtime.device);
    println!("user: {}", runtime.user);
    println!(
        "dotted: {}",
        runtime.display_path(&runtime.dotted_dir).display()
    );
    println!();

    if show("artifacts") {
        print_artifacts_section(runtime, &state, &plan, show)?;
    } else {
        if show("files") {
            println!("files:");
            for file in &plan.files {
                if let Some(change) = files::classify(runtime, &state, file)? {
                    let (label, color) = change.label();
                    println!(
                        "  {} {} {} -> {}",
                        style(label, color, runtime),
                        file.artifact_id,
                        runtime.display_path(&file.source).display(),
                        runtime.display_path(&file.display_target).display()
                    );
                }
            }
        }
        print_plan_extras(runtime, &plan, filter);
    }
    if show("files") {
        print_left_on_disk(runtime, &state, &plan);
        for artifact in &plan.artifacts {
            for new in files::new_in_folders(runtime, &plan, artifact)? {
                println!(
                    "[untracked] {} is new in a folder of {} (`dotted sync` adds it)",
                    runtime.display_path(&new.display).display(),
                    artifact.id
                );
            }
        }
    }
    Ok(())
}
