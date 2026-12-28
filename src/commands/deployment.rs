use color_eyre::eyre::{Result, WrapErr, bail};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::types::{Plan, PlannedFile, Runtime};
use crate::utils::{
    backup_file, blake2_hex, confirm, native_package_command, preserve_source_permissions,
    show_file_diff, style,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConflictAction {
    Deploy,
    Keep,
    UpdateRepository,
    Abort,
}

fn resolve_conflict(
    runtime: &Runtime,
    file: &PlannedFile,
    can_update: bool,
) -> Result<ConflictAction> {
    if !can_update && file.link.is_none() {
        println!(
            "{} uses replacement values, so the repository file cannot be updated from it. Edit {} by hand.",
            file.display_target.display(),
            runtime.display_path(&file.source).display()
        );
    }
    if runtime.no_color {
        loop {
            print!(
                "Conflict in {}. [r]ight (deploy new), [l]eft (keep current), {}[a]bort? ",
                file.display_target.display(),
                if can_update {
                    "[u]pdate repository, "
                } else {
                    ""
                }
            );
            std::io::Write::flush(&mut std::io::stdout())?;
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line)? == 0 {
                return Ok(ConflictAction::Abort);
            }
            match line.trim().to_ascii_lowercase().as_str() {
                "r" | "right" => return Ok(ConflictAction::Deploy),
                "l" | "left" => return Ok(ConflictAction::Keep),
                "u" | "update" | "repo" if can_update => {
                    return Ok(ConflictAction::UpdateRepository);
                }
                "a" | "abort" => return Ok(ConflictAction::Abort),
                _ => println!("invalid choice."),
            }
        }
    }

    let mut select = cliclack::select(format!(
        "Conflict while writing {}",
        file.display_target.display()
    ))
    .item(
        ConflictAction::Deploy,
        "Right (deploy new / overwrite target)",
        "",
    )
    .item(
        ConflictAction::Keep,
        "Left (keep current target / skip)",
        "",
    );
    if can_update {
        select = select.item(
            ConflictAction::UpdateRepository,
            "Update repository (overwrite the repository file with the target)",
            "",
        );
    }
    select
        .item(ConflictAction::Abort, "Abort deployment", "")
        .initial_value(ConflictAction::Abort)
        .interact()
        .map_err(|e| color_eyre::eyre::Report::msg(e.to_string()))
}

pub(crate) fn write_file_as_root(target: &Path, bytes: &[u8]) -> Result<()> {
    let mut child = Command::new("sudo")
        .args(["tee", &target.to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .wrap_err_with(|| format!("start sudo for {}", target.display()))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(bytes)?;
    }
    let status = child.wait()?;
    if status.success() {
        Ok(())
    } else {
        bail!("failed to write as root to {}", target.display())
    }
}

fn write_link(runtime: &Runtime, file: &PlannedFile, link: &Path) -> Result<()> {
    crate::utils::link::make_link(link, &file.target)
        .wrap_err_with(|| format!("link {}", file.display_target.display()))?;
    println!(
        "{} {} -> {}",
        style("linked", "32;1", runtime),
        file.display_target.display(),
        link.display()
    );
    if !file.target.exists() {
        println!(
            "warning: {} points to something that does not exist",
            file.display_target.display()
        );
    }
    Ok(())
}

/// Writes one planned file. `update` means only the artifact changed, so there is no conflict
/// to ask about. Returns the bytes now shared by the system and the artifact, if any.
pub(crate) fn apply_file(
    runtime: &Runtime,
    file: &PlannedFile,
    yes: bool,
    update: bool,
) -> Result<Option<Vec<u8>>> {
    if let Some(parent) = file.target.parent() {
        fs::create_dir_all(parent)?;
    }
    let present = if file.link.is_some() {
        fs::symlink_metadata(&file.target).is_ok()
    } else {
        file.target.exists()
    };
    if present {
        if file.link.is_some() && file.target.is_dir() && !crate::utils::link::is_link(&file.target)
        {
            bail!(
                "{} is a directory; move it before deploying a symlink there",
                file.display_target.display()
            );
        }
        let current =
            crate::commands::deploy::files::read_current(runtime, file)?.unwrap_or_default();
        if current == file.bytes {
            println!(
                "{} {}",
                style("same", "32", runtime),
                file.display_target.display()
            );
            return Ok(Some(current));
        }
        if !yes && !update {
            show_file_diff(file, &current, runtime);
            println!(
                "Artifact copy: {}",
                runtime.display_path(&file.source).display()
            );
            // A difference between source and rendered bytes means replacements applied.
            let can_update = file.link.is_none() && fs::read(&file.source)? == file.bytes;
            match resolve_conflict(runtime, file, can_update)? {
                ConflictAction::Deploy => {}
                ConflictAction::Keep => {
                    println!(
                        "{} {}",
                        style("skip", "33", runtime),
                        file.display_target.display()
                    );
                    return Ok(None);
                }
                ConflictAction::UpdateRepository => {
                    fs::write(&file.source, &current)?;
                    println!(
                        "{} {}",
                        style("updated repository", "32", runtime),
                        runtime.display_path(&file.source).display()
                    );
                    return Ok(Some(current));
                }
                ConflictAction::Abort => {
                    bail!(
                        "aborted by user due to conflict in {}",
                        file.display_target.display()
                    )
                }
            }
            if !runtime.no_color {
                print!("\x1B[2J\x1B[H");
                let _ = std::io::stdout().flush();
            }
        }
        backup_file(runtime, &file.target, &file.display_target)?;
    } else if let (false, Some(text)) = (yes, &file.text) {
        crate::utils::print_new_file_content(&file.display_target.to_string_lossy(), text, runtime);
    }

    if let Some(link) = &file.link {
        write_link(runtime, file, link)?;
        return Ok(Some(file.bytes.clone()));
    }
    if let Err(error) = fs::write(&file.target, &file.bytes) {
        if error.kind() == std::io::ErrorKind::PermissionDenied {
            println!("Permission denied for {}.", file.display_target.display());
            if yes || confirm("Attempt to write as root with sudo?", runtime.no_color)? {
                write_file_as_root(&file.target, &file.bytes)?;
            } else {
                return Err(error).wrap_err(format!("write {}", file.display_target.display()));
            }
        } else {
            return Err(error).wrap_err(format!("write {}", file.display_target.display()));
        }
    }
    preserve_source_permissions(&file.source, &file.target)?;
    println!(
        "{} {}",
        style("wrote", "32;1", runtime),
        file.display_target.display()
    );
    Ok(Some(file.bytes.clone()))
}

/// Prints install commands for missing packages. Dotted never runs these.
pub(crate) fn print_package_commands(runtime: &Runtime, plan: &Plan) -> Result<bool> {
    let mut commands = Vec::new();
    let dotted = crate::commands::lib::load_dotted(runtime)?;
    let package_commands = &dotted.config.package_commands;

    for (distro, packages) in &plan.packages {
        let missing: BTreeSet<_> = packages
            .iter()
            .filter(|package| !crate::utils::is_package_installed(distro, package))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let command = native_package_command(distro, &missing, package_commands)?;
            println!("native packages ({distro}): {command}");
            commands.push(command);
        }
    }

    let missing_flatpaks: BTreeSet<_> = plan
        .flatpaks
        .iter()
        .filter(|flatpak| !crate::utils::is_flatpak_installed(flatpak))
        .cloned()
        .collect();
    if !missing_flatpaks.is_empty() {
        let mut command = vec![
            "flatpak".to_string(),
            "install".to_string(),
            "-y".to_string(),
        ];
        command.extend(missing_flatpaks);
        let command = crate::utils::shell_join(&command);
        println!("flatpaks: {command}");
        commands.push(command);
    }

    if !commands.is_empty() {
        println!();
        println!(
            "{}",
            style(
                "Run these yourself to install missing packages:",
                "36;1",
                runtime
            )
        );
        for command in &commands {
            println!("  {}", style(command, "33", runtime));
        }
    }
    Ok(!commands.is_empty())
}

const ENV_CHECKSUM: &str = "# dotted-checksum: ";

/// True when the env file is exactly what dotted last wrote.
fn is_unedited_env(current: &str) -> bool {
    current.is_empty()
        || current
            .strip_prefix(ENV_CHECKSUM)
            .and_then(|rest| rest.split_once('\n'))
            .is_some_and(|(hash, body)| hash == blake2_hex(body.as_bytes()))
}

pub(crate) fn write_env_file(runtime: &Runtime, plan: &Plan, yes: bool) -> Result<()> {
    let dotted = crate::commands::lib::load_dotted(runtime)?;
    let mut body = String::new();
    for (key, value) in &plan.env {
        let _ = writeln!(body, "export {key}={}", shell_escape::escape(value.into()));
    }
    let content = format!("{ENV_CHECKSUM}{}\n{body}", blake2_hex(body.as_bytes()));
    for env_path in &dotted.config.env_path {
        let path = runtime.resolve_tilde(env_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        if path.exists() {
            let current = fs::read_to_string(&path)
                .wrap_err_with(|| format!("read environment file {}", path.display()))?;
            if current == content {
                continue;
            }
            if current != body && !is_unedited_env(&current) {
                let prompt = format!("{} was edited by hand. Overwrite it?", path.display());
                if !yes && !confirm(&prompt, runtime.no_color)? {
                    println!("skip {}", path.display());
                    continue;
                }
                backup_file(runtime, &path, &path)?;
            }
        }
        fs::write(&path, &content)
            .wrap_err_with(|| format!("write environment file {}", path.display()))?;
    }
    Ok(())
}
