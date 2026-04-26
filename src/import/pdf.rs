//! PDF parser placeholder. Per project scope we register the source file as a
//! pdf_document record without text extraction, and emit a warning.

use std::path::Path;

use crate::db;
use crate::errors::Result;
use crate::models::{warning_type, ParseStatus, Record, RecordType, Severity};

use super::ImportContext;

pub const PARSER_NAME: &str = "pdf-placeholder";

pub fn parse_file(
    ctx: &mut ImportContext,
    source_file_id: i64,
    path: &Path,
) -> Result<(String, ParseStatus)> {
    let title = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("document.pdf")
        .to_string();

    // Use filesystem mtime as a low-confidence timestamp.
    let modified = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .map(|t| {
            let dt: chrono::DateTime<chrono::Utc> = t.into();
            dt.format("%Y-%m-%dT%H:%M:%S").to_string()
        });

    let rec = Record {
        id: 0,
        source_file_id,
        record_type: RecordType::PdfDocument.as_str().to_string(),
        timestamp: modified.clone(),
        timestamp_source: modified.as_ref().map(|_| "filesystem_modified_at".to_string()),
        timestamp_confidence: modified.as_ref().map(|_| 0.3).or(Some(0.0)),
        actor: None,
        recipient: None,
        title: Some(title),
        body: None,
        source_locator: Some("pdf:0".to_string()),
        metadata_json: Some(
            serde_json::json!({"text_extraction": "not_available_in_this_build"}).to_string(),
        ),
    };
    let rid = db::insert_record(ctx.conn, &rec)?;
    ctx.summary.records_created += 1;

    db::insert_warning(
        ctx.conn,
        Some(source_file_id),
        Some(rid),
        warning_type::PDF_TEXT_NOT_EXTRACTED,
        Severity::Medium.as_str(),
        "PDF imported, but no text layer was extracted by this version",
        None,
    )?;
    ctx.summary.warnings_created += 1;

    if modified.is_none() {
        db::insert_warning(
            ctx.conn,
            Some(source_file_id),
            Some(rid),
            warning_type::TIMESTAMP_MISSING,
            Severity::Medium.as_str(),
            "PDF has no filesystem mtime available",
            None,
        )?;
        ctx.summary.warnings_created += 1;
    } else {
        db::insert_warning(
            ctx.conn,
            Some(source_file_id),
            Some(rid),
            warning_type::TIMESTAMP_LOW_CONFIDENCE,
            Severity::Low.as_str(),
            "PDF timestamp derived from filesystem mtime, not embedded metadata",
            None,
        )?;
        ctx.summary.warnings_created += 1;
    }

    Ok((PARSER_NAME.to_string(), ParseStatus::Partial))
}
