use rusqlite::Connection;

use crate::archive::Archive;
use crate::db;
use crate::errors::{AppError, Result};
use crate::models::Record;

#[derive(Debug, Clone)]
pub struct TimelineItem {
    pub record: Record,
    pub source_path: String,
    pub sha256: String,
    pub warning_count: i64,
}

pub fn cmd_timeline(
    archive: &Archive,
    from: Option<&str>,
    to: Option<&str>,
    limit: usize,
) -> Result<()> {
    let conn = db::open(archive)?;
    let from_norm = from.map(normalize_date_lower).transpose()?;
    let to_norm = to.map(normalize_date_upper).transpose()?;
    let items = collect_timeline(&conn, from_norm.as_deref(), to_norm.as_deref(), limit)?;

    if items.is_empty() {
        println!("(no records in range)");
        return Ok(());
    }
    for item in &items {
        print_timeline_item(item);
        println!();
    }
    println!("({} item{})", items.len(), if items.len() == 1 { "" } else { "s" });
    Ok(())
}

pub fn collect_timeline(
    conn: &Connection,
    from: Option<&str>,
    to: Option<&str>,
    limit: usize,
) -> Result<Vec<TimelineItem>> {
    let records = db::list_records(conn, from, to)?;
    let mut out = Vec::with_capacity(records.len().min(limit));
    for r in records.into_iter().take(limit) {
        let sf = db::get_source_file(conn, r.source_file_id)?;
        let (path, hash) = match sf {
            Some(s) => (s.original_path, s.sha256),
            None => ("(unknown source file)".into(), String::new()),
        };
        let wc = db::count_warnings_for_record(conn, r.id)?;
        out.push(TimelineItem {
            record: r,
            source_path: path,
            sha256: hash,
            warning_count: wc,
        });
    }
    Ok(out)
}

fn print_timeline_item(item: &TimelineItem) {
    let ts = item.record.timestamp.as_deref().unwrap_or("(no-timestamp)");
    let conf = item.record.timestamp_confidence.unwrap_or(0.0);
    let conf_label = confidence_label(conf);
    let src = item.record.timestamp_source.as_deref().unwrap_or("-");
    println!(
        "{ts} | {kind} | {conf_label} (conf={conf:.2}, source={src})",
        kind = item.record.record_type
    );
    if let Some(actor) = &item.record.actor {
        println!("  Actor : {actor}");
    }
    if let Some(title) = &item.record.title {
        println!("  Title : {title}");
    }
    println!("  Source: {}", item.source_path);
    if !item.sha256.is_empty() {
        println!("  SHA256: {}", item.sha256);
    }
    if let Some(loc) = &item.record.source_locator {
        println!("  Where : {loc}");
    }
    if let Some(body) = &item.record.body {
        let snippet: String = body.chars().take(180).collect();
        let suffix = if body.chars().count() > 180 { "…" } else { "" };
        println!("  Text  : {snippet}{suffix}");
    }
    if item.warning_count > 0 {
        println!("  Warnings: {} on this record", item.warning_count);
    }
}

pub fn confidence_label(c: f64) -> &'static str {
    if c >= 0.75 {
        "high"
    } else if c >= 0.4 {
        "medium"
    } else if c > 0.0 {
        "low"
    } else {
        "none"
    }
}

/// Accept YYYY-MM-DD and convert to lower-bound `YYYY-MM-DDT00:00:00`.
pub fn normalize_date_lower(s: &str) -> Result<String> {
    parse_date(s)?;
    Ok(format!("{s}T00:00:00"))
}

/// Accept YYYY-MM-DD and convert to upper-bound `YYYY-MM-DDT23:59:59`.
pub fn normalize_date_upper(s: &str) -> Result<String> {
    parse_date(s)?;
    Ok(format!("{s}T23:59:59"))
}

fn parse_date(s: &str) -> Result<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map_err(|_| AppError::InvalidDate(s.to_string()))
}
