//! Configuration loading and validation.

use std::fs;
use std::path::{Path, PathBuf};

use serde_derive::Deserialize;

use crate::error::OakError;
use crate::types::{Config, SyncStrategy};

#[derive(Debug, Deserialize)]
struct RawConfig {
    repo: RawRepo,
    sync: Option<RawSync>,
    rules: Option<RawRules>,
}

#[derive(Debug, Deserialize)]
struct RawRepo {
    source: Option<String>,
    target: String,
}

#[derive(Debug, Deserialize)]
struct RawSync {
    strategy: Option<SyncStrategy>,
    subtree: Option<String>,
    preserve_history: Option<bool>,
    branch: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawRules {
    exclude: Option<Vec<String>>,
}

impl Config {
    /// Loads, resolves, and validates an `oak.toml` configuration file.
    pub fn load(path: &Path) -> Result<Self, OakError> {
        let contents = fs::read_to_string(path)?;
        let raw: RawConfig = toml::from_str(&contents).map_err(|error| {
            OakError::Config(format!("failed to parse {}: {error}", path.display()))
        })?;

        let config_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let source = resolve_path(
            config_dir,
            resolve_env(raw.repo.source.unwrap_or_else(|| ".".to_string()))?,
        );
        if !source.is_dir() {
            return Err(OakError::Config(format!(
                "source path does not exist or is not a directory: {}",
                source.display()
            )));
        }

        let sync = raw.sync.unwrap_or(RawSync {
            strategy: Some(SyncStrategy::Full),
            subtree: None,
            preserve_history: Some(false),
            branch: Some("main".to_string()),
        });
        let strategy = sync.strategy.unwrap_or(SyncStrategy::Full);
        let subtree = sync
            .subtree
            .map(resolve_env)
            .transpose()?
            .map(PathBuf::from);
        if matches!(strategy, SyncStrategy::Subtree) && subtree.is_none() {
            return Err(OakError::Config(
                "`sync.subtree` is required when `sync.strategy = \"subtree\"`".to_string(),
            ));
        }
        if matches!(strategy, SyncStrategy::Subtree)
            && let Some(subtree_path) = &subtree
        {
            let absolute = source.join(subtree_path);
            if !absolute.is_dir() {
                return Err(OakError::Config(format!(
                    "subtree path does not exist or is not a directory: {}",
                    absolute.display()
                )));
            }
        }

        Ok(Self {
            source,
            target: resolve_env(raw.repo.target)?,
            strategy,
            subtree,
            preserve_history: sync.preserve_history.unwrap_or(false),
            branch: resolve_env(sync.branch.unwrap_or_else(|| "main".to_string()))?,
            exclude: raw
                .rules
                .and_then(|rules| rules.exclude)
                .unwrap_or_default()
                .into_iter()
                .map(resolve_env)
                .collect::<Result<Vec<_>, _>>()?,
        })
    }
}

fn resolve_env(value: String) -> Result<String, OakError> {
    if let Some(variable) = value.strip_prefix('$') {
        return std::env::var(variable).map_err(|_| OakError::MissingEnvVar(variable.to_string()));
    }

    Ok(value)
}

fn resolve_path(base: &Path, value: String) -> PathBuf {
    let candidate = PathBuf::from(value);
    if candidate.is_absolute() {
        return candidate;
    }

    base.join(candidate)
}
