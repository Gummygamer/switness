use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "switness",
    version,
    about = "SourceWitness — local-first personal evidence archive"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Initialize an archive directory.
    Init {
        /// Archive directory to create (defaults to current directory)
        #[arg(default_value = ".")]
        archive_dir: PathBuf,
    },

    /// Import a folder of files into an existing archive.
    Import {
        /// Folder to import recursively.
        input_folder: PathBuf,
        /// Archive directory.
        #[arg(long)]
        archive: PathBuf,
        /// Copy original files into the archive's content store.
        #[arg(long)]
        copy_originals: bool,
    },

    /// Full-text search across imported records.
    Search {
        /// FTS5 query string. Quote multi-word queries.
        query: String,
        #[arg(long)]
        archive: PathBuf,
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },

    /// Print a chronological timeline.
    Timeline {
        #[arg(long)]
        archive: PathBuf,
        /// Inclusive lower bound, YYYY-MM-DD.
        #[arg(long)]
        from: Option<String>,
        /// Inclusive upper bound, YYYY-MM-DD.
        #[arg(long)]
        to: Option<String>,
        #[arg(long, default_value_t = 1000)]
        limit: usize,
    },

    /// List warnings collected during imports.
    Warnings {
        #[arg(long)]
        archive: PathBuf,
        /// Filter by severity (info, low, medium, high).
        #[arg(long)]
        severity: Option<String>,
        /// Filter by warning_type.
        #[arg(long)]
        kind: Option<String>,
    },

    /// Export a verifiable evidence bundle.
    Export {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
        /// Skip copying original files into the bundle.
        #[arg(long)]
        no_originals: bool,
    },

    /// Print archive statistics.
    Stats {
        #[arg(long)]
        archive: PathBuf,
    },
}
