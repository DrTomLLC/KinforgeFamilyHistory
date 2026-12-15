use anyhow::Result;
use clap::{Parser, Subcommand};
use kinforge_app::Application;
use kinforge_config::Config;
use std::path::PathBuf;

mod commands;
mod tui;
use commands::{
    backup::BackupCommands, citation::CitationCommands, config::ConfigCommands,
    event::EventCommands, export::ExportCommands, import::ImportCommands, media::MediaCommands,
    person::PersonCommands, place::PlaceCommands, plugin::PluginCommands,
    relationship::RelationshipCommands, report::ReportCommands, search::SearchCommands,
    source::SourceCommands, sync::SyncCommands, task::TaskCommands,
};

#[derive(Parser)]
#[command(
    name = "kinforge",
    version,
    about = "Kinforge Family History — research-grade, local-first genealogy software",
    long_about = concat!(
        "Kinforge Family History\n\n",
        "A local-first genealogy program with no cloud dependency, no telemetry, and\n",
        "full source-based citation support. All data is stored in a local SQLite file.\n\n",
        "Quick start:\n",
        "  kinforge person add --given John --surname Smith --sex male\n",
        "  kinforge report stats\n",
    )
)]
struct Cli {
    /// Override the database file path
    #[arg(long, global = true, env = "KINFORGE_DB")]
    db: Option<PathBuf>,

    /// Override the config file path
    #[arg(long, global = true, env = "KINFORGE_CONFIG")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Manage people
    #[command(subcommand)]
    Person(PersonCommands),

    /// Manage events
    #[command(subcommand)]
    Event(EventCommands),

    /// Manage relationships between people
    #[command(subcommand)]
    Relationship(RelationshipCommands),

    /// Manage places
    #[command(subcommand)]
    Place(PlaceCommands),

    /// Manage sources (books, records, etc.)
    #[command(subcommand)]
    Source(SourceCommands),

    /// Manage independent source-backed evidence claims
    #[command(subcommand)]
    Claim(commands::claim::ClaimCommands),

    /// Manage citations (links between events and sources)
    #[command(subcommand)]
    Citation(CitationCommands),

    /// Generate reports
    #[command(subcommand)]
    Report(ReportCommands),

    /// Export data to other formats
    #[command(subcommand)]
    Export(ExportCommands),

    /// Import data from other formats
    #[command(subcommand)]
    Import(ImportCommands),

    /// Search the database
    #[command(subcommand)]
    Search(SearchCommands),

    /// Manage media attachments (photos, documents, audio, video)
    #[command(subcommand)]
    Media(MediaCommands),

    /// Manage configuration (show, init, set)
    #[command(subcommand)]
    Config(ConfigCommands),

    /// Interactive TUI browser (People, Tasks, Stats)
    Tui,

    /// Manage research tasks
    #[command(subcommand)]
    Task(TaskCommands),

    /// Show upcoming birthdays and anniversaries
    Reminders {
        /// Days ahead to look (default: 30)
        #[arg(long, default_value = "30")]
        days: u32,
    },

    /// Run data integrity checks and report issues
    Check,

    /// Manage database backups
    #[command(subcommand)]
    Backup(BackupCommands),

    /// List and manage Kinforge plugins
    #[command(subcommand)]
    Plugin(PluginCommands),

    /// Sync data to/from a shared directory (push, pull, status)
    #[command(subcommand)]
    Sync(SyncCommands),
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Restoration must remain available even if the live configuration is damaged.
    if let Commands::Backup(BackupCommands::Restore { backup, output }) = &cli.command {
        return commands::backup::restore(backup, output);
    }
    // Build config
    let mut config = if let Some(ref cfg_path) = cli.config {
        if matches!(&cli.command, Commands::Config(ConfigCommands::Init))
            && !cfg_path.try_exists()?
        {
            Config::default()
        } else {
            Config::load(cfg_path)?
        }
    } else {
        Config::load_user()?
    };

    // CLI --db flag overrides config
    if let Some(db_path) = cli.db {
        config.database_path = db_path;
    }

    // Handle the Config meta-command before opening DB (does not require DB access)
    if let Commands::Config(cmd) = cli.command {
        return commands::config::handle(cmd, &config, cli.config.as_deref());
    }

    // A transfer preview or text export is not permission to initialize,
    // migrate, or back up a library. Require an existing current-schema database.
    let app = if matches!(
        &cli.command,
        Commands::Sync(SyncCommands::Preview { .. })
            | Commands::Export(
                ExportCommands::Csv { .. }
                    | ExportCommands::EventsCsv { .. }
                    | ExportCommands::SourcesCsv { .. }
                    | ExportCommands::Markdown { .. }
            )
    ) {
        Application::open_existing_read_only(config)?
    } else {
        Application::open(config)?
    };

    match cli.command {
        Commands::Person(cmd) => commands::person::handle(cmd, &app)?,
        Commands::Event(cmd) => commands::event::handle(cmd, &app)?,
        Commands::Relationship(cmd) => commands::relationship::handle(cmd, &app)?,
        Commands::Place(cmd) => commands::place::handle(cmd, &app)?,
        Commands::Source(cmd) => commands::source::handle(cmd, &app)?,
        Commands::Citation(cmd) => commands::citation::handle(cmd, &app)?,
        Commands::Claim(cmd) => commands::claim::handle(cmd, &app)?,
        Commands::Report(cmd) => commands::report::handle(cmd, &app)?,
        Commands::Export(cmd) => commands::export::handle(cmd, &app)?,
        Commands::Import(cmd) => commands::import::handle(cmd, &app)?,
        Commands::Search(cmd) => commands::search::handle(cmd, &app)?,
        Commands::Media(cmd) => commands::media::handle(cmd, &app)?,
        Commands::Tui => tui::handle(&app)?,
        Commands::Task(cmd) => commands::task::handle(cmd, &app)?,
        Commands::Reminders { days } => commands::reminders::handle(days, &app)?,
        Commands::Check => commands::check::handle(&app)?,
        Commands::Backup(cmd) => commands::backup::handle(cmd, &app)?,
        Commands::Plugin(cmd) => commands::plugin::handle(cmd)?,
        Commands::Sync(cmd) => commands::sync::handle(cmd, &app)?,
        Commands::Config(_) => unreachable!(),
    }

    Ok(())
}
