use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use oak::error::OakError;
use oak::preparer::WorkspacePreparer;
use oak::reporter::StatusReporter;
use oak::types::{Config, RuleViolation, SyncResult, SyncStrategy};
use oak::writer::TargetWriter;
use tracing::{error, info};
use tracing_subscriber::fmt::format::FmtSpan;

#[derive(Debug, Parser)]
#[command(name = "oak")]
#[command(about = "Sync a private repository to a public mirror")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    Init {
        #[arg(long)]
        force: bool,
    },
    Sync {
        #[arg(long)]
        dry_run: bool,
        #[arg(long, default_value = "oak.toml")]
        config: PathBuf,
    },
    Check {
        #[arg(long, default_value = "oak.toml")]
        config: PathBuf,
    },
    Status {
        #[arg(long, default_value = "oak.toml")]
        config: PathBuf,
    },
}

fn main() -> ExitCode {
    initialize_tracing();

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Some(oak_error) = error.downcast_ref::<OakError>() {
                error!(event = "oak_error", code = oak_error.exit_code(), error = %oak_error);
                eprintln!("{oak_error}");
                return ExitCode::from(oak_error.exit_code() as u8);
            }

            error!(event = "unexpected_error", error = %error);
            eprintln!("{error:#}");
            ExitCode::from(3)
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Init { force } => init_command(force),
        Commands::Sync { dry_run, config } => sync_command(&config, dry_run),
        Commands::Check { config } => check_command(&config),
        Commands::Status { config } => status_command(&config),
    }
}

fn initialize_tracing() {
    let subscriber = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_span_events(FmtSpan::NONE)
        .json()
        .with_current_span(false)
        .with_target(false)
        .finish();
    let _ = tracing::subscriber::set_global_default(subscriber);
}

fn init_command(force: bool) -> Result<()> {
    let path = Path::new("oak.toml");
    if path.exists() && !force {
        return Err(OakError::Config(
            "oak.toml already exists; use --force to overwrite".to_string(),
        )
        .into());
    }

    fs::write(path, template_config()).context("failed to write oak.toml")?;
    info!(event = "init_completed", path = %path.display());
    println!("Wrote {}", path.display());
    Ok(())
}

fn sync_command(config_path: &Path, dry_run: bool) -> Result<()> {
    let config = Config::load(config_path).context("failed to load configuration")?;
    let prepared = WorkspacePreparer::prepare(&config, dry_run)
        .context("failed to prepare staging workspace")?;

    if dry_run {
        print_dry_run(&config, &prepared.result, &prepared.excluded);
        info!(
            event = "dry_run_completed",
            strategy = %strategy_label(&config),
            files_staged = prepared.result.files_staged,
            files_excluded = prepared.result.files_excluded
        );
        return Ok(());
    }

    let commit_sha =
        TargetWriter::write(&prepared, &config).context("failed to write target repository")?;
    write_state_file(&config).context("failed to update .oak_state")?;
    info!(
        event = "sync_completed",
        strategy = %strategy_label(&config),
        files_staged = prepared.result.files_staged,
        files_excluded = prepared.result.files_excluded,
        commit_sha = %commit_sha
    );
    println!("Sync complete: {commit_sha}");
    Ok(())
}

fn check_command(config_path: &Path) -> Result<()> {
    let config = Config::load(config_path).context("failed to load configuration")?;
    let prepared = WorkspacePreparer::prepare(&config, true).context("failed to evaluate rules")?;

    if prepared.excluded.is_empty() {
        println!("No excluded files matched.");
        info!(
            event = "check_completed",
            strategy = %strategy_label(&config),
            files_staged = prepared.result.files_staged,
            files_excluded = prepared.result.files_excluded
        );
        return Ok(());
    }

    for violation in &prepared.excluded {
        println!(
            "{} (matched: {})",
            violation.path.display(),
            violation.matched_rule
        );
    }

    info!(
        event = "check_completed",
        strategy = %strategy_label(&config),
        files_staged = prepared.result.files_staged,
        files_excluded = prepared.result.files_excluded
    );
    Ok(())
}

fn status_command(config_path: &Path) -> Result<()> {
    let config = Config::load(config_path).context("failed to load configuration")?;
    let summary = StatusReporter::report(&config).context("failed to compute status")?;
    info!(
        event = "status_completed",
        strategy = %strategy_label(&config),
        files_staged = summary.added.len() + summary.modified.len(),
        files_excluded = summary.deleted.len()
    );
    print_status_summary(&summary);
    Ok(())
}

fn template_config() -> &'static str {
    r#"# oak configuration
# source defaults to the current directory.
[repo]
source = "."
target = "git@github.com:yourorg/public-repo.git"

# strategy defaults to "full".
# subtree is required only when strategy = "subtree".
# preserve_history defaults to false.
# branch defaults to "main".
[sync]
strategy = "full"
# subtree = "packages/core"
preserve_history = false
branch = "main"

# Exclusion rules use .gitignore-style globs.
[rules]
exclude = [
	".env*",
	"secrets/",
	"internal/",
	"*.pem",
	"*.key",
]
"#
}

fn print_dry_run(config: &Config, result: &SyncResult, excluded: &[RuleViolation]) {
    println!("[dry-run] Strategy:       {}", strategy_label(config));
    println!("[dry-run] Files staged:   {}", result.files_staged);
    println!("[dry-run] Files excluded: {}", result.files_excluded);
    println!("[dry-run] Excluded paths:");
    for violation in excluded {
        println!(
            "  - {:<26} (matched: {})",
            violation.path.display(),
            violation.matched_rule
        );
    }
    println!("[dry-run] Target:         {}", config.target);
    println!("[dry-run] Branch:         {}", config.branch);
    println!("[dry-run] No changes pushed.");
}

fn print_status_summary(summary: &oak::reporter::StatusSummary) {
    println!("Added: {}", summary.added.len());
    for path in &summary.added {
        println!("  + {}", path.display());
    }
    println!("Modified: {}", summary.modified.len());
    for path in &summary.modified {
        println!("  ~ {}", path.display());
    }
    println!("Deleted: {}", summary.deleted.len());
    for path in &summary.deleted {
        println!("  - {}", path.display());
    }
}

fn strategy_label(config: &Config) -> String {
    match (&config.strategy, &config.subtree) {
        (SyncStrategy::Full, _) => "full".to_string(),
        (SyncStrategy::Subtree, Some(subtree)) => format!("subtree ({})", subtree.display()),
        (SyncStrategy::Subtree, None) => "subtree".to_string(),
    }
}

fn write_state_file(config: &Config) -> Result<()> {
    let repository =
        git2::Repository::open(&config.source).context("failed to open source repository")?;
    let head_commit = repository
        .head()
        .context("failed to read source HEAD")?
        .peel_to_commit()
        .context("failed to peel source HEAD")?;
    fs::write(
        config.source.join(".oak_state"),
        format!("{}\n", head_commit.id()),
    )
    .context("failed to persist .oak_state")?;
    Ok(())
}
