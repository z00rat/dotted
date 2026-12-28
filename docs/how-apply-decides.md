# How dotted decides what to change

Dotted copies files. It does not link your config files to the workspace. So the file on your system and the file in the artifact can differ, and dotted must work out who changed what.

## The record

Each time dotted writes or adopts a file, it stores a checksum in `~/.local/state/dotted/deployed.json`. The record belongs to one machine and is not in Git.

Dotted compares three things: the artifact, your system, and the record. It does not use modification times, because `git clone` and `touch` change them.

```mermaid
flowchart TD
	S{"System same as artifact?"}
	S -->|yes| OK["no label"]
	S -->|no| M{"System file exists?"}
	M -->|no, and dotted wrote this version| DEL["[deleted]"]
	M -->|no| NEW["[new]"]
	M -->|yes| W{"Who changed since the record?"}
	W -->|only the artifact| UP["[update]"]
	W -->|only you| ED["[edited]"]
	W -->|both, or no record| CF["[conflict]"]
```

## What each command does with a label

| Label        | `deploy apply`                  | `sync`                                |
| ------------ | ------------------------------- | ------------------------------------- |
| `[new]`      | writes the file                 | nothing                               |
| `[update]`   | writes the file, after a backup | nothing                               |
| `[edited]`   | leaves it                       | offers to save it                     |
| `[deleted]`  | leaves it deleted               | offers to remove it from the artifact |
| `[conflict]` | shows the difference and asks   | offers to save yours                  |

`apply` asks once for each artifact before it writes. `--force` also replaces `[edited]` and `[deleted]` files. With both `-y` and `--force`, it overwrites conflicts too.

## Why your first run shows conflicts

On a new machine, the record is empty. Dotted cannot tell whether a different file is old or is your work, so it calls the file a conflict and asks. With `-y`, it skips conflicts.

## Merging

Dotted does not merge. You keep one whole file. The conflict prompt prints the path of the artifact copy, so you can compare the two files with your own tool.

## Which artifacts are active

Settings files apply from general to specific. A later file wins.

```mermaid
flowchart LR
	A["[device]/[user]"] --> B["[device]/name"]
	B --> C["device/[user]"]
	C --> D["device/name"]
```

If one file both enables and disables an artifact, the artifact is disabled. `artifact enable` and `artifact disable` edit only the last file in the chain.
