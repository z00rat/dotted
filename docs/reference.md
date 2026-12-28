# Reference

Run `dotted <command> --help` for every argument.

## Commands

| Command                                   | Purpose                                          |
| ----------------------------------------- | ------------------------------------------------ |
| `workspace init [url]`                    | Create or clone the workspace                    |
| `workspace pull`, `workspace push`        | Sync with Git. `push` pushes only your workspace |
| `workspace doctor`, `workspace format`    | Check and format the config files                |
| `workspace cd`                            | Open a shell in the workspace                    |
| `artifact list`, `show`, `create`         | Find and make artifacts                          |
| `artifact enable`, `disable`, `uninstall` | Turn artifacts on, off, or remove them           |
| `adopt file`, `package`, `service`        | Record something from your system                |
| `deploy status`, `diff`                   | Read pending changes                             |
| `deploy apply [artifact]`                 | Change the system                                |
| `deploy orphans`                          | List installed things that no artifact records   |
| `sync [artifact]`                         | Save your system changes into artifacts          |
| `repo list`, `add`, `remove`, `about`     | Manage shared repositories                       |
| `ignore file`, `package`, `service`       | Hide things from reports                         |
| `backup list`, `restore`                  | Read and restore backups                         |
| `shell env`, `shell completions`          | Shell setup                                      |

## Flags that skip questions

| Command                           | With `-y`                                                                                                      |
| --------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| `deploy apply`                    | Writes `[new]` and `[update]` files. Skips conflicts. Runs downloads and services, with `sudo` for system ones |
| `deploy apply --force`            | Also overwrites `[edited]` and `[conflict]` files, and restores `[deleted]` ones                               |
| `sync`                            | Saves `[edited]` files. Skips conflicts, new files, and deleted files                                          |
| `artifact uninstall`              | Deletes without a question                                                                                     |
| `backup restore`                  | Overwrites without a question                                                                                  |
| `repo remove`, `workspace format` | Removes, or replaces `AGENTS.md`, without a question                                                           |

Without `-y`, only `y` or `yes` means yes. Enter and closed input mean no.

## Files

| Path                              | Content                                                         |
| --------------------------------- | --------------------------------------------------------------- |
| `~/.local/share/dotted/`          | Workspace                                                       |
| `[dotted].toml`                   | Workspace config and shared repositories                        |
| `[local].toml`                    | `device = "name"`, to override the hostname                     |
| `[settings]/<device>/<user>.toml` | Enabled artifacts, ignore rules, `[replace]`, and `[env]`       |
| `[artifacts]/<name>/`             | Local artifact                                                  |
| `~/.config/dotted/env.sh`         | Generated environment variables. Load it from your shell config |
| `~/.local/state/dotted/`          | Record of deployed files                                        |
| `~/.cache/dotted/backups/`        | Backups                                                         |

## Artifact layout

| Path in the artifact | Path on the system |
| -------------------- | ------------------ |
| `home/x`             | `~/x`              |
| `root/x`             | `/root/x`          |
| `etc/x`              | `/etc/x`           |

## `[bin].toml`

```toml
[env]
EDITOR = "nvim"

[distro.archlinux]
packages = ["neovim"]

[flatpak]
packages = ["org.example.App"]

[services.user]
units = ["syncthing.service"]   # enabled
disabled = []
masked = []

[download.x86_64]               # or download.arm64
url = "https://example.org/tool"
install = "local"               # ~/.local/bin, or "system" for /usr/local/bin
hash = "<128 hex characters>"   # optional, BLAKE2b only

[config]
remove = ["~/.cache/tool"]      # uninstall deletes these paths
folders = ["home/.config/tool"] # written by adopt, read by sync
```

For an archive, use `zip` instead of `url`, and set `path` to the file inside the archive. The `hash` is for that file, not for the archive.

The installed name is the last part of `path`, or of the URL if there is no `path`.

Supported distributions are `archlinux`, `fedora`, and `ubuntu`.

## Limits

- Dotted never installs packages.
- Dotted does not merge files.
- A download without `hash` is not verified.
- `deploy orphans` can list packages of an enabled artifact that is missing from disk.
