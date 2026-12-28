#![allow(clippy::unwrap_used, clippy::expect_used)]

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    meta: PathBuf,
    home: PathBuf,
    root: PathBuf,
    bin: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().expect("temp dir");
        let meta = temp.path().join("meta");
        let home = temp.path().join("home");
        let root = temp.path().join("root");
        let bin = temp.path().join("bin");
        copy_dir(Path::new("tests/fixtures"), &meta);
        fs::create_dir_all(&home).expect("home dir");
        fs::create_dir_all(&root).expect("root dir");
        fs::create_dir_all(&bin).expect("bin dir");
        write_fake_tools(&bin);
        Self {
            _temp: temp,
            meta,
            home,
            root,
            bin,
        }
    }

    fn cmd(&self) -> Command {
        let mut cmd = Command::cargo_bin("dotted").expect("binary");
        cmd.args([
            "--dotted-dir",
            self.meta.to_str().expect("meta utf8"),
            "--home-dir",
            self.home.to_str().expect("home utf8"),
            "--root-dir",
            self.root.to_str().expect("root utf8"),
            "--device",
            "laptop",
            "--user",
            "user1",
            "--no-color",
        ]);
        cmd.env_remove("SUDO_USER");
        cmd.env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()));
        cmd
    }
}

fn write_fake_tools(bin: &Path) {
    for tool in ["pacman", "dnf", "apt-get", "flatpak", "systemctl"] {
        write_executable(bin.join(tool), "#!/usr/bin/env sh\nexit 0\n");
    }
    write_executable(bin.join("sudo"), "#!/usr/bin/env sh\nexec \"$@\"\n");
    write_executable(
        bin.join("curl"),
        "#!/usr/bin/env sh\nout=\"\"\nwhile [ \"$#\" -gt 0 ]; do\n  if [ \"$1\" = \"--output\" ]; then shift; out=\"$1\"; fi\n  shift || true\ndone\n[ -n \"$out\" ] && printf downloaded > \"$out\"\n",
    );
    write_executable(bin.join("unzip"), "#!/usr/bin/env sh\nprintf extracted\n");
}

fn write_executable(path: PathBuf, content: &str) {
    fs::write(&path, content).expect("write fake tool");
    let mut permissions = fs::metadata(&path).expect("metadata").permissions();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        permissions.set_mode(0o755);
    }
    fs::set_permissions(path, permissions).expect("chmod fake tool");
}

fn copy_dir(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).expect("create destination");
    for entry in fs::read_dir(source).expect("read source") {
        let entry = entry.expect("dir entry");
        let source_path = entry.path();
        let destination_path = destination.join(entry.file_name());
        if source_path.is_dir() {
            copy_dir(&source_path, &destination_path);
        } else {
            fs::copy(&source_path, &destination_path).expect("copy file");
        }
    }
}

fn git(directory: &Path, args: &[&str]) -> String {
    let output = ProcessCommand::new("git")
        .current_dir(directory)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn deploy_status_displays_example_settings_and_artifacts() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["deploy", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("/git"))
        .stdout(predicate::str::contains("repo2/neovim"))
        .stdout(predicate::str::contains("repo2/sysconfig"))
        .stdout(predicate::str::contains("/etc/config.conf"));

    fixture
        .cmd()
        .args(["deploy", "status", "--filter", "services"])
        .assert()
        .success()
        .stdout(predicate::str::contains("services:"));
}

#[test]
fn structured_commands_emit_valid_versioned_output() {
    let fixture = Fixture::new();
    let commands: &[&[&str]] = &[
        &["artifact", "list"],
        &["workspace", "doctor"],
        &["deploy", "status"],
        &["deploy", "orphans"],
        &["backup", "list"],
    ];

    for command in commands {
        for format in ["json", "toml", "toon"] {
            let output = fixture
                .cmd()
                .args(*command)
                .args(["--format", format])
                .assert()
                .success()
                .get_output()
                .stdout
                .clone();

            match format {
                "json" => {
                    let value: serde_json::Value =
                        serde_json::from_slice(&output).expect("valid JSON output");
                    assert_eq!(value["schema_version"], 1, "command: {command:?}");
                }
                "toml" => {
                    let value: toml::Value = toml::from_slice(&output).expect("valid TOML output");
                    assert_eq!(
                        value
                            .get("schema_version")
                            .and_then(toml::Value::as_integer),
                        Some(1),
                        "command: {command:?}"
                    );
                }
                "toon" => {
                    let text = String::from_utf8(output).expect("TOON output is UTF-8");
                    assert!(
                        text.contains("schema_version"),
                        "missing schema version for {command:?}: {text}"
                    );
                }
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn artifact_list_ignores_unconfigured_top_level_repository() {
    let fixture = Fixture::new();
    let stray = fixture.meta.join("stray");
    fs::create_dir_all(stray.join("ghost")).expect("stray repo");
    fs::write(
        stray.join("[about].toml"),
        "[about.ghost]\nr = 1\ndescription = \"ignored\"\n",
    )
    .expect("about file");
    fs::write(stray.join("ghost/[bin].toml"), "").expect("bin file");

    fixture
        .cmd()
        .args(["artifact", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("stray/ghost").not());
}

#[test]
fn artifact_enable_disable_multiple() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["artifact", "disable", "repo2/neovim", "repo2/sysconfig"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Disabled repo2/neovim"))
        .stdout(predicate::str::contains("Disabled repo2/sysconfig"));

    fixture
        .cmd()
        .args(["artifact", "enable", "repo2/neovim", "repo2/sysconfig"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Enabled repo2/neovim"))
        .stdout(predicate::str::contains("Enabled repo2/sysconfig"));
}

#[test]
fn shell_completions_includes_state_and_path_candidates() {
    let bash = Command::cargo_bin("dotted")
        .expect("binary")
        .args(["shell", "completions", "bash"])
        .output()
        .expect("bash completion");
    let bash = String::from_utf8_lossy(&bash.stdout);
    assert!(bash.contains("--state disabled"));
    assert!(bash.contains("_filedir"));
    assert!(bash.contains("ignore"));

    let fish = Command::cargo_bin("dotted")
        .expect("binary")
        .args(["shell", "completions", "fish"])
        .output()
        .expect("fish completion");
    let fish = String::from_utf8_lossy(&fish.stdout);
    assert!(fish.contains("__fish_complete_path"));
    assert!(fish.contains("file package service"));
    assert!(fish.contains("add remove list scan"));
}

#[test]
fn deploy_apply_writes_files_and_expands_replacements() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("download:"));

    let git_config =
        fs::read_to_string(fixture.home.join(".config/git/config")).expect("git config");
    assert!(git_config.contains("email = user1@example.com"));
    assert!(git_config.contains("name = user1"));
    assert!(fixture.root.join("etc/config.conf").exists());
    assert!(fixture.home.join(".config/nvim/init.lua").exists());
    assert!(fixture.home.join(".config/dotted/env.sh").exists());
}

#[test]
fn deploy_apply_prints_dependency_commands_without_running_them() {
    let fixture = Fixture::new();
    let command_log = fixture
        .meta
        .parent()
        .expect("fixture temp directory")
        .join("external-commands.log");
    let recorder = "#!/usr/bin/env sh\nprintf '%s %s\\n' \"${0##*/}\" \"$*\" >> \"$DOTTED_TEST_COMMAND_LOG\"\ncase \"$*\" in\n  \"-Qq \"*|\"info \"*) exit 1 ;;\nesac\nexit 0\n";
    for tool in [
        "pacman",
        "dnf",
        "apt-get",
        "flatpak",
        "systemctl",
        "curl",
        "unzip",
    ] {
        write_executable(fixture.bin.join(tool), recorder);
    }

    let output = fixture
        .cmd()
        .env("DOTTED_TEST_COMMAND_LOG", &command_log)
        .args(["--distro", "archlinux", "deploy", "apply", "--yes"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8(output).expect("CLI output is UTF-8");
    assert!(output.contains("native packages (archlinux): sudo pacman -S"));
    assert!(output.contains("flatpaks: flatpak install -y"));
    assert!(output.contains("download: curl --fail --location"));

    let calls = fs::read_to_string(command_log).expect("recorded dependency checks");
    for install_command in [
        "pacman -S",
        "dnf install",
        "apt-get install",
        "flatpak install",
        "systemctl --user enable",
        "systemctl enable --now",
        "curl --fail",
        "unzip",
    ] {
        assert!(
            !calls.contains(install_command),
            "deploy apply ran {install_command}: {calls}"
        );
    }
}

#[test]
fn deploy_status_fails_on_duplicate_target_paths() {
    let fixture = Fixture::new();
    let duplicate = fixture.meta.join("repo2/neovim/home/.config/git/config");
    fs::create_dir_all(duplicate.parent().expect("parent")).expect("duplicate parent");
    fs::write(duplicate, "[user]\nname = duplicate\n").expect("duplicate file");

    fixture
        .cmd()
        .args(["deploy", "status"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("duplicate target path"));
}

#[test]
fn artifact_disable_updates_settings_to_hide_artifact() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["artifact", "disable", "repo2/neovim"])
        .assert()
        .success();
    fixture
        .cmd()
        .args(["deploy", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("repo2/neovim").not());
}

#[test]
fn artifact_uninstall_deletes_files_and_disables_artifact() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();
    fixture
        .cmd()
        .args(["artifact", "uninstall", "/git", "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Disabled /git"));

    assert!(!fixture.home.join(".config/git/config").exists());
    assert!(fixture.home.join(".cache/dotted/backups").exists());
}

#[test]
fn workspace_doctor_validates_healthy_fixture() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["workspace", "doctor"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Doctor: ok"));
}

#[test]
fn workspace_doctor_ignores_payload_toml_files() {
    let fixture = Fixture::new();
    let payload_toml = fixture
        .meta
        .join("[artifacts]/git/home/.config/alacritty/alacritty.toml");
    fs::create_dir_all(payload_toml.parent().unwrap()).unwrap();
    fs::write(&payload_toml, "invalid toml syntax ===\n").unwrap();

    fixture
        .cmd()
        .args(["workspace", "doctor"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Doctor: ok"))
        .stdout(predicate::str::contains("alacritty.toml").not());
}

#[test]
fn shell_env_outputs_export_vars_and_logs_overrides() {
    let fixture = Fixture::new();
    let user_settings = fixture.meta.join("[settings]/[device]/[user].toml");
    let mut content = fs::read_to_string(&user_settings).expect("user settings");
    content.push_str("\n[env]\n\"EDITOR\" = \"nvim\"\n");
    fs::write(&user_settings, content).expect("write user settings");

    let bin = fixture.meta.join("[artifacts]/git/[bin].toml");
    let mut bin_content = fs::read_to_string(&bin).expect("bin toml");
    bin_content.push_str("\"EDITOR\" = \"vim\"\n");
    fs::write(bin, bin_content).expect("write bin");

    fixture
        .cmd()
        .args(["shell", "env"])
        .assert()
        .success()
        .stdout(predicate::str::contains("export EDITOR"))
        .stderr(predicate::str::contains("env override:"));
}

#[test]
fn artifact_disable_prevents_file_deployment() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();
    assert!(fixture.root.join("etc/config.conf").exists());

    fs::remove_file(fixture.root.join("etc/config.conf")).unwrap();

    fixture
        .cmd()
        .args(["artifact", "disable", "repo2/sysconfig"])
        .assert()
        .success();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();
    assert!(!fixture.root.join("etc/config.conf").exists());
}

#[test]
fn adopt_file_and_package_updates_artifact_manifest() {
    let fixture = Fixture::new();
    let file_to_adopt = fixture.home.join(".bashrc");
    fs::write(&file_to_adopt, "# bashrc content").expect("write bashrc");

    fixture
        .cmd()
        .args(["adopt", "file", "/git", file_to_adopt.to_str().unwrap()])
        .assert()
        .success()
        .stdout(predicate::str::contains("Adopted"));

    assert!(fixture.meta.join("[artifacts]/git/home/.bashrc").exists());

    fixture
        .cmd()
        .args([
            "adopt",
            "package",
            "/git",
            "starship",
            "--type",
            "archlinux",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Added native (archlinux) package starship",
        ));

    let bin_toml = fs::read_to_string(fixture.meta.join("[artifacts]/git/[bin].toml")).unwrap();
    assert!(bin_toml.contains("starship"));
}

#[test]
fn adopt_file_shows_diff_and_prompts_on_conflict() {
    let fixture = Fixture::new();
    let file_to_adopt = fixture.home.join(".bashrc");
    fs::write(&file_to_adopt, "line1\nline2_new\n").expect("write bashrc");

    let artifact_file = fixture.meta.join("[artifacts]/git/home/.bashrc");
    fs::create_dir_all(artifact_file.parent().unwrap()).unwrap();
    fs::write(&artifact_file, "line1\nline2_old\n").unwrap();

    fixture
        .cmd()
        .args(["adopt", "file", "/git", file_to_adopt.to_str().unwrap()])
        .write_stdin("r\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("Conflict in"))
        .stdout(predicate::str::contains("-line2_old"))
        .stdout(predicate::str::contains("+line2_new"));

    let adopted = fs::read_to_string(&artifact_file).unwrap();
    assert_eq!(adopted, "line1\nline2_new\n");
}

#[test]
fn adopt_service_updates_artifact_manifest() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["adopt", "service", "/git", "user", "syncthing.service"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Added (user) service syncthing.service",
        ));

    fixture
        .cmd()
        .args(["adopt", "service", "/git", "redshift"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Added (user) service redshift.service",
        ));

    let bin_toml = fs::read_to_string(fixture.meta.join("[artifacts]/git/[bin].toml")).unwrap();
    assert!(bin_toml.contains("[services.user]"));
    assert!(bin_toml.contains("syncthing.service"));
    assert!(bin_toml.contains("redshift.service"));
}

#[test]
fn ignore_file_list_and_add_remove() {
    let fixture = Fixture::new();
    let test_file1 = fixture.home.join("test_file1.txt");
    let test_file2 = fixture.home.join("test_file2.txt");
    fs::write(&test_file1, "content1").unwrap();
    fs::write(&test_file2, "content2").unwrap();

    fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "list",
            "--path",
            fixture.home.to_str().unwrap(),
        ])
        .assert()
        .success();

    // Test multi-argument add
    fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "add",
            test_file1.to_str().unwrap(),
            test_file2.to_str().unwrap(),
        ])
        .assert()
        .success();

    // Test multi-argument remove
    fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "remove",
            test_file1.to_str().unwrap(),
            test_file2.to_str().unwrap(),
        ])
        .assert()
        .success();
}

#[test]
fn ignore_package_add_remove_list() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["ignore", "package", "add", "vim", "neovim", "tmux"])
        .assert()
        .success();

    fixture
        .cmd()
        .args(["ignore", "package", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("vim"))
        .stdout(predicate::str::contains("neovim"))
        .stdout(predicate::str::contains("tmux"));

    fixture
        .cmd()
        .args(["ignore", "package", "remove", "vim", "neovim"])
        .assert()
        .success();
}

#[test]
fn ignore_service_add_remove_list() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args([
            "ignore",
            "service",
            "add",
            "syncthing.service",
            "bluetooth.service",
        ])
        .assert()
        .success();

    fixture
        .cmd()
        .args(["ignore", "service", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("syncthing.service"))
        .stdout(predicate::str::contains("bluetooth.service"));

    fixture
        .cmd()
        .args([
            "ignore",
            "service",
            "remove",
            "syncthing.service",
            "bluetooth.service",
        ])
        .assert()
        .success();
}

#[test]
fn repo_list_about_and_remove_manage_configuration() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["repo", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("repo2"));

    fixture
        .cmd()
        .args(["repo", "about", "repo2"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Neovim config"));

    fixture
        .cmd()
        .args(["repo", "remove", "repo2", "--yes"])
        .assert()
        .success();

    let dotted_toml = fs::read_to_string(fixture.meta.join("[dotted].toml")).unwrap();
    assert!(!dotted_toml.contains("repo2"));
}

#[test]
fn repo_add_clones_and_records_a_repository() {
    let fixture = Fixture::new();
    let temporary_root = fixture.meta.parent().expect("fixture temp directory");
    let remote = temporary_root.join("added.git");
    fs::create_dir_all(&remote).expect("remote directory");
    git(&remote, &["init", "--bare"]);

    fixture
        .cmd()
        .args([
            "repo",
            "add",
            "added",
            remote.to_str().expect("remote path UTF-8"),
        ])
        .assert()
        .success();

    assert!(fixture.meta.join("added/.git").exists());
    let config = fs::read_to_string(fixture.meta.join("[dotted].toml")).expect("workspace config");
    assert!(config.contains("name = \"added\""));
    assert!(config.contains(remote.to_str().expect("remote path UTF-8")));
}

#[test]
fn backup_list_displays_created_backups() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    // Modify a deployed file so apply backs it up
    let git_config_path = fixture.home.join(".config/git/config");
    fs::write(&git_config_path, "[user]\n  name = modified\n").unwrap();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    fixture.cmd().args(["backup", "list"]).assert().success();
}

#[test]
fn backup_list_filters_paths_within_a_snapshot() {
    let fixture = Fixture::new();
    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    fs::write(
        fixture.home.join(".config/git/config"),
        "[user]\n  name = changed\n",
    )
    .expect("modify git config");
    fs::write(fixture.home.join(".config/nvim/init.lua"), "-- changed\n")
        .expect("modify nvim config");
    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    let backup_root = fixture.home.join(".cache/dotted/backups");
    let timestamp = fs::read_dir(backup_root)
        .expect("backup directory")
        .next()
        .expect("backup snapshot")
        .expect("snapshot entry")
        .file_name()
        .to_string_lossy()
        .into_owned();
    let output = fixture
        .cmd()
        .args(["backup", "list", &timestamp, "--filter", "git"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let output = String::from_utf8_lossy(&output);

    assert!(output.contains("git/config"));
    assert!(!output.contains("nvim/init.lua"));
}

#[test]
fn artifact_create_scaffolds_directory_structure() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["artifact", "create", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Created /zsh"));

    assert!(fixture.meta.join("[artifacts]/zsh/[bin].toml").exists());
}

#[test]
fn artifact_show_displays_manifest_details() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["artifact", "show", "repo2/neovim"])
        .assert()
        .success()
        .stdout(predicate::str::contains("repo2/neovim"))
        .stdout(predicate::str::contains("neovim"));
}

#[test]
fn deploy_diff_outputs_unified_line_differences() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    let git_config = fixture.home.join(".config/git/config");
    fs::write(&git_config, "[user]\nemail = changed@example.com\n").unwrap();

    fixture
        .cmd()
        .args(["deploy", "diff"])
        .assert()
        .success()
        .stdout(predicate::str::contains("-email = changed@example.com"))
        .stdout(predicate::str::contains("+    email = user1@example.com"));
}

#[test]
fn workspace_format_reformats_toml_files() {
    let fixture = Fixture::new();

    let control_toml = fixture.meta.join("[artifacts]/git/[bin].toml");
    fs::write(&control_toml, "b = \"2\"\na = \"1\"\n").unwrap();

    let user_dotfile = fixture
        .meta
        .join("[artifacts]/git/home/.config/starship.toml");
    let original_dotfile = "b = \"2\"\na = \"1\"\n";
    fs::create_dir_all(user_dotfile.parent().unwrap()).unwrap();
    fs::write(&user_dotfile, original_dotfile).unwrap();

    fixture
        .cmd()
        .args(["workspace", "format"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Formatted artifacts/git/[bin].toml",
        ));

    let dotfile_content = fs::read_to_string(&user_dotfile).unwrap();
    assert_eq!(dotfile_content, original_dotfile);

    fixture
        .cmd()
        .args(["workspace", "format"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "All dotted configuration TOML files are properly formatted.",
        ));
}

#[test]
fn workspace_format_sorts_arrays() {
    let fixture = Fixture::new();

    let settings_toml = fixture.meta.join("[settings]/[device]/[user].toml");
    fs::create_dir_all(settings_toml.parent().unwrap()).unwrap();
    let unsorted_settings = r#"[artifacts]
enable = ["z/repo", "a/repo", "m/repo"]
disable = ["y/repo", "b/repo"]

[ignore]
folder = ["~/z", "~/a"]
file = ["~/.z", "~/.a"]
package = ["zsh", "bash"]
service = ["z.service", "a.service"]
"#;
    fs::write(&settings_toml, unsorted_settings).unwrap();

    let bin_toml = fixture.meta.join("[artifacts]/git/[bin].toml");
    let unsorted_bin = r#"[distro.archlinux]
packages = ["zsh", "bash", "curl"]

[services.user]
units = ["z.service", "a.service"]

[config]
remove = ["pkg2", "pkg1"]
"#;
    fs::write(&bin_toml, unsorted_bin).unwrap();

    fixture
        .cmd()
        .args(["workspace", "format"])
        .assert()
        .success();

    let settings_content = fs::read_to_string(&settings_toml).unwrap();
    assert!(
        settings_content.contains(r#"enable = ["a/repo", "m/repo", "z/repo"]"#)
            || settings_content.contains(
                r#"enable = [
    "a/repo",
    "m/repo",
    "z/repo",
]"#
            )
    );
    assert!(
        settings_content.contains(r#"disable = ["b/repo", "y/repo"]"#)
            || settings_content.contains(
                r#"disable = [
    "b/repo",
    "y/repo",
]"#
            )
    );
    assert!(
        settings_content.contains(r#"folder = ["~/a", "~/z"]"#)
            || settings_content.contains(
                r#"folder = [
    "~/a",
    "~/z",
]"#
            )
    );
    assert!(
        settings_content.contains(r#"package = ["bash", "zsh"]"#)
            || settings_content.contains(
                r#"package = [
    "bash",
    "zsh",
]"#
            )
    );

    let bin_content = fs::read_to_string(&bin_toml).unwrap();
    assert!(
        bin_content.contains(r#"packages = ["bash", "curl", "zsh"]"#)
            || bin_content.contains(
                r#"packages = [
    "bash",
    "curl",
    "zsh",
]"#
            )
    );
    assert!(
        bin_content.contains(r#"units = ["a.service", "z.service"]"#)
            || bin_content.contains(
                r#"units = [
    "a.service",
    "z.service",
]"#
            )
    );
    assert!(
        bin_content.contains(r#"remove = ["pkg1", "pkg2"]"#)
            || bin_content.contains(
                r#"remove = [
    "pkg1",
    "pkg2",
]"#
            )
    );
}

#[test]
fn deploy_orphans_audits_unclaimed_packages() {
    let fixture = Fixture::new();

    fixture.cmd().args(["deploy", "orphans"]).assert().success();

    fixture
        .cmd()
        .args(["deploy", "orphans", "--filter", "services"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Services"));
}

#[test]
fn deploy_orphans_filters_ignored_packages_and_services() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["ignore", "package", "add", "custom-pkg"])
        .assert()
        .success();

    fixture
        .cmd()
        .args(["ignore", "service", "add", "custom-service.service"])
        .assert()
        .success();

    fixture
        .cmd()
        .args(["deploy", "orphans"])
        .assert()
        .success()
        .stdout(predicate::str::contains("custom-pkg").not())
        .stdout(predicate::str::contains("custom-service.service").not());
}

#[test]
fn ignore_file_scan_recursively_lists_paths() {
    let fixture = Fixture::new();

    // Create an ignored directory with a tracked file inside
    let config_dir = fixture.home.join(".config");
    let git_dir = config_dir.join("git");
    fs::create_dir_all(&git_dir).unwrap();
    let git_config = git_dir.join("config");
    fs::write(&git_config, "[user]\nname = Test\n").unwrap();

    let rel_git_dir = git_dir.strip_prefix(&fixture.home).unwrap();
    fixture
        .cmd()
        .current_dir(&fixture.home)
        .args(["ignore", "file", "add", rel_git_dir.to_str().unwrap()])
        .assert()
        .success();

    fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "scan",
            "--path",
            fixture.home.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("[masked]"))
        .stdout(predicate::str::contains("git/"));
}

#[test]
fn ignore_file_scan_marks_empty_tracked_folders_as_tracked() {
    let fixture = Fixture::new();

    let artifact_empty_dir = fixture.meta.join("[artifacts]/git/home/.config/git/themes");
    fs::create_dir_all(&artifact_empty_dir).unwrap();

    let target_empty_dir = fixture.home.join(".config/git/themes");
    fs::create_dir_all(&target_empty_dir).unwrap();

    let git_dir = fixture.home.join(".config/git");

    fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "scan",
            "--path",
            git_dir.to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("[tracked]   themes/"));
}

#[test]
fn ignore_file_scan_sorts_directories_first_case_insensitively() {
    let fixture = Fixture::new();

    let test_dir = fixture.home.join(".config/testdir");
    fs::create_dir_all(test_dir.join("Thunar")).unwrap();
    fs::create_dir_all(test_dir.join("activitywatch")).unwrap();
    fs::write(test_dir.join("accels.scm"), "content").unwrap();

    let output = fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "scan",
            "--path",
            test_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);

    let pos_aw = stdout.find("activitywatch/").expect("found activitywatch");
    let pos_thunar = stdout.find("Thunar/").expect("found Thunar");
    let pos_file = stdout.find("accels.scm").expect("found accels.scm");

    assert!(
        pos_aw < pos_thunar,
        "activitywatch/ should come before Thunar/"
    );
    assert!(
        pos_thunar < pos_file,
        "Thunar/ (directory) should come before accels.scm (file)"
    );
}

#[test]
fn ignore_file_scan_marks_all_ignored_folder_as_ignored() {
    let fixture = Fixture::new();

    let config_dir = fixture.home.join(".config");
    let store_dir = config_dir.join("configstore/update-notifier-@google");
    fs::create_dir_all(&store_dir).unwrap();
    fs::write(store_dir.join("gemini-cli.json"), "{}").unwrap();

    let target_file = store_dir.join("gemini-cli.json");
    let rel_file = target_file.strip_prefix(&fixture.home).unwrap();

    fixture
        .cmd()
        .current_dir(&fixture.home)
        .args(["ignore", "file", "add", rel_file.to_str().unwrap()])
        .assert()
        .success();

    fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "scan",
            "--path",
            config_dir.join("configstore").to_str().unwrap(),
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "[ignored]   update-notifier-@google/",
        ));

    fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "scan",
            "--path",
            config_dir.join("configstore").to_str().unwrap(),
            "--filter",
            "untracked",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("update-notifier-@google").not());
}

#[test]
fn ignore_file_scan_shows_tracked_file_under_masked_ignored_folder() {
    let fixture = Fixture::new();

    let config_dir = fixture.home.join(".config");
    let bashtop_dir = config_dir.join("bashtop");
    fs::create_dir_all(&bashtop_dir).unwrap();
    fs::write(bashtop_dir.join("bashtop.cfg"), "tracked_content").unwrap();
    fs::write(bashtop_dir.join("cache.tmp"), "untracked_content").unwrap();

    let themes_dir = bashtop_dir.join("themes");
    fs::create_dir_all(&themes_dir).unwrap();
    fs::write(themes_dir.join("light.theme"), "theme").unwrap();

    // Adopt bashtop.cfg into enabled artifact 'artifacts/git' so it becomes tracked
    fixture
        .cmd()
        .current_dir(&fixture.home)
        .args([
            "adopt",
            "file",
            "artifacts/git",
            ".config/bashtop/bashtop.cfg",
        ])
        .assert()
        .success();

    // Add .config/bashtop to ignored_folders
    fixture
        .cmd()
        .args(["ignore", "file", "add", bashtop_dir.to_str().unwrap()])
        .assert()
        .success();

    // Deploy files so tracked bashtop.cfg exists on disk
    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    let output = fixture
        .cmd()
        .args([
            "ignore",
            "file",
            "scan",
            "--path",
            config_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(
        stdout.contains("[masked]"),
        "Should mark bashtop/ as [masked], got:\n{stdout}"
    );
    assert!(
        stdout.contains("bashtop/"),
        "Should contain bashtop/, got:\n{stdout}"
    );
    assert!(
        stdout.contains("[tracked]   bashtop.cfg"),
        "Should show tracked bashtop.cfg under masked bashtop/, got:\n{stdout}"
    );
    assert!(
        !stdout.contains("cache.tmp"),
        "Should NOT show untracked cache.tmp inside ignored bashtop/, got:\n{stdout}"
    );
    assert!(
        !stdout.contains("themes/"),
        "Should NOT show untracked themes/ inside ignored bashtop/, got:\n{stdout}"
    );
}

#[test]
fn ignore_file_list_treats_symlink_to_dir_as_dir() {
    let fixture = Fixture::new();

    let target_dir = fixture.home.join("real_dir");
    fs::create_dir_all(&target_dir).unwrap();

    #[cfg(unix)]
    std::os::unix::fs::symlink(&target_dir, fixture.home.join("sym_dir")).unwrap();

    #[cfg(unix)]
    {
        let sym_path = fixture.home.join("sym_dir");
        fixture
            .cmd()
            .args(["ignore", "file", "add", sym_path.to_str().unwrap()])
            .assert()
            .success();

        let output = fixture
            .cmd()
            .args([
                "ignore",
                "file",
                "list",
                "--path",
                fixture.home.to_str().unwrap(),
            ])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);

        assert!(
            stdout.contains("[ignored]   sym_dir/"),
            "Should list symlink to dir as [ignored] sym_dir/ with trailing slash, got:\n{stdout}"
        );
    }
}

#[test]
fn workspace_init_and_cd_manage_local_directory() {
    let temp = tempfile::TempDir::new().unwrap();
    let dotted_dir = temp.path().join("dotted_workspace");

    let mut cmd = assert_cmd::Command::cargo_bin("dotted").unwrap();
    cmd.args([
        "--dotted-dir",
        dotted_dir.to_str().unwrap(),
        "workspace",
        "init",
    ]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("initialized "));

    assert!(dotted_dir.join("[dotted].toml").exists());
    assert!(dotted_dir.join("[artifacts]").exists());

    let fixture = Fixture::new();
    fixture.cmd().args(["workspace", "cd"]).assert().success();
}

#[test]
fn workspace_pull_clones_configured_repository() {
    let fixture = Fixture::new();
    let temporary_root = fixture.meta.parent().expect("fixture temp directory");
    let remote = temporary_root.join("remote.git");
    fs::create_dir_all(&remote).expect("remote directory");
    git(&remote, &["init", "--bare"]);

    fs::remove_dir_all(fixture.meta.join("repo2")).expect("remove fixture repository");
    let config_path = fixture.meta.join("[dotted].toml");
    let mut config = fs::read_to_string(&config_path).expect("workspace config");
    config = config.replace(
        "https://example.invalid/repo2.git",
        remote.to_str().expect("remote path UTF-8"),
    );
    fs::write(config_path, config).expect("configure local remote");

    fixture.cmd().args(["workspace", "pull"]).assert().success();
    assert!(fixture.meta.join("repo2/.git").exists());
}

#[test]
fn workspace_push_commits_and_pushes_workspace_changes() {
    let fixture = Fixture::new();
    let temporary_root = fixture.meta.parent().expect("fixture temp directory");
    let remote = temporary_root.join("workspace.git");
    fs::create_dir_all(&remote).expect("remote directory");
    git(&remote, &["init", "--bare"]);

    git(&fixture.meta, &["init", "--initial-branch=master"]);
    git(&fixture.meta, &["config", "user.name", "Dotted tests"]);
    git(
        &fixture.meta,
        &["config", "user.email", "tests@example.com"],
    );
    git(&fixture.meta, &["config", "commit.gpgsign", "false"]);
    git(
        &fixture.meta,
        &[
            "remote",
            "add",
            "origin",
            remote.to_str().expect("remote path UTF-8"),
        ],
    );
    git(&fixture.meta, &["add", "."]);
    git(&fixture.meta, &["commit", "-m", "initial"]);
    git(
        &fixture.meta,
        &["push", "--set-upstream", "origin", "master"],
    );
    let config_path = fixture.meta.join("[dotted].toml");
    let mut config = fs::read_to_string(&config_path).expect("workspace config");
    config.push_str("\n# push test\n");
    fs::write(config_path, config).expect("workspace change");

    fixture.cmd().args(["workspace", "push"]).assert().success();

    let pushed_config = git(&remote, &["show", "master:[dotted].toml"]);
    assert!(pushed_config.contains("# push test"));
}

#[test]
fn backup_restore_reverts_file_to_previous_snapshot() {
    let fixture = Fixture::new();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    let git_config_path = fixture.home.join(".config/git/config");
    let original = fs::read_to_string(&git_config_path).unwrap();

    fs::write(&git_config_path, "[user]\nname = modified\n").unwrap();
    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();

    let backups_dir = fixture.home.join(".cache/dotted/backups");
    let mut entries: Vec<_> = fs::read_dir(&backups_dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .collect();
    entries.sort_by_key(fs::DirEntry::file_name);

    if let Some(latest) = entries.last() {
        let ts = latest.file_name().into_string().unwrap();
        fixture
            .cmd()
            .args(["backup", "restore", &ts])
            .assert()
            .success();

        let restored = fs::read_to_string(&git_config_path).unwrap();
        assert_eq!(restored, original);
    }
}

#[test]
fn closed_input_never_counts_as_yes() {
    let fixture = Fixture::new();
    let target = fixture.home.join(".config/git/config");

    fixture.cmd().args(["deploy", "apply"]).assert().success();
    assert!(!target.exists());

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();
    fixture
        .cmd()
        .args(["artifact", "uninstall", "/git"])
        .assert()
        .success();
    assert!(target.exists());
}

#[test]
fn removed_paths_restore_to_their_real_location() {
    let fixture = Fixture::new();
    let manifest = fixture.meta.join("[artifacts]/git/[bin].toml");
    let mut content = fs::read_to_string(&manifest).unwrap();
    content.push_str("\n[config]\nremove = [\"~/.somefile\"]\n");
    fs::write(&manifest, content).unwrap();
    let file = fixture.home.join(".somefile");
    fs::write(&file, "keep me").unwrap();

    fixture
        .cmd()
        .args(["artifact", "uninstall", "/git", "--yes"])
        .assert()
        .success();
    assert!(!file.exists());

    let snapshot = fs::read_dir(fixture.home.join(".cache/dotted/backups"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .file_name()
        .into_string()
        .unwrap();
    fixture
        .cmd()
        .args(["backup", "restore", &snapshot])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&file).unwrap(), "keep me");

    // A changed file is only overwritten with --yes.
    fs::write(&file, "newer").unwrap();
    fixture
        .cmd()
        .args(["backup", "restore", &snapshot])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&file).unwrap(), "newer");
    fixture
        .cmd()
        .args(["backup", "restore", &snapshot, "~/.somefile", "--yes"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&file).unwrap(), "keep me");
}

#[test]
fn closed_input_aborts_a_deploy_conflict() {
    let fixture = Fixture::new();
    let target = fixture.home.join(".config/git/config");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "mine").unwrap();

    // "y" answers the artifact prompt, then input ends at the conflict prompt.
    fixture
        .cmd()
        .args(["deploy", "apply", "/git"])
        .write_stdin("y\n")
        .timeout(std::time::Duration::from_secs(10))
        .assert()
        .failure()
        .stderr(predicate::str::contains("aborted"));
    assert_eq!(fs::read_to_string(&target).unwrap(), "mine");
}

#[test]
fn workspace_format_keeps_custom_files() {
    let fixture = Fixture::new();
    let gitignore = fixture.meta.join(".gitignore");
    let agents = fixture.meta.join("AGENTS.md");
    fs::write(&gitignore, "*\n!keep-me\n").unwrap();
    fs::write(&agents, "my notes").unwrap();

    fixture
        .cmd()
        .args(["workspace", "format"])
        .assert()
        .success();
    let ignored = fs::read_to_string(&gitignore).unwrap();
    assert!(ignored.starts_with("*\n!keep-me\n"));
    assert!(ignored.contains("!AGENTS.md"));
    assert_eq!(fs::read_to_string(&agents).unwrap(), "my notes");

    fixture
        .cmd()
        .args(["workspace", "format", "--yes"])
        .assert()
        .success();
    assert_ne!(fs::read_to_string(&agents).unwrap(), "my notes");
}

#[test]
fn missing_enabled_artifact_is_skipped_with_a_warning() {
    let fixture = Fixture::new();
    fs::remove_dir_all(fixture.meta.join("[artifacts]/git")).unwrap();

    fixture
        .cmd()
        .args(["deploy", "status"])
        .assert()
        .success()
        .stderr(predicate::str::contains("skipping enabled artifact /git"))
        .stdout(predicate::str::contains("repo2/neovim"));
}

#[test]
fn more_specific_settings_override_a_general_disable() {
    let fixture = Fixture::new();
    let general = fixture.meta.join("[settings]/[device]/[user].toml");
    let specific = fixture.meta.join("[settings]/laptop/user1.toml");
    fs::create_dir_all(general.parent().unwrap()).unwrap();
    fs::create_dir_all(specific.parent().unwrap()).unwrap();
    fs::write(&general, "[artifacts]\ndisable = [\"/git\"]\n").unwrap();
    fs::write(&specific, "[artifacts]\nenable = [\"/git\"]\n").unwrap();

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();
    assert!(fixture.home.join(".config/git/config").exists());
}

#[test]
fn adopting_a_folder_asks_before_overwriting() {
    let fixture = Fixture::new();
    let folder = fixture.home.join(".config/app");
    fs::create_dir_all(&folder).unwrap();
    let source = folder.join("init");
    let stored = fixture.meta.join("[artifacts]/git/home/.config/app/init");
    let adopt = ["adopt", "file", "/git", folder.to_str().unwrap()];

    fs::write(&source, "first").unwrap();
    fixture.cmd().args(adopt).assert().success();
    fs::write(&source, "second").unwrap();
    fixture.cmd().args(adopt).assert().failure();
    assert_eq!(fs::read_to_string(&stored).unwrap(), "first");
    fixture
        .cmd()
        .args(adopt)
        .write_stdin("r\n")
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&stored).unwrap(), "second");
}

#[test]
fn hand_edited_env_file_is_not_overwritten_silently() {
    let fixture = Fixture::new();
    let env = fixture.home.join(".config/dotted/env.sh");
    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();
    let generated = fs::read_to_string(&env).unwrap();
    fs::write(&env, format!("{generated}export MINE=1\n")).unwrap();

    fixture.cmd().args(["deploy", "apply"]).assert().success();
    assert!(fs::read_to_string(&env).unwrap().contains("MINE=1"));

    fixture
        .cmd()
        .args(["deploy", "apply", "--yes"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&env).unwrap(), generated);
}

#[test]
fn repository_update_is_not_offered_for_replaced_values() {
    let fixture = Fixture::new();
    let settings = fixture.meta.join("[settings]/laptop/user1.toml");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, "[replace]\nMY_EMAIL = \"me@example.org\"\n").unwrap();
    let source = fixture.meta.join("[artifacts]/git/home/.config/git/config");
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, "email = MY_EMAIL\n").unwrap();
    let target = fixture.home.join(".config/git/config");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    fs::write(&target, "email = me@example.org\nextra\n").unwrap();

    fixture
        .cmd()
        .args(["deploy", "apply", "/git"])
        .write_stdin("y\nu\nl\n")
        .assert()
        .success()
        .stdout(predicate::str::contains("cannot be updated"));
    assert_eq!(fs::read_to_string(&source).unwrap(), "email = MY_EMAIL\n");
}

#[test]
fn download_hash_is_verified() {
    let fixture = Fixture::new();
    // BLAKE2b-512 of an empty file, as printed by b2sum.
    let hash = "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce";
    let manifest = fixture.meta.join("[artifacts]/git/[bin].toml");
    let content = fs::read_to_string(&manifest).unwrap();
    let arch = std::env::consts::ARCH;
    let content = format!(
        "{content}\n[download.{arch}]\nurl = \"https://example.org/hashed-tool\"\ninstall = \"local\"\nhash = \"{hash}\"\n"
    );
    fs::write(&manifest, content).unwrap();
    let installed = fixture.home.join(".local/bin/hashed-tool");
    fs::create_dir_all(installed.parent().unwrap()).unwrap();

    let status = ["deploy", "status", "/git"];
    fs::write(&installed, "").unwrap();
    fixture
        .cmd()
        .args(status)
        .assert()
        .success()
        .stdout(predicate::str::contains("[mismatch]").not());

    fs::write(&installed, "tampered").unwrap();
    fixture
        .cmd()
        .args(status)
        .assert()
        .success()
        .stdout(predicate::str::contains("[mismatch]"));
    fixture
        .cmd()
        .args(["deploy", "apply", "/git", "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("b2sum --check"));
}
