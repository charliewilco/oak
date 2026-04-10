# oak — Codex Agent Prompt

You are building `oak`, a Rust CLI tool that syncs a private Git repository to a public mirror.
The full specification is in `SPEC.md` in this repository. Read it before writing any code.

---

## Your Task

Implement the v1 conformance checklist from `SPEC.md` Section 12.1. Every item on that list must
be working and tested before you consider the task complete.

---

## Stack

- **Language**: Rust (stable, latest edition)
- **CLI parsing**: `clap` (derive API)
- **TOML parsing**: `toml` + `serde` + `serde_derive`
- **Glob matching**: `globset`
- **Git operations**: `git2`
- **Filesystem**: `tempfile` for ephemeral staging, `walkdir` for path traversal
- **Logging**: `tracing` + `tracing-subscriber` (structured JSON output)
- **Error handling**: `anyhow` for application errors, `thiserror` for typed domain errors

Do not introduce dependencies not on this list without a clear reason. Keep `Cargo.toml` lean.

---

## Project Structure

Scaffold the project as follows:

```
oak/
├── Cargo.toml
├── SPEC.md               # copy of the spec — do not modify
├── README.md             # brief usage guide
├── src/
│   ├── main.rs           # CLI entrypoint, clap setup, subcommand dispatch
│   ├── config.rs         # Config struct, oak.toml loader, env var resolution
│   ├── rules.rs          # RuleEngine — glob compilation and path filtering
│   ├── preparer.rs       # WorkspacePreparer — staging dir, file copy, rule application
│   ├── writer.rs         # TargetWriter — git init/clone, commit, push
│   ├── reporter.rs       # StatusReporter — diff summary since last sync
│   ├── types.rs          # Shared types: SyncResult, RuleViolation, SyncStrategy
│   └── error.rs          # Typed error enum using thiserror
└── tests/
    ├── config_tests.rs
    ├── rules_tests.rs
    └── sync_tests.rs
```

---

## Implementation Requirements

Work through each component in order. Do not move to the next component until the current one
compiles and its tests pass.

### 1. Types (`src/types.rs`)

Define these types exactly as specified in SPEC.md Section 4:

```rust
pub enum SyncStrategy { Full, Subtree }

pub struct Config {
    pub source: PathBuf,
    pub target: String,
    pub strategy: SyncStrategy,
    pub subtree: Option<PathBuf>,
    pub preserve_history: bool,
    pub branch: String,
    pub exclude: Vec<String>,
}

pub struct SyncResult {
    pub strategy: SyncStrategy,
    pub files_staged: usize,
    pub files_excluded: usize,
    pub commit_sha: Option<String>,
    pub dry_run: bool,
    pub target: String,
    pub timestamp: String,
}

pub struct RuleViolation {
    pub path: PathBuf,
    pub matched_rule: String,
}
```

### 2. Error types (`src/error.rs`)

```rust
#[derive(thiserror::Error, Debug)]
pub enum OakError {
    #[error("Configuration error: {0}")]
    Config(String),
    #[error("Rule violation: {path} matched rule `{rule}`")]
    RuleViolation { path: String, rule: String },
    #[error("Git error: {0}")]
    Git(#[from] git2::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Environment variable `{0}` is not set")]
    MissingEnvVar(String),
}
```

Exit codes must match SPEC.md Section 7.2:
- Config errors → exit 1
- Rule violations → exit 2
- Git/remote failures → exit 3

### 3. Config Loader (`src/config.rs`)

- Parse `oak.toml` using `serde` deserialization.
- Apply defaults: `source = "."`, `preserve_history = false`, `branch = "main"`.
- Resolve any field value beginning with `$` as an environment variable. If the variable is unset,
  return `OakError::MissingEnvVar`.
- `strategy = "subtree"` requires `subtree` to be set; return `OakError::Config` if missing.
- Expose a `Config::load(path: &Path) -> Result<Config, OakError>` function.

### 4. Rule Engine (`src/rules.rs`)

- Accept a `Vec<String>` of glob patterns.
- Compile patterns with `globset::GlobSet`.
- Expose `RuleEngine::filter(paths: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<RuleViolation>)`.
- A path is excluded if it matches any pattern. Patterns are case-sensitive.

### 5. Workspace Preparer (`src/preparer.rs`)

- Create a `tempfile::TempDir` as the staging area.
- For `SyncStrategy::Full`: walk the source repo root with `walkdir`, skip `.git/`.
- For `SyncStrategy::Subtree`: walk only the `subtree` subdirectory; stage files at target root
  (strip the subtree prefix from paths).
- After collecting paths, pass them through `RuleEngine::filter`.
- Copy staged files into the temp dir, preserving relative directory structure.
- Return the temp dir path and a `SyncResult` (sans `commit_sha`).

### 6. Target Writer (`src/writer.rs`)

- Accept the staging path and `Config`.
- When `preserve_history = false`:
  - Init a new git repo in staging.
  - Add the target remote.
  - Stage all files.
  - Commit with message: `chore: sync from private repo [<source-sha>]`.
  - Force-push to `config.branch` on the target remote.
  - Return the new commit SHA.
- When `preserve_history = true`:
  - Clone the target remote into staging.
  - Perform a filtered branch push replaying source commits that touch non-excluded paths.
  - Return the HEAD SHA after push.
- Use `git2` for all git operations. Do not shell out to `git`.

### 7. Status Reporter (`src/reporter.rs`)

- Read the last synced commit SHA from `.oak_state` file at source root (if it exists).
- Compare source HEAD against that SHA using `git2`.
- Print a summary of added, modified, and deleted files (after applying rule filtering).
- Do not push or modify any remote.

### 8. CLI (`src/main.rs`)

Implement four subcommands with `clap`:

**`oak init [--force]`**
- Write a templated `oak.toml` with all fields commented with defaults.
- Fail if `oak.toml` exists and `--force` is not passed.

**`oak sync [--dry-run] [--config <path>]`**
- Load config → prepare workspace → on dry-run print preview and exit 0 → otherwise write to
  target.
- On dry-run, print the formatted output from SPEC.md Section 10.2 exactly.

**`oak check [--config <path>]`**
- Load and validate config.
- Walk source, apply rules, print excluded file list with matched rule.
- Exit nonzero on config errors; do not connect to any remote.

**`oak status [--config <path>]`**
- Load config, run StatusReporter, print diff summary.

---

## Testing Requirements

Write tests in `tests/`. Every test must pass with `cargo test`.

### Config tests (`tests/config_tests.rs`)

- Parses a valid `oak.toml` and produces the correct `Config` struct.
- Applies default values for omitted fields.
- Returns `OakError::Config` when `strategy = subtree` and `subtree` is missing.
- Resolves `$ENV_VAR` references from the environment.
- Returns `OakError::MissingEnvVar` when a referenced env var is not set.

### Rule Engine tests (`tests/rules_tests.rs`)

- Files matching an exclude pattern are returned as `RuleViolation`s.
- Files not matching any pattern are returned in the staged list.
- Pattern `secrets/` excludes all files under that directory.
- Pattern `.env*` excludes `.env`, `.env.production`, `.env.local`.
- Pattern `*.pem` excludes files with `.pem` extension in any subdirectory.
- An empty exclude list excludes nothing.

### Sync tests (`tests/sync_tests.rs`)

- `--dry-run` does not create any git commits or push to any remote.
- Staged file count matches source minus excluded.
- Subtree strategy strips the subtree prefix from staged paths.
- Full strategy skips `.git/` contents.

---

## Code Quality

- Run `cargo clippy -- -D warnings` and fix all warnings before finishing.
- Run `cargo fmt` before finishing.
- Every public function must have a doc comment.
- Do not use `unwrap()` in application code. Use `?` and `anyhow::Context`.

---

## Definition of Done

You are done when:

1. `cargo build --release` succeeds with no warnings.
2. `cargo test` passes with all tests green.
3. `cargo clippy -- -D warnings` emits no warnings.
4. All items in SPEC.md Section 12.1 are implemented.
5. `oak init` produces a valid `oak.toml`.
6. `oak check` exits 0 on a valid config with no rule violations.
7. `oak sync --dry-run` prints the correct preview format and exits 0.
