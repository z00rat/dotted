# Tutorial: put your first config file under dotted

In this tutorial you save one config file into dotted, change it, and save the change. It takes about 5 minutes.

```mermaid
flowchart LR
	A["1. init"] --> B["2. create"]
	B --> C["3. adopt"]
	C --> D["4. status"]
	D --> E["5. edit"]
	E --> F["6. sync"]
	F --> G["7. push"]
```

You need `git`, Rust, and Cargo.

## 1. Install dotted and create a workspace

From the dotted checkout, run:

```sh
cargo install --path .
dotted workspace init
```

You see `initialized ~/.local/share/dotted`. That folder is your workspace. It is a Git repository.

## 2. Create an artifact

An artifact is a named group of files, packages, and services.

```sh
dotted artifact create shell
```

You see `Created /shell`. The leading `/` means that the artifact is local to your workspace.

## 3. Adopt a file

This example uses `~/.bashrc`. Use any config file that you have.

```sh
dotted adopt file /shell ~/.bashrc
```

Dotted copies the file into the artifact. Then it asks `Enable /shell now?`. Answer `y`.

Only enabled artifacts take part in `status`, `diff`, `apply`, and `sync`. Enter means no.

## 4. Check the state

```sh
dotted deploy status
```

You see `/shell` with no file changes, because the system and the artifact match.

## 5. Change the file

Edit `~/.bashrc` and add one line. Then run:

```sh
dotted deploy status
```

The file has the label `[edited]`. You changed it, and the artifact did not.

## 6. Save the change

```sh
dotted sync
```

Dotted shows the difference and asks before it saves. Answer `y`.

## 7. Push it to your remote

Create an empty Git repository on your Git host. Then add it once:

```sh
git -C ~/.local/share/dotted remote add origin <your-git-url>
git -C ~/.local/share/dotted add -A
git -C ~/.local/share/dotted commit -m "first files"
git -C ~/.local/share/dotted push -u origin HEAD
```

After that, one command commits and pushes:

```sh
dotted workspace push
```

`workspace push` does not ask. Check that no adopted file holds a password or a key.

## Next

- [Do everyday tasks](how-to.md)
- [Understand what `apply` changes](how-apply-decides.md)
