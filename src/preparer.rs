//! Staging workspace preparation.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Context;
use tempfile::TempDir;
use walkdir::WalkDir;

use crate::error::OakError;
use crate::rules::RuleEngine;
use crate::types::{Config, RuleViolation, SyncResult, SyncStrategy};

/// Prepared staging workspace and dry-run metadata.
#[derive(Debug)]
pub struct PreparedWorkspace {
    pub temp_dir: TempDir,
    pub result: SyncResult,
    pub excluded: Vec<RuleViolation>,
    pub staged_paths: Vec<PathBuf>,
}

/// Builds the ephemeral staging directory used for dry runs and syncs.
#[derive(Debug, Default)]
pub struct WorkspacePreparer;

impl WorkspacePreparer {
    /// Collects, filters, and copies source files into a temporary staging directory.
    pub fn prepare(config: &Config, dry_run: bool) -> Result<PreparedWorkspace, OakError> {
        let temp_dir = tempfile::tempdir()?;
        let rule_engine = RuleEngine::new(&config.exclude)?;
        let candidate_paths = collect_candidate_paths(config)?;
        let (staged_paths, excluded) = rule_engine.filter(candidate_paths);

        for relative_path in &staged_paths {
            let source_path = source_file_path(config, relative_path);
            let target_path = temp_dir.path().join(relative_path);
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&source_path, &target_path).map_err(|error| {
                let context = format!(
                    "failed to copy {} to {}",
                    source_path.display(),
                    target_path.display()
                );
                OakError::Io(std::io::Error::new(error.kind(), context))
            })?;
        }

        Ok(PreparedWorkspace {
            result: SyncResult {
                strategy: config.strategy.clone(),
                files_staged: staged_paths.len(),
                files_excluded: excluded.len(),
                commit_sha: None,
                dry_run,
                target: config.target.clone(),
                timestamp: current_timestamp(),
            },
            temp_dir,
            excluded,
            staged_paths,
        })
    }
}

fn collect_candidate_paths(config: &Config) -> Result<Vec<PathBuf>, OakError> {
    let (root, prefix) = match (&config.strategy, &config.subtree) {
        (SyncStrategy::Full, _) => (config.source.clone(), None),
        (SyncStrategy::Subtree, Some(subtree)) => {
            (config.source.join(subtree), Some(subtree.clone()))
        }
        (SyncStrategy::Subtree, None) => {
            return Err(OakError::Config(
                "`sync.subtree` is required when `sync.strategy = \"subtree\"`".to_string(),
            ));
        }
    };

    let mut paths = Vec::new();
    for entry in WalkDir::new(&root) {
        let entry = entry.map_err(|error| {
            OakError::Io(std::io::Error::other(error.into_io_error().unwrap_or_else(
                || std::io::Error::other("failed to walk source tree"),
            )))
        })?;
        let path = entry.path();
        if entry.file_type().is_dir() {
            if path.file_name().is_some_and(|segment| segment == ".git") {
                continue;
            }
            continue;
        }
        if is_inside_git_dir(path) {
            continue;
        }

        let relative = if let Some(subtree) = &prefix {
            path.strip_prefix(config.source.join(subtree))
                .with_context(|| {
                    format!(
                        "failed to strip subtree prefix {} from {}",
                        subtree.display(),
                        path.display()
                    )
                })
        } else {
            path.strip_prefix(&config.source).with_context(|| {
                format!(
                    "failed to strip source prefix {} from {}",
                    config.source.display(),
                    path.display()
                )
            })
        }
        .map_err(|error| OakError::Config(error.to_string()))?;
        if relative == Path::new(".oak_state") {
            continue;
        }
        paths.push(relative.to_path_buf());
    }

    paths.sort();
    Ok(paths)
}

fn is_inside_git_dir(path: &Path) -> bool {
    path.components()
        .any(|component| component.as_os_str() == ".git")
}

fn source_file_path(config: &Config, relative_path: &Path) -> PathBuf {
    match (&config.strategy, &config.subtree) {
        (SyncStrategy::Full, _) => config.source.join(relative_path),
        (SyncStrategy::Subtree, Some(subtree)) => config.source.join(subtree).join(relative_path),
        (SyncStrategy::Subtree, None) => config.source.join(relative_path),
    }
}

pub(crate) fn current_timestamp() -> String {
    let Ok(now) =
        time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339)
    else {
        return "1970-01-01T00:00:00Z".to_string();
    };
    now
}
