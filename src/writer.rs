//! Target repository writing logic.

use std::fs;
use std::path::Path;

use git2::{
    Cred, IndexAddOption, ObjectType, Oid, PushOptions, RemoteCallbacks, Repository, Signature,
};

use crate::error::OakError;
use crate::preparer::PreparedWorkspace;
use crate::rules::RuleEngine;
use crate::types::{Config, SyncStrategy};

/// Writes prepared content to the configured target repository.
#[derive(Debug, Default)]
pub struct TargetWriter;

impl TargetWriter {
    /// Commits and pushes the prepared workspace to the target remote.
    pub fn write(prepared: &PreparedWorkspace, config: &Config) -> Result<String, OakError> {
        if config.preserve_history {
            return write_preserving_history(prepared.temp_dir.path(), config);
        }

        write_single_commit(prepared.temp_dir.path(), config)
    }
}

fn write_single_commit(staging_path: &Path, config: &Config) -> Result<String, OakError> {
    let repository = Repository::init(staging_path)?;
    add_or_replace_remote(&repository, "origin", &config.target)?;
    let source_sha = source_head_sha(config)?;
    let commit_message = format!("chore: sync from private repo [{source_sha}]");
    let commit_oid = commit_worktree(
        &repository,
        &commit_message,
        oak_signature()?,
        oak_signature()?,
    )?;
    create_or_update_branch(&repository, &config.branch, commit_oid)?;
    push_branch(&repository, &config.target, &config.branch, true)?;
    Ok(commit_oid.to_string())
}

fn write_preserving_history(staging_path: &Path, config: &Config) -> Result<String, OakError> {
    let history_repo_path = staging_path.join(".oak-history.git");
    if history_repo_path.exists() {
        fs::remove_dir_all(&history_repo_path)?;
    }
    let repository = Repository::init_bare(&history_repo_path)?;
    add_or_replace_remote(&repository, "origin", &config.target)?;

    let source_repository = Repository::open(&config.source)?;
    let rule_engine = RuleEngine::new(&config.exclude)?;
    let commit_ids = source_commit_ids(&source_repository)?;
    let mut last_commit = None;
    let mut last_tree = None;
    let branch_ref = "refs/heads/oak-sync";

    for commit_id in commit_ids {
        let commit = source_repository.find_commit(commit_id)?;
        if commit.parent_count() > 1 {
            return Err(OakError::Git(git2::Error::from_str(
                "merge commits are not supported when preserve_history = true",
            )));
        }
        let tree_oid = build_filtered_tree(
            &source_repository,
            &repository,
            commit.id(),
            config,
            &rule_engine,
        )?;
        if last_tree == Some(tree_oid) {
            continue;
        }

        let parents = parent_commits(&repository, last_commit)?;
        let message = commit.message().unwrap_or("filtered sync commit");
        let parent_refs = parents.iter().collect::<Vec<_>>();
        let signature = oak_signature()?;
        let tree = repository.find_tree(tree_oid)?;
        let new_commit = repository.commit(
            Some(branch_ref),
            &signature,
            &signature,
            message,
            &tree,
            &parent_refs,
        )?;
        last_commit = Some(new_commit);
        last_tree = Some(tree_oid);
    }

    let final_commit = if let Some(commit_id) = last_commit {
        commit_id
    } else {
        let tree_oid = empty_tree(&repository)?;
        let signature = oak_signature()?;
        let head_commit = source_repository.head()?.peel_to_commit()?;
        repository.commit(
            Some(branch_ref),
            &signature,
            &signature,
            head_commit.message().unwrap_or("filtered sync commit"),
            &repository.find_tree(tree_oid)?,
            &[],
        )?
    };

    create_or_update_branch(&repository, &config.branch, final_commit)?;
    push_branch(&repository, &config.target, &config.branch, true)?;
    Ok(final_commit.to_string())
}

fn source_commit_ids(repository: &Repository) -> Result<Vec<Oid>, OakError> {
    let mut walk = repository.revwalk()?;
    walk.push_head()?;
    walk.set_sorting(git2::Sort::TOPOLOGICAL | git2::Sort::REVERSE)?;
    let mut commits = Vec::new();
    for oid in walk {
        commits.push(oid?);
    }
    Ok(commits)
}

fn build_filtered_tree(
    source_repository: &Repository,
    target_repository: &Repository,
    commit_id: Oid,
    config: &Config,
    rule_engine: &RuleEngine,
) -> Result<Oid, OakError> {
    let commit = source_repository.find_commit(commit_id)?;
    let root_tree = commit.tree()?;
    let subtree_root = match (&config.strategy, &config.subtree) {
        (SyncStrategy::Full, _) => Some(root_tree),
        (SyncStrategy::Subtree, Some(subtree)) => match root_tree.get_path(subtree) {
            Ok(entry) if entry.kind() == Some(ObjectType::Tree) => {
                Some(entry.to_object(source_repository)?.peel_to_tree()?)
            }
            _ => None,
        },
        (SyncStrategy::Subtree, None) => {
            return Err(OakError::Config(
                "`sync.subtree` is required when `sync.strategy = \"subtree\"`".to_string(),
            ));
        }
    };

    let Some(tree) = subtree_root else {
        return empty_tree(target_repository);
    };

    build_tree_recursive(
        source_repository,
        target_repository,
        &tree,
        Path::new(""),
        rule_engine,
    )?
    .map_or_else(|| empty_tree(target_repository), Ok)
}

fn build_tree_recursive(
    source_repository: &Repository,
    target_repository: &Repository,
    tree: &git2::Tree<'_>,
    relative_prefix: &Path,
    rule_engine: &RuleEngine,
) -> Result<Option<Oid>, OakError> {
    let mut builder = target_repository.treebuilder(None)?;
    let mut has_entries = false;

    for entry in tree {
        let Some(name) = entry.name() else {
            continue;
        };
        let relative_path = relative_prefix.join(name);
        match entry.kind() {
            Some(ObjectType::Tree) => {
                let subtree = entry.to_object(source_repository)?.peel_to_tree()?;
                if let Some(tree_oid) = build_tree_recursive(
                    source_repository,
                    target_repository,
                    &subtree,
                    &relative_path,
                    rule_engine,
                )? {
                    builder.insert(name, tree_oid, entry.filemode())?;
                    has_entries = true;
                }
            }
            Some(ObjectType::Blob) => {
                if relative_path == Path::new(".oak_state") {
                    continue;
                }
                if rule_engine.check_path(&relative_path).is_some() {
                    continue;
                }
                let blob = entry.to_object(source_repository)?.peel_to_blob()?;
                let target_blob = target_repository.blob(blob.content())?;
                builder.insert(name, target_blob, entry.filemode())?;
                has_entries = true;
            }
            Some(ObjectType::Commit) => {
                return Err(OakError::Git(git2::Error::from_str(
                    "git submodules are not supported when preserve_history = true",
                )));
            }
            _ => {}
        }
    }

    if !has_entries {
        return Ok(None);
    }

    Ok(Some(builder.write()?))
}

fn empty_tree(repository: &Repository) -> Result<Oid, OakError> {
    let builder = repository.treebuilder(None)?;
    builder.write().map_err(Into::into)
}

fn write_index(repository: &Repository) -> Result<Oid, OakError> {
    let mut index = repository.index()?;
    index.clear()?;
    index.add_all(["*"], IndexAddOption::DEFAULT, None)?;
    index.write()?;
    index.write_tree().map_err(Into::into)
}

fn parent_commits(
    repository: &Repository,
    parent: Option<Oid>,
) -> Result<Vec<git2::Commit<'_>>, OakError> {
    match parent {
        Some(oid) => Ok(vec![repository.find_commit(oid)?]),
        None => Ok(Vec::new()),
    }
}

fn commit_worktree(
    repository: &Repository,
    message: &str,
    author: Signature<'_>,
    committer: Signature<'_>,
) -> Result<Oid, OakError> {
    let tree_oid = write_index(repository)?;
    let tree = repository.find_tree(tree_oid)?;
    repository
        .commit(Some("HEAD"), &author, &committer, message, &tree, &[])
        .map_err(Into::into)
}

fn add_or_replace_remote(repository: &Repository, name: &str, url: &str) -> Result<(), OakError> {
    if repository.find_remote(name).is_ok() {
        repository.remote_delete(name)?;
    }
    repository.remote(name, url)?;
    Ok(())
}

fn create_or_update_branch(
    repository: &Repository,
    branch: &str,
    target: Oid,
) -> Result<(), OakError> {
    repository.reference(
        &format!("refs/heads/{branch}"),
        target,
        true,
        "oak set branch",
    )?;
    Ok(())
}

fn push_branch(
    repository: &Repository,
    target: &str,
    branch: &str,
    force: bool,
) -> Result<(), OakError> {
    let mut remote = repository
        .find_remote("origin")
        .or_else(|_| repository.remote_anonymous(target))?;
    let mut push_options = PushOptions::new();
    push_options.remote_callbacks(remote_callbacks());
    let force_prefix = if force { "+" } else { "" };
    let source_ref = if repository.is_bare() {
        "refs/heads/oak-sync".to_string()
    } else {
        format!("refs/heads/{branch}")
    };
    let refspec = format!("{force_prefix}{source_ref}:refs/heads/{branch}");
    remote.push(&[refspec], Some(&mut push_options))?;
    Ok(())
}

fn remote_callbacks() -> RemoteCallbacks<'static> {
    let mut callbacks = RemoteCallbacks::new();
    callbacks.credentials(|url, username_from_url, allowed_types| {
        if allowed_types.contains(git2::CredentialType::SSH_KEY) {
            return Cred::ssh_key_from_agent(username_from_url.unwrap_or("git"));
        }
        if allowed_types.contains(git2::CredentialType::USER_PASS_PLAINTEXT) {
            return Cred::credential_helper(&git2::Config::open_default()?, url, username_from_url);
        }
        Cred::default()
    });
    callbacks
}

fn source_head_sha(config: &Config) -> Result<String, OakError> {
    let repository = Repository::open(&config.source)?;
    let commit = repository.head()?.peel_to_commit()?;
    Ok(commit.id().to_string())
}

fn oak_signature() -> Result<Signature<'static>, OakError> {
    Signature::now("oak", "oak@localhost").map_err(Into::into)
}
