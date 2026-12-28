/// CLI Command: `workspace doctor [config|repo|artifact|tool]`
///
/// What it does:
/// Performs a diagnostic system checkup on the dotted workspace configuration and environment.
///
/// Variations:
/// 1. A category provided: Runs only that diagnostic category.
/// 2. No category provided: Runs all diagnostic categories.
///
/// Decisions & Logic Branches:
/// - Finds and parses all workspace configuration TOML files, validating syntax.
/// - Checks the reachability of Git remotes for the Dotted repository and all configured package repositories.
/// - Checks if the directory exists for all configured package repositories.
/// - Checks if any artifact directories lack an `about.toml` file.
/// - Checks if all artifacts marked as enabled in settings are actually present in the workspace.
/// - Infers needed system CLI tools (e.g., package managers like `pacman`/`dnf`/`apt-get`, `flatpak`, `curl`, `unzip`) from the deployment plan and checks if they are installed.
/// - Exits with a failure if one or more problems are detected; otherwise, succeeds.
use color_eyre::eyre::{Result, WrapErr, bail};
use std::fs;

use crate::cli::OutputFormat;
use crate::commands::lib::{
    artifact_dirs_without_about, check_remote_reachability, check_tool, configured_repos,
    control_toml_paths, load_dotted,
};
use crate::plan::{build_plan, discover_artifacts, load_settings};
use crate::types::Runtime;
use crate::utils::style;

fn log(
    prefix: &str,
    text: &str,
    filter: Option<&str>,
    format: &OutputFormat,
    checks: &mut Vec<serde_json::Value>,
) {
    let line = format!("{prefix} {text}");
    let matches = if let Some(f) = filter {
        line.to_lowercase().contains(&f.to_lowercase())
    } else {
        true
    };
    if matches {
        if matches!(format, OutputFormat::Human) {
            println!("{line}");
        } else {
            let status = if prefix.contains("bad") || prefix.contains("missing") {
                "error"
            } else if prefix.contains("info") {
                "warning"
            } else if prefix.trim().is_empty() {
                "info"
            } else {
                "ok"
            };
            checks.push(serde_json::json!({"status": status, "message": text}));
        }
    }
}

fn check_toml_files(
    runtime: &Runtime,
    problems: &mut usize,
    filter: Option<&str>,
    format: &OutputFormat,
    checks: &mut Vec<serde_json::Value>,
) {
    for path in control_toml_paths(runtime) {
        let path_str = runtime.display_path(&path).display().to_string();
        match fs::read_to_string(&path)
            .wrap_err_with(|| format!("read {}", path.display()))
            .and_then(|content| {
                toml::from_str::<toml::Value>(&content)
                    .wrap_err_with(|| format!("parse {}", path.display()))
            }) {
            Ok(_) => log(
                &style("ok", "32", runtime),
                &format!("toml {path_str}"),
                filter,
                format,
                checks,
            ),
            Err(error) => {
                *problems += 1;
                log(
                    &style("bad", "31", runtime),
                    &format!("toml {path_str}: {error:#}"),
                    filter,
                    format,
                    checks,
                );
            }
        }
    }
}

fn check_repos(
    runtime: &Runtime,
    problems: &mut usize,
    filter: Option<&str>,
    format: &OutputFormat,
    checks: &mut Vec<serde_json::Value>,
) -> Result<()> {
    let dotted = load_dotted(runtime)?;
    for repo in configured_repos(&dotted) {
        let path = runtime.dotted_dir.join(&repo.name);
        if path.is_dir() {
            log(
                &style("ok", "32", runtime),
                &format!("repo {} {}", repo.name, path.display()),
                filter,
                format,
                checks,
            );
            check_remote_reachability(
                runtime,
                &path,
                &format!("repo {}", repo.name),
                problems,
                filter,
                !matches!(format, OutputFormat::Human),
                checks,
            );
        } else {
            *problems += 1;
            log(
                &style("missing", "31", runtime),
                &format!("repo {} {}", repo.name, path.display()),
                filter,
                format,
                checks,
            );
        }
    }
    Ok(())
}

fn check_plan_tools(
    runtime: &Runtime,
    problems: &mut usize,
    filter: Option<&str>,
    format: &OutputFormat,
    checks: &mut Vec<serde_json::Value>,
) {
    let plan = build_plan(runtime, None).ok();
    if let Some(plan) = plan {
        for distro in plan.packages.keys() {
            let tool = match distro.as_str() {
                "archlinux" => "pacman",
                "fedora" => "dnf",
                "ubuntu" => "apt-get",
                _ => "",
            };
            if !tool.is_empty() {
                check_tool(
                    runtime,
                    tool,
                    problems,
                    filter,
                    !matches!(format, OutputFormat::Human),
                    checks,
                );
            }
        }
        if !plan.flatpaks.is_empty() {
            check_tool(
                runtime,
                "flatpak",
                problems,
                filter,
                !matches!(format, OutputFormat::Human),
                checks,
            );
        }
        if plan
            .downloads
            .iter()
            .any(|download| download.hash.is_some())
        {
            check_tool(
                runtime,
                "b2sum",
                problems,
                filter,
                !matches!(format, OutputFormat::Human),
                checks,
            );
        }
        if !plan.downloads.is_empty() {
            check_tool(
                runtime,
                "curl",
                problems,
                filter,
                !matches!(format, OutputFormat::Human),
                checks,
            );
            if plan
                .downloads
                .iter()
                .any(|download| matches!(download.source, crate::types::DownloadSource::Zip { .. }))
            {
                check_tool(
                    runtime,
                    "unzip",
                    problems,
                    filter,
                    !matches!(format, OutputFormat::Human),
                    checks,
                );
            }
        }
    }
}

fn check_file_permissions(
    runtime: &Runtime,
    problems: &mut usize,
    filter: Option<&str>,
    format: &OutputFormat,
    checks: &mut Vec<serde_json::Value>,
) {
    if !runtime.dotted_dir.exists() {
        return;
    }

    #[cfg(unix)]
    let is_root = nix::unistd::geteuid().is_root();
    #[cfg(not(unix))]
    let is_root = false;

    let mut root_owned_paths = Vec::new();
    for entry in walkdir::WalkDir::new(&runtime.dotted_dir)
        .into_iter()
        .flatten()
    {
        if crate::utils::is_root_owned(entry.path()) {
            root_owned_paths.push(entry.path().to_path_buf());
        }
    }

    if root_owned_paths.is_empty() {
        log(
            &style("ok", "32", runtime),
            "workspace file ownership",
            filter,
            format,
            checks,
        );
        return;
    }

    if is_root {
        log(
            &style("info", "33", runtime),
            &format!(
                "fixing root ownership on {} item(s) in workspace...",
                root_owned_paths.len()
            ),
            filter,
            format,
            checks,
        );
        if crate::utils::chown_path_tree_if_root(runtime, &runtime.dotted_dir).is_ok() {
            log(
                &style("ok", "32", runtime),
                "fixed root ownership on workspace files",
                filter,
                format,
                checks,
            );
        } else {
            *problems += 1;
            log(
                &style("bad", "31", runtime),
                "failed to fix root ownership on workspace files",
                filter,
                format,
                checks,
            );
        }
    } else {
        *problems += 1;
        log(
            &style("bad", "31", runtime),
            &format!(
                "{} item(s) in workspace are owned by root (run 'sudo dotted workspace doctor' to fix ownership)",
                root_owned_paths.len()
            ),
            filter,
            format,
            checks,
        );
    }
}

pub fn run(runtime: &Runtime, filter: Option<&str>, format: &OutputFormat) -> Result<()> {
    let enabled = |name: &str| filter.is_none_or(|f| f == name);
    let mut problems = 0usize;
    let mut checks = Vec::new();

    log(
        "",
        &format!(
            "checking {}",
            runtime.display_path(&runtime.dotted_dir).display()
        ),
        None,
        format,
        &mut checks,
    );

    if enabled("config") {
        check_toml_files(runtime, &mut problems, None, format, &mut checks);
        check_file_permissions(runtime, &mut problems, None, format, &mut checks);
    }

    if enabled("repo") {
        check_remote_reachability(
            runtime,
            &runtime.dotted_dir,
            "Dotted repository",
            &mut problems,
            None,
            !matches!(format, OutputFormat::Human),
            &mut checks,
        );
    }

    if enabled("repo") {
        check_repos(runtime, &mut problems, None, format, &mut checks)?;
    }

    let artifacts = discover_artifacts(runtime)?;
    if enabled("artifact") {
        for (repo, name, dir) in artifact_dirs_without_about(runtime)? {
            problems += 1;
            log(
                "",
                &format!(
                    "artifact folder without [about] entry: {repo}/{name} {}",
                    dir.display()
                ),
                None,
                format,
                &mut checks,
            );
        }
        let settings = load_settings(runtime)?;
        for id in &settings.enable {
            if artifacts.contains_key(id) {
                log(
                    &style("ok", "32", runtime),
                    &format!("enabled {id}"),
                    None,
                    format,
                    &mut checks,
                );
            } else {
                problems += 1;
                log(
                    &style("missing", "31", runtime),
                    &format!("enabled artifact {id}"),
                    None,
                    format,
                    &mut checks,
                );
            }
        }
    }

    if enabled("tool") {
        check_plan_tools(runtime, &mut problems, None, format, &mut checks);
    }

    if problems == 0 {
        log(
            "",
            &style("Doctor: ok", "32", runtime),
            None,
            format,
            &mut checks,
        );
    }
    if !matches!(format, OutputFormat::Human) {
        crate::utils::output::print_structured(
            format,
            &serde_json::json!({"ok": problems == 0, "problems": problems, "checks": checks}),
        )?;
    }
    if problems == 0 {
        Ok(())
    } else {
        bail!("doctor found {problems} problem(s)")
    }
}
