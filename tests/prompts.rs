#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Drives the colored menus through a pseudo-terminal.

use rexpect::session::{PtySession, spawn_command};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use tempfile::TempDir;

const DOWN: &str = "\x1b[B";
const UP: &str = "\x1b[A";

struct Sandbox {
    _temp: TempDir,
    workspace: PathBuf,
    home: PathBuf,
    source: PathBuf,
    target: PathBuf,
}

impl Sandbox {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let workspace = temp.path().join("ws");
        let home = temp.path().join("home");
        let source = workspace.join("[artifacts]/a/home/.rc");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::create_dir_all(workspace.join("[settings]/laptop")).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(workspace.join("[dotted].toml"), "").unwrap();
        fs::write(
            workspace.join("[artifacts]/[about].toml"),
            "[about.a]\nr = 1\ndescription = \"\"\n",
        )
        .unwrap();
        fs::write(
            workspace.join("[settings]/laptop/u.toml"),
            "[artifacts]\nenable = [\"/a\"]\n",
        )
        .unwrap();
        fs::write(&source, "new\n").unwrap();
        let target = home.join(".rc");
        Self {
            _temp: temp,
            workspace,
            home,
            source,
            target,
        }
    }

    fn run(&self, args: &[&str]) -> PtySession {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dotted"));
        command
            .arg("--dotted-dir")
            .arg(&self.workspace)
            .arg("--home-dir")
            .arg(&self.home)
            .args(["--device", "laptop", "--user", "u"])
            .args(args)
            .env("TERM", "xterm")
            .env_remove("SUDO_USER")
            .env_remove("NO_COLOR");
        spawn_command(command, Some(10_000)).unwrap()
    }
}

/// Waits for `prompt`, sends `keys`, then waits for the program to exit.
fn answer(session: &mut PtySession, prompt: &str, keys: &str) {
    session.exp_string(prompt).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(100));
    session.send(keys).unwrap();
    session.flush().unwrap();
}

#[test]
fn enter_declines_the_apply_menu() {
    let sandbox = Sandbox::new();
    let mut session = sandbox.run(&["deploy", "apply"]);
    answer(&mut session, "apply /a?", "\r");
    session.exp_eof().unwrap();
    assert!(!sandbox.target.exists());
}

#[test]
fn enter_keeps_your_file_on_conflict_and_arrows_choose_an_option() {
    for (keys, expected) in [
        (String::from("\r"), "mine\n"),
        (format!("{UP}{UP}\r"), "mine\n"),
        (format!("{UP}{UP}{UP}\r"), "new\n"),
        (format!("{DOWN}\r"), "mine\n"),
    ] {
        let sandbox = Sandbox::new();
        fs::write(&sandbox.target, "mine\n").unwrap();
        let mut session = sandbox.run(&["deploy", "apply"]);
        answer(&mut session, "apply /a?", "y");
        answer(&mut session, "Conflict while writing", &keys);
        session.exp_eof().unwrap();
        assert_eq!(
            fs::read_to_string(&sandbox.target).unwrap(),
            expected,
            "{keys:?}"
        );
        assert_eq!(fs::read_to_string(&sandbox.source).unwrap(), "new\n");
    }
}

#[test]
fn enter_declines_the_sync_menu() {
    let sandbox = Sandbox::new();
    fs::write(&sandbox.target, "mine\n").unwrap();
    let mut session = sandbox.run(&["sync"]);
    answer(&mut session, "Save ~/.rc", "\r");
    session.exp_eof().unwrap();
    assert_eq!(fs::read_to_string(&sandbox.source).unwrap(), "new\n");
}
