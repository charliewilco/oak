use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use git2::{Repository, Signature};
use oak::preparer::WorkspacePreparer;
use oak::types::Config;
use oak::writer::TargetWriter;
use tempfile::tempdir;

fn write_file(root: &Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent directories");
    }
    fs::write(path, contents).expect("write file");
}

fn init_source_repo(root: &Path) -> Repository {
    let repository = Repository::init(root).expect("init source repo");
    write_file(root, "README.md", "hello");
    commit_all(&repository, "initial");
    repository
}

fn write_config(root: &Path, body: &str) {
    fs::write(root.join("oak.toml"), body).expect("write config");
}

fn commit_all(repository: &Repository, message: &str) {
    let signature = Signature::now("Oak Tests", "oak-tests@example.com").expect("signature");
    let mut index = repository.index().expect("index");
    index
        .add_all(["*"], git2::IndexAddOption::DEFAULT, None)
        .expect("add all");
    index.write().expect("write index");
    let tree_id = index.write_tree().expect("write tree");
    let tree = repository.find_tree(tree_id).expect("find tree");
    let parent = repository
        .head()
        .ok()
        .and_then(|head| head.peel_to_commit().ok());
    let parents = parent.iter().collect::<Vec<_>>();
    repository
        .commit(
            Some("HEAD"),
            &signature,
            &signature,
            message,
            &tree,
            &parents,
        )
        .expect("commit");
}

fn branch_messages(repository: &Repository, branch: &str) -> Vec<String> {
    let branch_ref = repository
        .find_reference(&format!("refs/heads/{branch}"))
        .expect("find branch");
    let mut commit = branch_ref.peel_to_commit().expect("peel to commit");
    let mut messages = Vec::new();
    loop {
        messages.push(commit.message().unwrap_or_default().to_string());
        if commit.parent_count() == 0 {
            break;
        }
        commit = commit.parent(0).expect("parent");
    }
    messages
}

fn head_commit_id(repository: &Repository) -> String {
    repository
        .head()
        .expect("head")
        .peel_to_commit()
        .expect("head commit")
        .id()
        .to_string()
}

#[test]
fn dry_run_does_not_push_or_commit() {
    let source = tempdir().expect("source dir");
    let target = tempdir().expect("target dir");
    init_source_repo(source.path());
    Repository::init_bare(target.path()).expect("init bare target");

    write_file(source.path(), ".env.production", "secret");
    write_file(source.path(), "src/lib.rs", "pub fn visible() {}");
    write_config(
        source.path(),
        &format!(
            r#"
[repo]
source = "."
target = "{}"

[sync]
strategy = "full"
branch = "main"

[rules]
exclude = [".env*"]
"#,
            target.path().display()
        ),
    );

    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .current_dir(source.path())
        .args(["sync", "--dry-run"])
        .output()
        .expect("run oak sync --dry-run");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let expected = format!(
        "[dry-run] Strategy:       full\n[dry-run] Files staged:   3\n[dry-run] Files excluded: 1\n[dry-run] Excluded paths:\n  - .env.production            (matched: .env*)\n[dry-run] Target:         {}\n[dry-run] Branch:         main\n[dry-run] No changes pushed.\n",
        target.path().display()
    );
    assert_eq!(stdout, expected);

    let target_repo = Repository::open_bare(target.path()).expect("open bare target");
    assert!(target_repo.find_reference("refs/heads/main").is_err());
    assert!(!source.path().join(".oak_state").exists());
}

#[test]
fn staged_file_count_matches_source_minus_excluded() {
    let source = tempdir().expect("source dir");
    init_source_repo(source.path());
    write_file(source.path(), "src/lib.rs", "pub fn visible() {}");
    write_file(source.path(), "secrets/token.txt", "secret");
    write_config(
        source.path(),
        r#"
[repo]
source = "."
target = "unused"

[sync]
strategy = "full"

[rules]
exclude = ["secrets/"]
"#,
    );

    let config = Config::load(&source.path().join("oak.toml")).expect("load config");
    let prepared = WorkspacePreparer::prepare(&config, true).expect("prepare workspace");

    assert_eq!(prepared.result.files_staged, 3);
    assert_eq!(prepared.result.files_excluded, 1);
}

#[test]
fn subtree_strategy_strips_prefix_from_staged_paths() {
    let source = tempdir().expect("source dir");
    init_source_repo(source.path());
    write_file(
        source.path(),
        "packages/core/src/lib.rs",
        "pub fn core() {}",
    );
    write_config(
        source.path(),
        r#"
[repo]
source = "."
target = "unused"

[sync]
strategy = "subtree"
subtree = "packages/core"
"#,
    );

    let config = Config::load(&source.path().join("oak.toml")).expect("load config");
    let prepared = WorkspacePreparer::prepare(&config, true).expect("prepare workspace");

    assert!(prepared.staged_paths.contains(&PathBuf::from("src/lib.rs")));
    assert!(prepared.temp_dir.path().join("src/lib.rs").exists());
    assert!(
        !prepared
            .temp_dir
            .path()
            .join("packages/core/src/lib.rs")
            .exists()
    );
}

#[test]
fn full_strategy_skips_git_contents() {
    let source = tempdir().expect("source dir");
    init_source_repo(source.path());
    write_file(source.path(), "src/lib.rs", "pub fn visible() {}");
    write_config(
        source.path(),
        r#"
[repo]
source = "."
target = "unused"

[sync]
strategy = "full"
"#,
    );

    let config = Config::load(&source.path().join("oak.toml")).expect("load config");
    let prepared = WorkspacePreparer::prepare(&config, true).expect("prepare workspace");

    assert!(
        prepared
            .staged_paths
            .iter()
            .all(|path| !path.starts_with(".git"))
    );
    assert!(!prepared.temp_dir.path().join(".git").exists());
}

#[test]
fn init_writes_a_loadable_config() {
    let workspace = tempdir().expect("workspace");
    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .current_dir(workspace.path())
        .arg("init")
        .output()
        .expect("run oak init");

    assert!(output.status.success());
    let config_path = workspace.path().join("oak.toml");
    assert!(config_path.exists());

    let contents = fs::read_to_string(&config_path).expect("read init config");
    assert!(contents.contains("[repo]"));
    assert!(contents.contains("target = "));
    let loaded = Config::load(&config_path).expect("load init config");
    assert_eq!(loaded.source, workspace.path().to_path_buf());
}

#[test]
fn init_force_overwrites_existing_config() {
    let workspace = tempdir().expect("workspace");
    fs::write(workspace.path().join("oak.toml"), "stale").expect("write stale config");

    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .current_dir(workspace.path())
        .args(["init", "--force"])
        .output()
        .expect("run oak init --force");

    assert!(output.status.success());
    let contents = fs::read_to_string(workspace.path().join("oak.toml")).expect("read config");
    assert!(contents.contains("[repo]"));
    assert!(!contents.contains("stale"));
}

#[test]
fn check_exits_zero_on_valid_config_without_rule_violations() {
    let source = tempdir().expect("source dir");
    init_source_repo(source.path());
    write_file(source.path(), "src/lib.rs", "pub fn visible() {}");
    write_config(
        source.path(),
        r#"
[repo]
source = "."
target = "unused"

[sync]
strategy = "full"

[rules]
exclude = ["secrets/"]
"#,
    );

    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .current_dir(source.path())
        .arg("check")
        .output()
        .expect("run oak check");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "No excluded files matched.\n"
    );
}

#[test]
fn check_exits_zero_and_reports_matching_exclusions() {
    let source = tempdir().expect("source dir");
    init_source_repo(source.path());
    write_file(source.path(), "secrets/token.txt", "secret");
    write_file(source.path(), "src/lib.rs", "pub fn visible() {}");
    write_config(
        source.path(),
        r#"
[repo]
source = "."
target = "unused"

[sync]
strategy = "full"

[rules]
exclude = ["secrets/"]
"#,
    );

    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .current_dir(source.path())
        .arg("check")
        .output()
        .expect("run oak check");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "secrets/token.txt (matched: secrets/)\n"
    );
}

#[test]
fn check_exits_one_on_malformed_config() {
    let source = tempdir().expect("source dir");
    init_source_repo(source.path());
    write_config(
        source.path(),
        r#"
[repo]
source = "."
target = "unused"

[sync]
strategy = "subtree"
"#,
    );

    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .current_dir(source.path())
        .arg("check")
        .output()
        .expect("run oak check");

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Configuration error"));
    assert!(stderr.contains("sync.subtree"));
}

#[test]
fn history_disabled_creates_a_single_deterministic_commit() {
    let source = tempdir().expect("source dir");
    let target = tempdir().expect("target dir");
    init_source_repo(source.path());
    Repository::init_bare(target.path()).expect("init target");

    write_file(source.path(), "src/lib.rs", "pub fn visible() {}");
    write_config(
        source.path(),
        &format!(
            r#"
[repo]
source = "."
target = "{}"

[sync]
strategy = "full"
preserve_history = false
branch = "main"
"#,
            target.path().display()
        ),
    );
    commit_all(
        &Repository::open(source.path()).expect("open source"),
        "syncable",
    );

    let config = Config::load(&source.path().join("oak.toml")).expect("load config");
    let prepared = WorkspacePreparer::prepare(&config, false).expect("prepare workspace");
    let commit_sha = TargetWriter::write(&prepared, &config).expect("write target");

    let source_repo = Repository::open(source.path()).expect("open source");
    let source_sha = head_commit_id(&source_repo);
    let target_repo = Repository::open_bare(target.path()).expect("open target");
    let messages = branch_messages(&target_repo, "main");
    let head = target_repo
        .find_reference("refs/heads/main")
        .expect("main branch")
        .peel_to_commit()
        .expect("head commit");

    assert_eq!(
        messages,
        vec![format!("chore: sync from private repo [{source_sha}]")]
    );
    assert_eq!(head.id().to_string(), commit_sha);
}

#[test]
fn preserve_history_replays_only_publishable_commits() {
    let source = tempdir().expect("source dir");
    let target = tempdir().expect("target dir");
    let repository = Repository::init(source.path()).expect("init source repo");
    Repository::init_bare(target.path()).expect("init target");

    write_file(source.path(), "README.md", "hello");
    write_config(
        source.path(),
        &format!(
            r#"
[repo]
source = "."
target = "{}"

[sync]
strategy = "full"
preserve_history = true
branch = "main"

[rules]
exclude = ["secrets/"]
"#,
            target.path().display()
        ),
    );
    commit_all(&repository, "initial public");

    write_file(source.path(), "secrets/token.txt", "secret");
    commit_all(&repository, "private secret");

    write_file(source.path(), "src/lib.rs", "pub fn visible() {}");
    commit_all(&repository, "public feature");

    let config = Config::load(&source.path().join("oak.toml")).expect("load config");
    let prepared = WorkspacePreparer::prepare(&config, false).expect("prepare workspace");
    let commit_sha = TargetWriter::write(&prepared, &config).expect("write target");
    assert!(!commit_sha.is_empty());

    let target_repo = Repository::open_bare(target.path()).expect("open target");
    let head = target_repo
        .find_reference("refs/heads/main")
        .expect("main branch")
        .peel_to_commit()
        .expect("head commit");
    let head_tree = head.tree().expect("head tree");

    assert!(head_tree.get_path(Path::new("README.md")).is_ok());
    assert!(head_tree.get_path(Path::new("oak.toml")).is_ok());
    assert!(head_tree.get_path(Path::new("src/lib.rs")).is_ok());
    assert!(head_tree.get_path(Path::new("secrets/token.txt")).is_err());
    assert_eq!(
        branch_messages(&target_repo, "main"),
        vec!["public feature".to_string(), "initial public".to_string()]
    );
}

#[test]
fn status_ignores_excluded_only_changes() {
    let source = tempdir().expect("source dir");
    let repository = Repository::init(source.path()).expect("init source");
    write_file(source.path(), "README.md", "hello");
    write_file(source.path(), "secrets/token.txt", "secret");
    write_config(
        source.path(),
        r#"
[repo]
source = "."
target = "unused"

[sync]
strategy = "full"

[rules]
exclude = ["secrets/"]
"#,
    );
    commit_all(&repository, "initial");
    let initial_sha = head_commit_id(&repository);
    fs::write(source.path().join(".oak_state"), format!("{initial_sha}\n")).expect("write state");

    write_file(source.path(), "secrets/token.txt", "rotated-secret");
    commit_all(&repository, "secret rotation");

    let output = Command::new(env!("CARGO_BIN_EXE_oak"))
        .current_dir(source.path())
        .arg("status")
        .output()
        .expect("run oak status");

    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Added: 0\nModified: 0\nDeleted: 0\n"
    );
}
