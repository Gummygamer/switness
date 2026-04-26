//! Minimal .mbox / .eml parser. Splits messages on `\nFrom ` boundaries and
//! uses mailparse to extract headers and a plain-text body.

use mailparse::{DispositionType, MailHeaderMap};
use std::path::Path;

use crate::db;
use crate::errors::Result;
use crate::models::{warning_type, ParseStatus, Record, RecordType, Severity};

use super::ImportContext;

pub const PARSER_NAME: &str = "mbox-minimal";

pub fn parse_file(
    ctx: &mut ImportContext,
    source_file_id: i64,
    path: &Path,
) -> Result<(String, ParseStatus)> {
    let raw = std::fs::read(path)?;
    let messages = split_mbox(&raw);
    if messages.is_empty() {
        db::insert_warning(
            ctx.conn,
            Some(source_file_id),
            None,
            warning_type::PARTIAL_PARSE,
            Severity::Medium.as_str(),
            "no messages could be split out of mbox/eml",
            None,
        )?;
        ctx.summary.warnings_created += 1;
        return Ok((PARSER_NAME.to_string(), ParseStatus::Partial));
    }

    let mut any_partial = false;

    for (idx, bytes) in messages.iter().enumerate() {
        match mailparse::parse_mail(bytes) {
            Ok(mail) => {
                let from = mail
                    .headers
                    .get_first_value("From")
                    .map(|s| s.trim().to_string());
                let to = mail
                    .headers
                    .get_first_value("To")
                    .map(|s| s.trim().to_string());
                let subject = mail
                    .headers
                    .get_first_value("Subject")
                    .map(|s| s.trim().to_string());
                let date_hdr = mail.headers.get_first_value("Date");
                let timestamp = date_hdr
                    .as_deref()
                    .and_then(|d| mailparse::dateparse(d).ok())
                    .and_then(|secs| chrono::DateTime::from_timestamp(secs, 0))
                    .map(|dt| dt.format("%Y-%m-%dT%H:%M:%S").to_string());

                let body = extract_text_body(&mail);
                let has_attachments = mail.subparts.iter().any(|p| {
                    matches!(
                        p.get_content_disposition().disposition,
                        DispositionType::Attachment
                    )
                });

                let mut metadata = serde_json::Map::new();
                metadata.insert("message_index".into(), serde_json::Value::from(idx as i64));
                if let Some(d) = &date_hdr {
                    metadata.insert(
                        "raw_date_header".into(),
                        serde_json::Value::String(d.clone()),
                    );
                }
                metadata.insert("has_attachments".into(), serde_json::Value::Bool(has_attachments));

                let timestamp_confidence = if timestamp.is_some() { Some(0.85) } else { Some(0.0) };
                let timestamp_source = if timestamp.is_some() {
                    Some("email_date_header".to_string())
                } else {
                    None
                };

                let rec = Record {
                    id: 0,
                    source_file_id,
                    record_type: RecordType::Email.as_str().to_string(),
                    timestamp: timestamp.clone(),
                    timestamp_source,
                    timestamp_confidence,
                    actor: from,
                    recipient: to,
                    title: subject,
                    body: Some(body),
                    source_locator: Some(format!("message:{idx}")),
                    metadata_json: Some(serde_json::Value::Object(metadata).to_string()),
                };
                let rid = db::insert_record(ctx.conn, &rec)?;
                ctx.summary.records_created += 1;

                if timestamp.is_none() {
                    db::insert_warning(
                        ctx.conn,
                        Some(source_file_id),
                        Some(rid),
                        warning_type::TIMESTAMP_MISSING,
                        Severity::Medium.as_str(),
                        "email has no parseable Date header",
                        None,
                    )?;
                    ctx.summary.warnings_created += 1;
                }
                if has_attachments {
                    db::insert_warning(
                        ctx.conn,
                        Some(source_file_id),
                        Some(rid),
                        warning_type::EMAIL_ATTACHMENT_NOT_EXTRACTED,
                        Severity::Low.as_str(),
                        "email has attachments but this parser does not extract them",
                        None,
                    )?;
                    ctx.summary.warnings_created += 1;
                }
            }
            Err(e) => {
                any_partial = true;
                db::insert_warning(
                    ctx.conn,
                    Some(source_file_id),
                    None,
                    warning_type::PARSER_FAILED,
                    Severity::Medium.as_str(),
                    &format!("failed to parse mbox message {idx}: {e}"),
                    None,
                )?;
                ctx.summary.warnings_created += 1;
            }
        }
    }
    let status = if any_partial { ParseStatus::Partial } else { ParseStatus::Ok };
    Ok((PARSER_NAME.to_string(), status))
}

fn split_mbox(raw: &[u8]) -> Vec<Vec<u8>> {
    // mbox messages are separated by lines starting with `From ` (a-la-mbox).
    // For .eml (single message) the file likely doesn't start with that; we
    // still treat the whole file as one message in that case.
    let mut messages: Vec<Vec<u8>> = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    let mut at_line_start = true;

    let mut i = 0usize;
    while i < raw.len() {
        if at_line_start && raw[i..].starts_with(b"From ") {
            if !current.is_empty() {
                messages.push(std::mem::take(&mut current));
            }
            // Skip the rest of the From line; it's mbox metadata, not RFC 822.
            while i < raw.len() && raw[i] != b'\n' {
                i += 1;
            }
            if i < raw.len() {
                i += 1;
            }
            at_line_start = true;
            continue;
        }
        current.push(raw[i]);
        at_line_start = raw[i] == b'\n';
        i += 1;
    }
    if !current.is_empty() {
        messages.push(current);
    }
    messages
        .into_iter()
        .filter(|m| !m.iter().all(u8::is_ascii_whitespace))
        .collect()
}

fn extract_text_body(mail: &mailparse::ParsedMail<'_>) -> String {
    if mail.subparts.is_empty() {
        return mail.get_body().unwrap_or_default();
    }
    for part in &mail.subparts {
        let ctype = part.ctype.mimetype.to_lowercase();
        if ctype == "text/plain" {
            if let Ok(body) = part.get_body() {
                return body;
            }
        }
    }
    for part in &mail.subparts {
        let ctype = part.ctype.mimetype.to_lowercase();
        if ctype.starts_with("text/") {
            if let Ok(body) = part.get_body() {
                return body;
            }
        }
    }
    mail.get_body().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_simple_mbox() {
        let raw = b"From foo@example.com Mon Jan 01 00:00:00 2026\nSubject: A\n\nbody-a\n\nFrom foo@example.com Mon Jan 01 00:00:00 2026\nSubject: B\n\nbody-b\n";
        let parts = split_mbox(raw);
        assert_eq!(parts.len(), 2);
    }

    #[test]
    fn handles_eml_single_message() {
        let raw = b"Subject: Hello\nFrom: a@b.c\nDate: Mon, 02 Feb 2026 14:31:00 +0000\n\nbody";
        let parts = split_mbox(raw);
        assert_eq!(parts.len(), 1);
        let mail = mailparse::parse_mail(&parts[0]).unwrap();
        assert_eq!(mail.headers.get_first_value("Subject").as_deref(), Some("Hello"));
    }
}
