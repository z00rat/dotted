//! Downloads and service changes that `deploy apply` performs after asking.
//! Packages are never installed here; their commands are only printed.
use color_eyre::eyre::{Result, WrapErr, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::types::{DownloadSource, DownloadState, Plan, PlannedDownload, Runtime, ServiceState};
use crate::utils::{blake2_hex, confirm, service_exists, service_state, style};

enum Action<'a> {
    Download(&'a PlannedDownload),
    Service {
        scope: &'a str,
        unit: &'a str,
        want: ServiceState,
        current: Option<ServiceState>,
    },
}

impl Action<'_> {
    fn describe(&self, runtime: &Runtime) -> String {
        match self {
            Self::Download(download) => format!(
                "download {} -> {}{}{}",
                download.url_or_zip_url(),
                runtime.display_path(&download.display_path).display(),
                if download.is_system() { " (sudo)" } else { "" },
                if download.hash.is_none() {
                    " (unverified: no hash)"
                } else {
                    ""
                }
            ),
            Self::Service {
                scope, unit, want, ..
            } => format!(
                "{} {scope} service {unit}{}",
                want.verb(),
                if *scope == "system" { " (sudo)" } else { "" }
            ),
        }
    }
}

fn pending(plan: &Plan) -> Vec<Action<'_>> {
    let mut actions: Vec<_> = plan
        .downloads
        .iter()
        .filter(|download| download.state() != DownloadState::Installed)
        .map(Action::Download)
        .collect();
    for ((scope, unit), want) in &plan.service_states {
        let current = service_state(scope, unit);
        if current != Some(*want) {
            actions.push(Action::Service {
                scope,
                unit,
                want: *want,
                current,
            });
        }
    }
    actions
}

/// Lists what is pending, asks once, and runs it. Returns whether anything was pending.
pub(crate) fn run(runtime: &Runtime, plan: &Plan, yes: bool) -> Result<bool> {
    let actions = pending(plan);
    if actions.is_empty() {
        return Ok(false);
    }
    println!();
    println!("Downloads and service changes:");
    for action in &actions {
        println!("  - {}", action.describe(runtime));
    }
    if !yes && !confirm("Run these now?", runtime.no_color)? {
        println!("Skipped.");
        return Ok(true);
    }

    for scope in ["user", "system"] {
        if actions
            .iter()
            .any(|action| matches!(action, Action::Service { scope: s, .. } if *s == scope))
            && let Err(error) = systemctl(scope, &["daemon-reload"])
        {
            eprintln!("warning: {error}");
        }
    }

    let mut failed = 0;
    for action in &actions {
        let result = match action {
            Action::Download(download) => install(download),
            Action::Service {
                scope,
                unit,
                want,
                current,
            } => change_service(scope, unit, *want, *current),
        };
        match result {
            Ok(()) => println!(
                "{} {}",
                style("done", "32", runtime),
                action.describe(runtime)
            ),
            Err(error) => {
                failed += 1;
                eprintln!(
                    "{} {}: {error}",
                    style("failed", "31", runtime),
                    action.describe(runtime)
                );
            }
        }
    }
    if failed > 0 {
        bail!("{failed} download or service action(s) failed");
    }
    Ok(true)
}

fn check(command: &mut Command) -> Result<Vec<u8>> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command
        .stdin(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit())
        .output()
        .wrap_err_with(|| format!("run {name}"))?;
    if !output.status.success() {
        bail!("{name} failed ({})", output.status);
    }
    Ok(output.stdout)
}

fn systemctl(scope: &str, args: &[&str]) -> Result<()> {
    let mut command = if scope == "system" {
        let mut command = Command::new("sudo");
        command.arg("systemctl");
        command
    } else {
        let mut command = Command::new("systemctl");
        command.arg("--user");
        command
    };
    check(command.args(args)).map(drop)
}

fn change_service(
    scope: &str,
    unit: &str,
    want: ServiceState,
    current: Option<ServiceState>,
) -> Result<()> {
    if want != ServiceState::Masked {
        if current == Some(ServiceState::Masked) {
            systemctl(scope, &["unmask", unit])?;
        }
        if !service_exists(scope, unit) {
            bail!("{unit} is not installed. Install its package, then apply again");
        }
    }
    systemctl(scope, &[want.verb(), "--now", unit])
}

/// Downloads into a fresh folder under /tmp, verifies, then installs.
fn install(download: &PlannedDownload) -> Result<()> {
    let stdout = check(Command::new("mktemp").args(["-d", "/tmp/dotted.XXXXXX"]))?;
    let work = PathBuf::from(String::from_utf8(stdout)?.trim());
    let result = install_from(download, &work);
    // `work` is the folder mktemp just made for this download.
    let _ = fs::remove_dir_all(&work);
    result
}

fn install_from(download: &PlannedDownload, work: &Path) -> Result<()> {
    let file = work.join("download");
    let fetch = |url: &str, output: &Path| {
        check(
            Command::new("curl")
                .args(["--fail", "--location", "--output"])
                .arg(output)
                .arg("--")
                .arg(url),
        )
    };
    match &download.source {
        DownloadSource::Url(url) => {
            fetch(url, &file)?;
        }
        DownloadSource::Zip { url, path } => {
            let archive = work.join("archive.zip");
            fetch(url, &archive)?;
            let bytes = check(Command::new("unzip").arg("-p").arg(&archive).arg(path))?;
            fs::write(&file, bytes)?;
        }
    }
    let bytes = fs::read(&file).wrap_err("the download produced no file")?;
    if let Some(hash) = &download.hash
        && *hash != blake2_hex(&bytes)
    {
        bail!("BLAKE2b checksum does not match; nothing was installed");
    }
    if download.is_system() {
        check(
            Command::new("sudo")
                .args(["install", "-Dm755"])
                .arg(&file)
                .arg(&download.install_path),
        )?;
        return Ok(());
    }
    if let Some(parent) = download.install_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut part = download.install_path.clone().into_os_string();
    part.push(".part");
    fs::copy(&file, &part)?;
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&part, fs::Permissions::from_mode(0o755))?;
    }
    fs::rename(&part, &download.install_path)?;
    Ok(())
}
