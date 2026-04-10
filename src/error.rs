//! Typed application errors.

/// Domain-specific error type for `oak`.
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

impl OakError {
    /// Returns the CLI exit code associated with this error variant.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Config(_) | Self::MissingEnvVar(_) => 1,
            Self::RuleViolation { .. } => 2,
            Self::Git(_) | Self::Io(_) => 3,
        }
    }
}
