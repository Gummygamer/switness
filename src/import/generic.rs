use std::path::Path;

use crate::db;
use crate::errors::Result;
use crate::models::{ParseStatus, Record, RecordType};

use super::ImportContext;

pub const PARSER_NAME_TEXT: &str = "text-document";
pub const PARSER_NAME_GENERIC: &str = "generic-file";

/// For .txt/.md/.log/.csv files we create a single text_document record with
/// the file's contents (truncated to keep FTS indexable).
pub fn parse_text_file(
    ctx: &mut ImportContext,
    source_file_id: i64,
    path: &Path,
) -> Result<(String, ParseStatus)> {
    let raw = std::fs::read(path)?;
    let body = String::from_utf8_lossy(&raw).into_owned();
    // Cap the indexed text to avoid bloating FTS unboundedly.
    let max_chars = 200_000;
    let body_capped: String = body.chars().take(max_chars).collect();
    let truncated = body.chars().count() > max_chars;

    let title = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("text")
        .to_string();

    let mut metadata = serde_json::Map::new();
    metadata.insert(
        "char_count".into(),
        serde_json::Value::from(body.chars().count() as i64),
    );
    metadata.insert("truncated_in_index".into(), serde_json::Value::Bool(truncated));

    let rec = Record {
        id: 0,
        source_file_id,
        record_type: RecordType::TextDocument.as_str().to_string(),
        timestamp: None,
        timestamp_source: None,
        timestamp_confidence: None,
        actor: None,
        recipient: None,
        title: Some(title),
        body: Some(body_capped),
        source_locator: Some("file:0".to_string()),
        metadata_json: Some(serde_json::Value::Object(metadata).to_string()),
    };
    db::insert_record(ctx.conn, &rec)?;
    ctx.summary.records_created += 1;
    Ok((PARSER_NAME_TEXT.to_string(), ParseStatus::Ok))
}

/// For unknown types we register the source_file but create no record.
pub fn parse_other_file(
    _ctx: &mut ImportContext,
    _source_file_id: i64,
    _path: &Path,
) -> Result<(String, ParseStatus)> {
    Ok((PARSER_NAME_GENERIC.to_string(), ParseStatus::Skipped))
}
