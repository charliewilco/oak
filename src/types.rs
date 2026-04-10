//! Shared domain types.

use std::path::PathBuf;

use serde_derive::Deserialize;

/// Strategy used to determine which source paths are mirrored.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum SyncStrategy {
    Full,
    Subtree,
}

/// Parsed and validated application configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    pub source: PathBuf,
    pub target: String,
    pub strategy: SyncStrategy,
    pub subtree: Option<PathBuf>,
    pub preserve_history: bool,
    pub branch: String,
    pub exclude: Vec<String>,
}

/// Outcome of a sync preparation or execution.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncResult {
    pub strategy: SyncStrategy,
    pub files_staged: usize,
    pub files_excluded: usize,
    pub commit_sha: Option<String>,
    pub dry_run: bool,
    pub target: String,
    pub timestamp: String,
}

/// Rule match emitted for excluded paths.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RuleViolation {
    pub path: PathBuf,
    pub matched_rule: String,
}
