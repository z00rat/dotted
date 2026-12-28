# How to do everyday tasks

```mermaid
flowchart TD
	Q{"What do you want?"}
	Q -->|save my edits| S["dotted sync"]
	Q -->|get changes from another machine| P["workspace pull, then deploy apply"]
	Q -->|add a package or service| AD["dotted adopt"]
	Q -->|undo something| U["backup restore"]
	Q -->|remove an artifact| R["artifact uninstall"]
```

## Save edits you made on this machine

1. Run `dotted sync`.
2. Answer each question. `y` saves, and Enter skips.
3. Run `dotted workspace push`.

`sync` also offers new files in folders that you adopted as a whole. It offers to remove files that you deleted.

## Set up a second machine

```mermaid
sequenceDiagram
	participant You
	participant Dotted
	participant Git
	You->>Dotted: workspace init URL
	Dotted->>Git: clone
	You->>Dotted: workspace pull
	Dotted->>Git: clone shared repos
	You->>Dotted: artifact enable /shell
	You->>Dotted: deploy apply
	Dotted-->>You: asks before it writes
```

1. Run `dotted workspace init <your-git-url>`.
2. Run `dotted workspace pull`.
3. Run `dotted artifact list` to see what you can enable.
4. Run `dotted artifact enable /shell`.
5. Run `dotted deploy diff` to read the differences.
6. Run `dotted deploy apply`.

Don't use `-y` on a machine that already has its own config files. Read each conflict first.

## Adopt a folder

```sh
dotted adopt file /shell ~/.config/fish
```

Dotted remembers the folder, so `sync` finds files that you add later. A symlink stays a symlink.

## Record a package

```sh
dotted adopt package /shell starship --type archlinux
dotted adopt package /shell org.videolan.VLC --type flatpak
```

`apply` prints the install command for missing packages. You run it.

To print `paru` instead of `pacman`, edit the `archlinux` line under `[config]` in `[dotted].toml`:

```toml
archlinux = "paru -S --needed"
```

Don't add a second `[config]` table.

## Record a service

```sh
dotted adopt service /shell --scope user syncthing.service
```

Dotted records the current state: enabled, disabled, or masked. If you wrote the unit file yourself, dotted adopts the file too.

## Add a downloaded program

Add this to the artifact's `[bin].toml`:

```toml
[download.x86_64]
url = "https://example.org/tool"
install = "local"
hash = "<the hash that b2sum prints, without the file name>"
```

The program's name is the last part of the URL. `apply` lists the download and asks before it runs. Without `hash`, the list says `unverified`.

## Use different values on each machine

1. Write a placeholder, such as `MY_EMAIL`, in the file inside the artifact.
2. Add the value to the settings file for this machine, `[settings]/<device>/<user>.toml`:

```toml
[replace]
MY_EMAIL = "me@example.org"
```

`sync` never writes the real value back into that file. Edit the artifact file by hand.

## Use artifacts from a shared repository

```sh
dotted repo add friends <git-url>
dotted artifact list
dotted artifact enable friends/<name>
dotted deploy apply
```

Read the repository before you enable it. Its artifacts can start downloads and services, and can list paths that `uninstall` deletes.

## Restore a file

1. Run `dotted backup list` to find the snapshot timestamp.
2. Run `dotted backup restore <timestamp> ~/.bashrc`.
3. Answer `y`.

Leave out the path to restore the whole snapshot.

## Throw away your edit

```sh
dotted deploy apply --force
```

Dotted asks once for each artifact, then about each file that you edited. It restores deleted files without a second question. It makes a backup before it overwrites a file.

## Remove an artifact

| Command                            | What happens to the files on your system                         |
| ---------------------------------- | ---------------------------------------------------------------- |
| `dotted artifact disable /shell`   | They stay. Dotted lists them.                                    |
| `dotted artifact uninstall /shell` | Dotted deletes unchanged files, and keeps files that you edited. |

`uninstall` also deletes every path in the artifact's `[config].remove`. It shows the list and asks first.
