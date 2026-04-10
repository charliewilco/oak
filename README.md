# oak

`oak` is a Rust CLI for syncing a private Git repository into a public mirror while applying
path-based exclusion rules.

## What it does

- Mirrors a private source repository into a public target repository.
- Supports full-repo syncs and subtree extraction.
- Applies `.gitignore`-style exclusion rules before anything is staged.
- Supports dry runs, local rule checks, and change summaries since the last sync.

## Installation

Build from source:

```bash
cargo build --release
./target/release/oak --help
```

Install into your Cargo bin directory:

```bash
cargo install --path .
oak --help
```

Tagged releases can also publish prebuilt binaries through GitHub Actions. See the release workflow in [.github/workflows/release.yml](/Users/charliewilco/Developer/oak/.github/workflows/release.yml).

## Quick Start

1. Generate a starter config:

```bash
oak init
```

2. Edit `oak.toml`:

```toml
[repo]
source = "."
target = "git@github.com:yourorg/public-repo.git"

[sync]
strategy = "full"
preserve_history = false
branch = "main"

[rules]
exclude = [".env*", "secrets/", "internal/", "*.pem", "*.key"]
```

3. Validate the config and see which files are excluded:

```bash
oak check
```

4. Preview what would be pushed:

```bash
oak sync --dry-run
```

5. Run the sync:

```bash
oak sync
```

## Configuration

`oak` reads `oak.toml` from the source repository root by default.

```toml
[repo]
source = "."
target = "git@github.com:yourorg/public-repo.git"

[sync]
strategy = "subtree"
subtree = "packages/core"
preserve_history = false
branch = "main"

[rules]
exclude = [".env*", "secrets/", "internal/", "*.pem", "*.key"]
```

Field reference:

- `repo.source`: path to the private source repository. Defaults to `.`.
- `repo.target`: target Git remote URL.
- `sync.strategy`: `full` or `subtree`.
- `sync.subtree`: required when `sync.strategy = "subtree"`.
- `sync.preserve_history`: when `false`, pushes a single fresh commit. When `true`, rewrites and replays publishable history.
- `sync.branch`: target branch name. Defaults to `main`.
- `rules.exclude`: `.gitignore`-style glob patterns evaluated against candidate paths.

Environment variable indirection is supported for string fields:

```toml
[repo]
target = "$OAK_TARGET_REMOTE"
```

## Commands

Initialize config:

```bash
oak init [--force]
```

Check config and exclusions locally:

```bash
oak check [--config ./oak.toml]
```

`oak check` is informational on valid config: it reports matched exclusions and still exits successfully.

Show publishable changes since the last successful sync:

```bash
oak status [--config ./oak.toml]
```

Preview or perform a sync:

```bash
oak sync [--dry-run] [--config ./oak.toml]
```

## Authentication and Prerequisites

- `repo.source` must point at a Git repository.
- `repo.target` must be a writable Git remote.
- Authentication uses whatever Git credentials are already available in the environment, typically an SSH agent or the Git credential helper configured on the machine.

## Sync Modes

`full` mirrors the entire repository except excluded paths.

`subtree` publishes only the configured subdirectory and rewrites that subtree to the target repo root. Exclusion rules are evaluated relative to the subtree root.

When `preserve_history = false`, `oak` creates a single deterministic commit with this message:

```text
chore: sync from private repo [<source-sha>]
```

When `preserve_history = true`, `oak` rebuilds filtered public history by replaying only commits that affect publishable content.

## Dry Run Output

`oak sync --dry-run` prints a human-readable preview and does not push to any remote or update local sync state.

## Automation and Scripting

- Human-readable command output is written to stdout.
- Structured JSON logs are emitted to stderr.
- String config values can reference environment variables with `$NAME`.
- Exit codes are stable and intended for scripts and CI.

## Exit Codes

- `0`: success
- `1`: configuration error
- `2`: reserved for future strict rule-policy violations; not emitted by current commands
- `3`: Git or remote failure

## Local State

After a successful live sync, `oak` records the current source HEAD in `.oak_state`. That file is internal bookkeeping and is not mirrored to the target.

## Safety and Limitations

- Live syncs force-push the configured target branch.
- `preserve_history = true` rebuilds filtered public history and currently rejects merge commits.
- Git submodules are not supported in preserved-history mode.
- `oak` applies explicit exclusion rules; it is not a secret scanner.
- Excluded files reported by `oak check` are expected policy matches, not command failures.

## End-to-End Example

```bash
oak init
$EDITOR oak.toml
oak check
oak sync --dry-run
oak sync
oak status
```

Typical flow:

1. Commit an `oak.toml` that defines the public boundary.
2. Run `oak check` to see which paths are excluded by policy.
3. Run `oak sync --dry-run` to preview the publishable snapshot.
4. Run `oak sync` once the preview looks correct.
5. Use `oak status` later to inspect publishable changes since the last successful sync.

## CI

GitHub Actions runs the same core checks used locally on every push and pull request:

- `cargo fmt --all --check`
- `cargo clippy --all-targets -- -D warnings`
- `cargo test`
- `cargo build --release`

Tagged releases can also build and attach platform-specific binaries.

## Development

Local quality commands:

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```
