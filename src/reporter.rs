//! Status reporting for changes since the last sync.

use std::fs;
use std::path::{Path, PathBuf};

use git2::{Delta, DiffOptions, Oid, Repository};

use crate::error::OakError;
use crate::rules::RuleEngine;
use crate::types::{Config, SyncStrategy};

/// Human-readable diff summary for `oak status`.
#[derive(Debug, Default)]
pub struct StatusSummary {
    pub added: Vec<PathBuf>,
    pub modified: Vec<PathBuf>,
    pub deleted: Vec<PathBuf>,
}

/// Reports source changes since the last recorded sync.
#[derive(Debug, Default)]
pub struct StatusReporter;

impl StatusReporter {
    /// Computes a filtered change summary from the source repository and local sync state.
    pub fn report(config: &Config) -> Result<StatusSummary, OakError> {
        let repository = Repository::open(&config.source)?;
        let rule_engine = RuleEngine::new(&config.exclude)?;
        let head_commit = repository.head()?.peel_to_commit()?;
        let base_commit = last_synced_sha(&config.source)
            .and_then(|sha| Oid::from_str(sha.trim()).ok())
            .and_then(|oid| repository.find_commit(oid).ok());

        let head_tree = head_commit.tree()?;
        let base_tree = base_commit.as_ref().and_then(|commit| commit.tree().ok());
        let mut diff_options = DiffOptions::new();
        if let SyncStrategy::Subtree = config.strategy
            && let Some(subtree) = &config.subtree
        {
            diff_options.pathspec(subtree);
        }
        let diff = repository.diff_tree_to_tree(
            base_tree.as_ref(),
            Some(&head_tree),
            Some(&mut diff_options),
        )?;

        let mut summary = StatusSummary::default();
        for delta in diff.deltas() {
            let raw_path = delta
                .new_file()
                .path()
                .or_else(|| delta.old_file().path())
                .map(Path::to_path_buf);
            let Some(path) = raw_path else {
                continue;
            };
            let Some(relative_path) = normalize_status_path(config, &path) else {
                continue;
            };
            if relative_path == Path::new(".oak_state") {
                continue;
            }
            if rule_engine.check_path(&relative_path).is_some() {
                continue;
            }

            match delta.status() {
                Delta::Added => summary.added.push(relative_path),
                Delta::Deleted => summary.deleted.push(relative_path),
                _ => summary.modified.push(relative_path),
            }
        }

        summary.added.sort();
        summary.modified.sort();
        summary.deleted.sort();
        Ok(summary)
    }
}

fn last_synced_sha(source_root: &Path) -> Option<String> {
    fs::read_to_string(source_root.join(".oak_state")).ok()
}

fn normalize_status_path(config: &Config, path: &Path) -> Option<PathBuf> {
    match (&config.strategy, &config.subtree) {
        (SyncStrategy::Full, _) => Some(path.to_path_buf()),
        (SyncStrategy::Subtree, Some(subtree)) => {
            path.strip_prefix(subtree).ok().map(Path::to_path_buf)
        }
        (SyncStrategy::Subtree, None) => None,
    }
}
