use crate::commands::lib::control_toml_paths;
use crate::types::Runtime;
use crate::utils::{backup_file, confirm, style};
/// CLI Command: `workspace format`
///
/// What it does:
/// Formats all `dotted` configuration TOML files (`[dotted].toml`, `[local].toml`, `[settings]/**/*.toml`, `[about].toml`, and `[bin].toml`).
///
/// Variations:
/// 1. Run without arguments: Formats `dotted` configuration TOML files in the active workspace.
///
/// Decisions & Logic Branches:
/// - Only targets `dotted` configuration files (`[dotted].toml`, `[local].toml`, `[settings]/**/*.toml`, `[about].toml`, `[bin].toml`).
/// - Skips user dotfiles and managed system template files stored inside artifacts (e.g. `home/.config/*.toml`).
/// - Reads each control TOML file, parses it into `toml::Value`, and formats it using `toml::to_string_pretty`.
/// - Writes back formatted content if it differs from disk and prints a green status message.
/// - Appends missing `!` lines to `.gitignore` without removing anything.
/// - Asks before replacing a different `AGENTS.md` (`-y` skips), and backs it up first.
use color_eyre::eyre::{Context, Result};
use std::fs;

/// Appends only the missing `!` lines, so custom rules survive.
fn sync_gitignore(runtime: &Runtime) -> Result<()> {
    let path = runtime.dotted_dir.join(".gitignore");
    if !path.exists() {
        fs::write(&path, crate::types::DEFAULT_GITIGNORE)?;
        return Ok(());
    }
    let mut content = fs::read_to_string(&path)?;
    let missing: Vec<_> = crate::types::DEFAULT_GITIGNORE
        .lines()
        .filter(|line| line.starts_with('!') && !content.lines().any(|have| have == *line))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    for line in missing {
        content.push_str(line);
        content.push('\n');
    }
    fs::write(&path, content)?;
    println!(
        "Updated {}",
        style(
            &runtime.display_path(&path).to_string_lossy(),
            "32",
            runtime
        )
    );
    Ok(())
}

fn sync_agents_and_gitignore(runtime: &Runtime, yes: bool) -> Result<()> {
    sync_gitignore(runtime)?;

    let agents_md_path = runtime.dotted_dir.join(crate::types::AGENTS_MD);
    let compiled_agents = crate::types::DEFAULT_AGENTS_MD;
    let existing_agents = fs::read_to_string(&agents_md_path).unwrap_or_default();
    if existing_agents != compiled_agents {
        let exists = agents_md_path.exists();
        let display = runtime.display_path(&agents_md_path);
        let prompt = format!("Replace {} with the new template?", display.display());
        if !exists || yes || confirm(&prompt, runtime.no_color)? {
            if exists {
                backup_file(runtime, &agents_md_path, &agents_md_path)?;
            }
            fs::write(&agents_md_path, compiled_agents)?;
            println!(
                "Updated {}",
                style(&display.to_string_lossy(), "32", runtime)
            );
        }
    }

    let memory_md_path = runtime.dotted_dir.join(crate::types::MEMORY_MD);
    if !memory_md_path.exists() {
        let compiled_memory = crate::types::DEFAULT_MEMORY_MD;
        fs::write(&memory_md_path, compiled_memory)?;
        println!(
            "Created {}",
            style(
                &runtime.display_path(&memory_md_path).to_string_lossy(),
                "32",
                runtime
            )
        );
    }

    Ok(())
}

pub fn run(runtime: &Runtime, yes: bool) -> Result<()> {
    sync_agents_and_gitignore(runtime, yes)?;
    let mut formatted_count = 0;

    let artifacts = crate::plan::discover_artifacts(runtime)?;
    for artifact in artifacts.values() {
        let bin_path = artifact.dir.join(crate::types::BIN_TOML);
        if !bin_path.exists() {
            crate::types::write_toml(&bin_path, &crate::types::BinFile::default())?;
            let display = runtime.display_path(&bin_path);
            println!(
                "Created {}",
                style(&display.to_string_lossy(), "32", runtime)
            );
        }
    }

    for path in control_toml_paths(runtime) {
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let mut parsed: toml::Value = match toml::from_str(&content) {
            Ok(v) => v,
            Err(err) => {
                eprintln!(
                    "Skipping invalid TOML at {}: {err}",
                    runtime.display_path(&path).display()
                );
                continue;
            }
        };
        crate::types::sort_toml_value(&mut parsed);
        let formatted = toml::to_string_pretty(&parsed)
            .wrap_err_with(|| format!("format {}", path.display()))?;
        let formatted = crate::utils::toml_keep::carry_comments(&content, &formatted);

        if content != formatted {
            fs::write(&path, &formatted).wrap_err_with(|| format!("write {}", path.display()))?;
            let display = runtime.display_path(&path);
            println!(
                "Formatted {}",
                style(&display.to_string_lossy(), "32", runtime)
            );
            formatted_count += 1;
        }
    }

    if formatted_count == 0 {
        println!(
            "{}",
            style(
                "All dotted configuration TOML files are properly formatted.",
                "32",
                runtime
            )
        );
    } else {
        println!(
            "{}",
            style(
                &format!("Successfully formatted {formatted_count} configuration TOML file(s)."),
                "36;1",
                runtime
            )
        );
    }

    Ok(())
}
