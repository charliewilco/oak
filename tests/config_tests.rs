use std::fs;
use std::path::Path;

use oak::error::OakError;
use oak::types::{Config, SyncStrategy};
use tempfile::tempdir;

fn write_config(root: &Path, body: &str) {
    fs::write(root.join("oak.toml"), body).expect("write config");
}

#[test]
fn parses_valid_config() {
    let temp = tempdir().expect("tempdir");
    write_config(
        temp.path(),
        r#"
[repo]
source = "."
target = "git@example.com:mirror.git"

[sync]
strategy = "subtree"
subtree = "packages/core"
preserve_history = true
branch = "release"

[rules]
exclude = [".env*", "*.pem"]
"#,
    );
    fs::create_dir_all(temp.path().join("packages/core")).expect("create subtree");

    let config = Config::load(&temp.path().join("oak.toml")).expect("load config");

    assert_eq!(config.source, temp.path().to_path_buf());
    assert_eq!(config.target, "git@example.com:mirror.git");
    assert_eq!(config.strategy, SyncStrategy::Subtree);
    assert_eq!(config.subtree.as_deref(), Some(Path::new("packages/core")));
    assert!(config.preserve_history);
    assert_eq!(config.branch, "release");
    assert_eq!(config.exclude, vec![".env*", "*.pem"]);
}

#[test]
fn applies_default_values() {
    let temp = tempdir().expect("tempdir");
    write_config(
        temp.path(),
        r#"
[repo]
target = "git@example.com:mirror.git"
"#,
    );

    let config = Config::load(&temp.path().join("oak.toml")).expect("load config");

    assert_eq!(config.source, temp.path().to_path_buf());
    assert_eq!(config.strategy, SyncStrategy::Full);
    assert_eq!(config.subtree, None);
    assert!(!config.preserve_history);
    assert_eq!(config.branch, "main");
    assert!(config.exclude.is_empty());
}

#[test]
fn subtree_strategy_requires_subtree_path() {
    let temp = tempdir().expect("tempdir");
    write_config(
        temp.path(),
        r#"
[repo]
target = "git@example.com:mirror.git"

[sync]
strategy = "subtree"
"#,
    );

    let error = Config::load(&temp.path().join("oak.toml")).expect_err("expected config error");
    assert!(matches!(error, OakError::Config(message) if message.contains("sync.subtree")));
}

#[test]
fn resolves_environment_variables() {
    let temp = tempdir().expect("tempdir");
    let env_name = format!("OAK_TARGET_REMOTE_{}", std::process::id());
    unsafe {
        std::env::set_var(&env_name, "git@example.com:from-env.git");
    }
    write_config(
        temp.path(),
        &format!(
            r#"
[repo]
target = "${env_name}"
"#
        ),
    );

    let config = Config::load(&temp.path().join("oak.toml")).expect("load config");
    assert_eq!(config.target, "git@example.com:from-env.git");

    unsafe {
        std::env::remove_var(&env_name);
    }
}

#[test]
fn errors_on_missing_environment_variables() {
    let temp = tempdir().expect("tempdir");
    write_config(
        temp.path(),
        r#"
[repo]
target = "$OAK_TARGET_REMOTE_MISSING"
"#,
    );

    let error = Config::load(&temp.path().join("oak.toml")).expect_err("expected missing env var");
    assert!(matches!(error, OakError::MissingEnvVar(name) if name == "OAK_TARGET_REMOTE_MISSING"));
}
