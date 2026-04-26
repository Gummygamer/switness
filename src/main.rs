use clap::Parser;
use std::process::ExitCode;

use source_witness::archive::Archive;
use source_witness::cli::{Cli, Command};
use source_witness::errors::Result;
use source_witness::{db, export, import, search, timeline, warnings};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Init { archive_dir } => {
            let archive = Archive::new(&archive_dir);
            let manifest = archive.init()?;
            // Initialize DB schema in the new archive.
            let _conn = db::open_for_init(&archive.db_path())?;
            println!(
                "Initialized SourceWitness archive at {} (schema v{})",
                archive_dir.display(),
                manifest.schema_version
            );
        }
        Command::Import {
            input_folder,
            archive,
            copy_originals,
        } => {
            let archive = Archive::new(&archive);
            let summary = import::run_import(&archive, &input_folder, copy_originals)?;
            println!("{}", summary.format());
        }
        Command::Search {
            query,
            archive,
            limit,
        } => {
            let archive = Archive::new(&archive);
            search::cmd_search(&archive, &query, limit)?;
        }
        Command::Timeline {
            archive,
            from,
            to,
            limit,
        } => {
            let archive = Archive::new(&archive);
            timeline::cmd_timeline(&archive, from.as_deref(), to.as_deref(), limit)?;
        }
        Command::Warnings {
            archive,
            severity,
            kind,
        } => {
            let archive = Archive::new(&archive);
            warnings::cmd_warnings(&archive, severity.as_deref(), kind.as_deref())?;
        }
        Command::Export {
            archive,
            out,
            from,
            to,
            no_originals,
        } => {
            let archive = Archive::new(&archive);
            export::cmd_export(
                &archive,
                &out,
                from.as_deref(),
                to.as_deref(),
                !no_originals,
            )?;
        }
        Command::Stats { archive } => {
            let archive = Archive::new(&archive);
            let conn = db::open(&archive)?;
            let s = db::stats(&conn)?;
            println!("{}", format_stats(&s));
        }
    }
    Ok(())
}

fn format_stats(s: &db::Stats) -> String {
    let mut out = String::new();
    out.push_str(&format!("source_files     : {}\n", s.source_files));
    out.push_str(&format!("total_bytes      : {}\n", s.total_bytes));
    out.push_str(&format!("records          : {}\n", s.records));
    if !s.records_by_type.is_empty() {
        out.push_str("records_by_type  :\n");
        for (k, v) in &s.records_by_type {
            out.push_str(&format!("  {:<22} {}\n", k, v));
        }
    }
    out.push_str(&format!("warnings         : {}\n", s.warnings));
    if !s.warnings_by_severity.is_empty() {
        out.push_str("warnings_by_sev  :\n");
        for (k, v) in &s.warnings_by_severity {
            out.push_str(&format!("  {:<22} {}\n", k, v));
        }
    }
    out.push_str(&format!("duplicate_hashes : {}\n", s.duplicate_hashes));
    out.push_str(&format!("import_runs      : {}", s.import_runs));
    out
}
