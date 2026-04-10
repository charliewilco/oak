//! Path exclusion rule compilation and filtering.

use std::path::{Path, PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};

use crate::error::OakError;
use crate::types::RuleViolation;

#[derive(Debug)]
struct CompiledRule {
    original: String,
    set: GlobSet,
}

/// Compiled exclusion rule engine backed by `globset`.
#[derive(Debug, Default)]
pub struct RuleEngine {
    rules: Vec<CompiledRule>,
}

impl RuleEngine {
    /// Compiles user-supplied exclude patterns into a reusable rule engine.
    pub fn new(patterns: &[String]) -> Result<Self, OakError> {
        let mut rules = Vec::with_capacity(patterns.len());
        for pattern in patterns {
            let mut builder = GlobSetBuilder::new();
            for variant in expand_pattern(pattern) {
                let glob = Glob::new(&variant).map_err(|error| {
                    OakError::Config(format!("invalid exclude pattern `{pattern}`: {error}"))
                })?;
                builder.add(glob);
            }
            let set = builder.build().map_err(|error| {
                OakError::Config(format!("invalid exclude pattern `{pattern}`: {error}"))
            })?;
            rules.push(CompiledRule {
                original: pattern.clone(),
                set,
            });
        }

        Ok(Self { rules })
    }

    /// Filters candidate relative paths into staged paths and rule violations.
    pub fn filter(&self, paths: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<RuleViolation>) {
        let mut staged = Vec::new();
        let mut violations = Vec::new();

        for path in paths {
            if let Some(violation) = self.check_path(&path) {
                violations.push(violation);
            } else {
                staged.push(path);
            }
        }

        (staged, violations)
    }

    /// Returns the matching rule violation for a path, if any.
    pub fn check_path(&self, path: &Path) -> Option<RuleViolation> {
        let normalized = normalize_path(path);
        for rule in &self.rules {
            if rule.set.is_match(&normalized) {
                return Some(RuleViolation {
                    path: path.to_path_buf(),
                    matched_rule: rule.original.clone(),
                });
            }
        }

        None
    }
}

fn expand_pattern(pattern: &str) -> Vec<String> {
    if pattern.is_empty() {
        return vec![pattern.to_string()];
    }

    if let Some(prefix) = pattern.strip_suffix('/') {
        return vec![format!("{prefix}/**")];
    }

    if pattern.contains('/') {
        return vec![pattern.to_string()];
    }

    vec![pattern.to_string(), format!("**/{pattern}")]
}

fn normalize_path(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy().to_string())
        .collect::<Vec<_>>()
        .join("/")
}
