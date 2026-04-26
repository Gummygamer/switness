//! Image / video importer. Uses the filesystem mtime as a low-confidence
//! timestamp; embedded metadata extraction is out of scope for the MVP.

use std::path::Path;

use crate::db;
use crate::errors::Result;
use crate::models::{warning_type, ParseStatus, Record, RecordType, Severity};

use super::{FileKind, ImportContext};

pub const PARSER_NAME: &str = "media-fs-mtime";

pub fn parse_file(
    ctx: &mut ImportContext,
    source_file_id: i64,
    path: &Path,
    kind: FileKind,
) -> Result<(String, ParseStatus)> {
    let modified = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .map(|t| {
            let dt: chrono::DateTime<chrono::Utc> = t.into();
            dt.format("%Y-%m-%dT%H:%M:%S").to_string()
        });

    let title = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("media")
        .to_string();

    let record_type = match kind {
        FileKind::Image => RecordType::Image,
        FileKind::Video => RecordType::Video,
        _ => RecordType::GenericFile,
    };

    let rec = Record {
        id: 0,
        source_file_id,
        record_type: record_type.as_str().to_string(),
        timestamp: modified.clone(),
        timestamp_source: modified.as_ref().map(|_| "filesystem_modified_at".to_string()),
        timestamp_confidence: modified.as_ref().map(|_| 0.3).or(Some(0.0)),
        actor: None,
        recipient: None,
        title: Some(title),
        body: None,
        source_locator: Some("file:0".to_string()),
        metadata_json: None,
    };
    let rid = db::insert_record(ctx.conn, &rec)?;
    ctx.summary.records_created += 1;

    if modified.is_some() {
        db::insert_warning(
            ctx.conn,
            Some(source_file_id),
            Some(rid),
            warning_type::TIMESTAMP_LOW_CONFIDENCE,
            Severity::Low.as_str(),
            "media timestamp derived from filesystem mtime, not embedded metadata",
            None,
        )?;
    } else {
        db::insert_warning(
            ctx.conn,
            Some(source_file_id),
            Some(rid),
            warning_type::TIMESTAMP_MISSING,
            Severity::Medium.as_str(),
            "media file has no filesystem mtime available",
            None,
        )?;
    }
    ctx.summary.warnings_created += 1;

    Ok((PARSER_NAME.to_string(), ParseStatus::Partial))
}
