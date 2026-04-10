# oak Specification

Status: Draft v1

Purpose: Define a Rust CLI tool that synchronizes a private repository to a public mirror,
applying configurable exclusion rules and transformation policies before each push.

---

## 1. Problem Statement

`oak` solves the operational burden of maintaining an open-source mirror of a private
repository. Without a dedicated tool, developers must manually track which files are safe to
publish, manage separate remotes, and remember to keep the public repo current — all error-prone
and tedious.

The tool solves four specific problems:

- It makes the public mirror a repeatable, automated output of the private repo rather than a
  manually maintained parallel artifact.
- It encodes the "what is safe to publish" policy in a versioned config file (`oak.toml`) that
  lives alongside the code.
- It prevents accidental secret exposure by making exclusion rules explicit and checkable before
  any push occurs.
- It supports two common publishing patterns — full-repo mirroring and subtree extraction — without
  requiring different tools or scripts for each.

Important boundary:

- `oak` is a push tool, not a sync engine. It moves changes from source to target, never the
  reverse.
- Secret scanning is out of scope. `oak` applies user-defined exclusion rules; it does not
  detect secrets not covered by those rules. Use a dedicated scanner (e.g. `git-secrets`,
  `trufflehog`) alongside `oak`.

---

## 2. Goals and Non-Goals

### 2.1 Goals

- Read configuration from a versioned `oak.toml` file in the source repository.
- Support two sync strategies: full-repo mirror and subtree extraction.
- Apply glob-based exclusion rules to every file path before pushing.
- Provide a `--dry-run` mode that prints what would be pushed without modifying any remote.
- Push to the target remote with a clean, single commit when history preservation is disabled.
- Preserve filtered commit history when history preservation is enabled.
- Validate configuration and catch rule violations before any network operation.
- Emit structured, operator-readable output for all sync operations.

### 2.2 Non-Goals

- Reverse sync (target → source).
- Secret detection beyond user-defined exclusion rules.
- Fan-out to multiple public targets in v1.
- GitHub Actions or CI integration as a first-class feature in v1.
- Rich terminal UI or web dashboard.
- Monorepo-to-many-repos fan-out in v1.

---

## 3. System Overview

### 3.1 Main Components

1. `Config Loader`
   - Reads and parses `oak.toml` from disk.
   - Resolves environment variable references in field values.
   - Returns a validated `Config` struct.

2. `Rule Engine`
   - Compiles exclusion glob patterns from config.
   - Evaluates every candidate file path against the compiled rule set.
   - Returns a filtered file list for the sync operation.

3. `Workspace Preparer`
   - Creates an ephemeral staging directory.
   - Copies or exports the source content (full repo or subtree) into staging.
   - Applies Rule Engine output, removing excluded paths.

4. `Target Writer`
   - Initializes or clones the target remote into the staging area.
   - Stages all prepared content.
   - Commits with a deterministic message.
   - Force-pushes to the target remote (history disabled) or performs a filtered branch push
     (history enabled).

5. `Status Reporter`
   - Compares current source state against the last synced state.
   - Emits a human-readable diff summary without performing any push.

6. `CLI`
   - Parses subcommands and flags.
   - Wires components together.
   - Surfaces errors with actionable messages.

### 3.2 Abstraction Layers

`oak` is organized in these layers:

1. `Policy Layer` (user-defined, repo-owned)
   - `oak.toml` exclusion rules and strategy selection.
   - Defines what is and is not publishable.

2. `Configuration Layer`
   - Typed parsing of `oak.toml`.
   - Defaults, environment variable indirection, and validation.

3. `Filtering Layer`
   - Glob compilation and path evaluation.
   - Produces the set of files that will be staged.

4. `Execution Layer`
   - Filesystem operations, staging, git interactions, and remote push.

5. `Observability Layer`
   - Structured log output and dry-run reporting.

### 3.3 External Dependencies

- Local filesystem for source repository content and ephemeral staging.
- Git CLI or a Rust git library (e.g. `git2`) for remote operations.
- Target remote (SSH or HTTPS) with write access.
- Host environment authentication for the target remote.

---

## 4. Core Domain Model

### 4.1 Entities

#### 4.1.1 Config

Parsed and validated `oak.toml` payload.

Fields:

- `repo.source` (string)
  - Path to the private source repository. Default: current working directory (`.`).
- `repo.target` (string)
  - Git remote URL for the public target repository.
- `sync.strategy` (enum: `full` | `subtree`)
  - Sync strategy. See Section 5.
- `sync.subtree` (string or null)
  - Relative path within source to publish as target root. Required when `strategy = subtree`.
- `sync.preserve_history` (boolean)
  - Whether to preserve filtered commit history. Default: `false`.
- `sync.branch` (string)
  - Target branch to push to. Default: `main`.
- `rules.exclude` (list of strings)
  - Glob patterns for paths to exclude. Evaluated against all candidate paths.

#### 4.1.2 SyncResult

Output record produced by a completed sync operation.

Fields:

- `strategy` (enum: `full` | `subtree`)
- `files_staged` (integer)
  - Count of files included after rule filtering.
- `files_excluded` (integer)
  - Count of files removed by rule filtering.
- `commit_sha` (string or null)
  - SHA of the commit pushed to the target. Null on dry-run.
- `dry_run` (boolean)
- `target` (string)
  - Remote URL of the target.
- `timestamp` (ISO 8601 string)

#### 4.1.3 RuleViolation

Reported when a file that matches an exclusion rule would have been staged.

Fields:

- `path` (string)
  - The file path that matched a rule.
- `matched_rule` (string)
  - The glob pattern that matched.

---

## 5. Sync Strategies

### 5.1 Full

The entire source repository is mirrored to the target. All paths are evaluated against the
exclusion rule set before staging. Files matching any rule are excluded.

Use this strategy when the public repo should mirror the full project structure minus sensitive
files.

### 5.2 Subtree

Only the directory defined in `sync.subtree` is pushed to the target root. The subtree path is
resolved relative to `repo.source`. Exclusion rules are applied to paths relative to the subtree
root.

Use this strategy when the public repo should expose a single package or module from a private
monorepo.

---

## 6. Exclusion Rules

Rules are defined as a list of glob patterns under `rules.exclude`. Patterns follow `.gitignore`
glob syntax.

A file is excluded if it matches **any** pattern in the list.

Rules are evaluated before any content is staged. No excluded file is ever written to the staging
area or committed to the target remote.

Examples of valid patterns:

```
.env*
secrets/
internal/
*.pem
*.key
```

The `oak check` command validates rules and reports any source files that would be excluded,
without performing a push. See Section 7.3.

---

## 7. CLI

### 7.1 `oak init`

Scaffolds an `oak.toml` in the current directory with commented defaults.

Flags:

- `--force` — Overwrites an existing `oak.toml`.

Behavior:

- Writes `oak.toml` to the current directory.
- Errors if `oak.toml` already exists and `--force` is not passed.

### 7.2 `oak sync`

Performs a sync from source to target.

```
oak sync [--dry-run] [--config <path>]
```

Flags:

- `--dry-run` — Prints what would be staged and pushed. Does not modify any remote.
- `--config <path>` — Path to `oak.toml`. Default: `./oak.toml`.

Behavior:

1. Loads and validates config.
2. Resolves candidate file list from source (full or subtree).
3. Applies exclusion rules.
4. On `--dry-run`: prints SyncResult summary and exits with success.
5. On live run: stages filtered content, commits, and pushes to target.
6. Emits structured output including `SyncResult`.

Exit codes:

- `0` — Sync succeeded (or dry-run completed).
- `1` — Configuration error.
- `2` — Reserved for future strict rule-policy violations; not emitted by current v1 commands.
- `3` — Git or remote operation failure.

### 7.3 `oak check`

Validates config and reports rule coverage.

```
oak check [--config <path>]
```

Behavior:

- Loads and validates `oak.toml`.
- Resolves the candidate file list.
- Reports which files would be excluded and by which rule.
- Exits successfully when config is valid, even if excluded files are found.
- Exits nonzero only if required config fields are missing or malformed.
- Does not connect to any remote.

### 7.4 `oak status`

Shows what has changed since the last sync.

```
oak status [--config <path>]
```

Behavior:

- Compares the current source HEAD against the last pushed commit SHA stored in local state.
- Prints a summary of added, modified, and deleted files (post-rule-filtering).
- Does not push anything.

---

## 8. Configuration File

`oak.toml` lives at the root of the source repository and is checked into version control.

Full example:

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
exclude = [
  ".env*",
  "secrets/",
  "internal/",
  "*.pem",
  "*.key",
]
```

### 8.1 Environment Variable Indirection

Field values prefixed with `$` are resolved from the host environment at runtime. Example:

```toml
[repo]
target = "$OAK_TARGET_REMOTE"
```

If the referenced variable is unset, `oak` exits with a configuration error before any operation.

---

## 9. History Modes

### 9.1 History Disabled (default)

Each sync produces a single, fresh commit on the target branch. The commit message is:

```
chore: sync from private repo [<source-sha>]
```

The target branch is force-pushed. This keeps the public repo history clean and prevents leaking
commit messages authored in the private repo.

### 9.2 History Enabled

`oak` performs a filtered branch push, replaying source commits that touch non-excluded paths.
Commit messages are preserved. Source-only paths are rewritten out of the history.

This mode requires more time and produces a mutable public history. Use only when public commit
history is important to consumers.

---

## 10. Observability

### 10.1 Structured Logs

All significant events emit structured log lines to stdout. Fields included on every log line:

- `timestamp` (ISO 8601)
- `level` (`info` | `warn` | `error`)
- `event` (string identifier)
- `strategy` (when applicable)
- `files_staged` / `files_excluded` (on completion)

### 10.2 Dry-Run Output

Dry-run mode prints a human-readable preview:

```
[dry-run] Strategy:       subtree (packages/core)
[dry-run] Files staged:   42
[dry-run] Files excluded: 5
[dry-run] Excluded paths:
  - secrets/api_key.txt       (matched: secrets/)
  - .env.production           (matched: .env*)
[dry-run] Target:         git@github.com:yourorg/public-repo.git
[dry-run] Branch:         main
[dry-run] No changes pushed.
```

---

## 11. Error Handling

- Configuration errors are reported before any git or network operation is attempted.
- Missing required fields produce a named error message identifying the field.
- Unresolved environment variable references produce an error naming the variable.
- Git operation failures surface the underlying error message from the git layer.
- All errors exit nonzero with a consistent exit code (see Section 7.2).

---

## 12. Implementation Checklist (Definition of Done)

### 12.1 Required for Conformance

- `oak.toml` loader with all fields from Section 4.1.1
- Typed config layer with defaults and `$` environment variable resolution
- Config validation before any git or network operation
- Full sync strategy: mirror entire repo minus excluded paths
- Subtree sync strategy: extract subdirectory as target root
- Glob-based rule engine evaluating all candidate paths
- Ephemeral staging directory creation and cleanup on exit
- Force-push with single deterministic commit (history disabled)
- Filtered branch push (history enabled)
- `--dry-run` flag on `oak sync`
- `oak init` command scaffolding `oak.toml`
- `oak init --force` overwrites existing config
- `oak check` command validating config and reporting excluded files
- `oak status` command summarizing changes since last sync
- Structured log output with required fields on every event
- Nonzero exit codes for all error conditions per Section 7.2

### 12.2 Recommended Extensions (Not Required for Conformance)

- TODO: Fan-out to multiple public targets from a single `oak.toml`.
- TODO: GitHub Actions workflow template generated by `oak init --ci`.
- TODO: `oak.toml` JSON schema for editor validation.
- TODO: `oak verify` command that clones the target and confirms excluded paths are absent.
- TODO: Pluggable commit message templates.
- TODO: lefthook-compatible pre-commit hook via `oak hook install`.

---

## Appendix A. Glob Pattern Reference

`oak` uses `.gitignore`-compatible glob syntax for exclusion rules.

| Pattern | Matches |
|---|---|
| `secrets/` | All files under `secrets/` directory |
| `.env*` | Any file beginning with `.env` |
| `*.pem` | Any file with a `.pem` extension, in any directory |
| `internal/**` | All files recursively under `internal/` |
| `config/prod.toml` | Exact path match |

Patterns are case-sensitive on case-sensitive filesystems.
