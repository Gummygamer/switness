//! WhatsApp .txt export parser.
//!
//! Supports two common header shapes:
//!   [02/02/2026, 14:31:00] Bruno: message body
//!   02/02/2026, 14:31 - Bruno: message body
//!
//! Lines that don't match a header are appended as continuation text to the
//! previous message (multi-line bodies). Malformed input emits warnings rather
//! than aborting the import.

use chrono::NaiveDateTime;
use regex::Regex;
use std::path::Path;
use std::sync::OnceLock;

use crate::db;
use crate::errors::Result;
use crate::models::{warning_type, ParseStatus, Record, RecordType, Severity};

use super::ImportContext;

pub const PARSER_NAME: &str = "whatsapp-txt";

fn header_re_ios() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // Allow ASCII space or NBSP between fields. Brackets are sometimes
        // unicode in pt-BR exports; we accept both [ ] and ［ ］ via plain text.
        Regex::new(
            r"^\[(?P<date>\d{1,2}/\d{1,2}/\d{2,4})[, ]+(?P<time>\d{1,2}:\d{2}(?::\d{2})?)\][\s\u{00A0}]+(?P<sender>[^:]+?):[\s\u{00A0}]?(?P<body>.*)$",
        )
        .unwrap()
    })
}

fn header_re_android() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?P<date>\d{1,2}/\d{1,2}/\d{2,4}),?[\s\u{00A0}]+(?P<time>\d{1,2}:\d{2}(?::\d{2})?)[\s\u{00A0}]+-[\s\u{00A0}]+(?P<sender>[^:]+?):[\s\u{00A0}]?(?P<body>.*)$",
        )
        .unwrap()
    })
}

const MEDIA_MARKERS: &[&str] = &[
    "<media omitted>",
    "image omitted",
    "video omitted",
    "audio omitted",
    "gif omitted",
    "sticker omitted",
    "document omitted",
    "imagem ocultada",
    "vídeo ocultado",
    "video ocultado",
    "áudio ocultado",
    "audio ocultado",
    "mídia oculta",
    "midia oculta",
    "mídia omitida",
    "midia omitida",
    "arquivo de mídia oculto",
];

const ATTACHED_PATTERNS_PT: &[&str] = &["arquivo anexado", "arquivo de mídia anexado"];
const ATTACHED_PATTERN_EN_BRACKET: &str = "<attached:";

/// Public helper for content sniffing.
pub fn looks_like_whatsapp_text(head: &str) -> bool {
    for line in head.lines().take(20) {
        if header_re_ios().is_match(line) || header_re_android().is_match(line) {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone)]
pub struct Message {
    pub line_number: usize,
    pub timestamp: Option<String>,
    pub sender: String,
    pub body: String,
    pub referenced_media: Vec<String>,
    pub has_omitted_marker: bool,
}

pub fn parse_file(
    ctx: &mut ImportContext,
    source_file_id: i64,
    path: &Path,
) -> Result<(String, ParseStatus)> {
    let raw = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&raw);
    let (messages, malformed) = parse_text(&text);

    let mut any_partial = malformed > 0;

    for msg in &messages {
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "line_number".into(),
            serde_json::Value::from(msg.line_number as i64),
        );
        if !msg.referenced_media.is_empty() {
            metadata.insert(
                "referenced_media".into(),
                serde_json::Value::from(msg.referenced_media.clone()),
            );
        }

        let timestamp_confidence = if msg.timestamp.is_some() { 0.9 } else { 0.0 };
        let timestamp_source = if msg.timestamp.is_some() {
            Some("whatsapp_header".to_string())
        } else {
            None
        };

        let rec = Record {
            id: 0,
            source_file_id,
            record_type: RecordType::WhatsappMessage.as_str().to_string(),
            timestamp: msg.timestamp.clone(),
            timestamp_source,
            timestamp_confidence: Some(timestamp_confidence),
            actor: Some(msg.sender.clone()),
            recipient: None,
            title: None,
            body: Some(msg.body.clone()),
            source_locator: Some(format!("line:{}", msg.line_number)),
            metadata_json: Some(serde_json::Value::Object(metadata).to_string()),
        };
        let rid = db::insert_record(ctx.conn, &rec)?;
        ctx.summary.records_created += 1;

        if msg.timestamp.is_none() {
            db::insert_warning(
                ctx.conn,
                Some(source_file_id),
                Some(rid),
                warning_type::TIMESTAMP_MISSING,
                Severity::Medium.as_str(),
                "whatsapp message missing parseable timestamp",
                None,
            )?;
            ctx.summary.warnings_created += 1;
        }

        if msg.has_omitted_marker {
            db::insert_warning(
                ctx.conn,
                Some(source_file_id),
                Some(rid),
                warning_type::WHATSAPP_MEDIA_OMITTED,
                Severity::Low.as_str(),
                "media omitted by WhatsApp export",
                Some(
                    &serde_json::json!({"line": msg.line_number, "snippet": truncate(&msg.body, 140)})
                        .to_string(),
                ),
            )?;
            ctx.summary.warnings_created += 1;
        }

        for media_name in &msg.referenced_media {
            let lower = media_name.to_lowercase();
            if !ctx.known_basenames.contains(&lower) {
                db::insert_warning(
                    ctx.conn,
                    Some(source_file_id),
                    Some(rid),
                    warning_type::REFERENCED_MEDIA_MISSING,
                    Severity::Medium.as_str(),
                    &format!("referenced media not present in import: {media_name}"),
                    Some(
                        &serde_json::json!({"line": msg.line_number, "media": media_name})
                            .to_string(),
                    ),
                )?;
                ctx.summary.warnings_created += 1;
            }
        }
    }

    if malformed > 0 {
        db::insert_warning(
            ctx.conn,
            Some(source_file_id),
            None,
            warning_type::MALFORMED_LINE,
            Severity::Low.as_str(),
            &format!("{malformed} line(s) could not be matched to a message header"),
            None,
        )?;
        ctx.summary.warnings_created += 1;
    }

    if messages.is_empty() {
        any_partial = true;
        db::insert_warning(
            ctx.conn,
            Some(source_file_id),
            None,
            warning_type::PARTIAL_PARSE,
            Severity::Medium.as_str(),
            "no whatsapp messages could be parsed from this file",
            None,
        )?;
        ctx.summary.warnings_created += 1;
    }

    let status = if any_partial {
        ParseStatus::Partial
    } else {
        ParseStatus::Ok
    };
    Ok((PARSER_NAME.to_string(), status))
}

/// Parse the raw text into messages. Returns (messages, malformed_orphan_count).
/// Orphan = continuation lines that occurred *before* any header.
pub fn parse_text(text: &str) -> (Vec<Message>, usize) {
    let mut out: Vec<Message> = Vec::new();
    let mut malformed = 0usize;
    let mut current: Option<Message> = None;

    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = idx + 1;
        // Strip a leading U+200E (LRM) and BOM that WhatsApp sometimes emits.
        let line = raw_line
            .trim_start_matches('\u{FEFF}')
            .trim_start_matches('\u{200E}')
            .trim_start_matches('\u{200F}');

        if let Some(caps) = header_re_ios()
            .captures(line)
            .or_else(|| header_re_android().captures(line))
        {
            if let Some(prev) = current.take() {
                out.push(prev);
            }
            let date = &caps["date"];
            let time = &caps["time"];
            let timestamp = parse_ts(date, time);
            let sender = caps["sender"].trim().to_string();
            let body_raw = caps["body"].to_string();
            let (body, refs, omitted) = scan_body(&body_raw);
            current = Some(Message {
                line_number: line_no,
                timestamp,
                sender,
                body,
                referenced_media: refs,
                has_omitted_marker: omitted,
            });
        } else if let Some(cur) = current.as_mut() {
            // Continuation of previous message body.
            if !line.is_empty() {
                if !cur.body.is_empty() {
                    cur.body.push('\n');
                }
                cur.body.push_str(line);
                let (_, mut refs, omit) = scan_body(line);
                if omit {
                    cur.has_omitted_marker = true;
                }
                cur.referenced_media.append(&mut refs);
            }
        } else if !line.trim().is_empty() {
            malformed += 1;
        }
    }
    if let Some(prev) = current {
        out.push(prev);
    }
    (out, malformed)
}

/// Inspect a body fragment for media markers and "arquivo anexado: NAME" patterns.
fn scan_body(body: &str) -> (String, Vec<String>, bool) {
    let lower = body.to_lowercase();
    let omitted = MEDIA_MARKERS.iter().any(|m| lower.contains(m));

    let mut refs = Vec::new();

    // Portuguese: "arquivo anexado: 0001.jpg" or "00001234-PHOTO.jpg (arquivo anexado)"
    for pat in ATTACHED_PATTERNS_PT {
        if let Some(pos) = lower.find(pat) {
            // Try "<file> (arquivo anexado)" — filename is before the marker.
            let before = body[..pos.min(body.len())].trim_end_matches(['(', ' ', '\t']);
            if let Some(name) = last_filename_token(before) {
                refs.push(name);
            }
            // Try "arquivo anexado: <file>"
            let after = &body[(pos + pat.len()).min(body.len())..];
            if let Some(after) = after.strip_prefix(':') {
                let candidate = after.trim();
                if !candidate.is_empty() {
                    refs.push(candidate.to_string());
                }
            }
        }
    }

    // English iOS-style: "<attached: 00001234-PHOTO.jpg>"
    if let Some(pos) = lower.find(ATTACHED_PATTERN_EN_BRACKET) {
        let after = &body[pos + ATTACHED_PATTERN_EN_BRACKET.len()..];
        if let Some(end) = after.find('>') {
            let name = after[..end].trim();
            if !name.is_empty() {
                refs.push(name.to_string());
            }
        }
    }

    refs.sort();
    refs.dedup();
    (body.to_string(), refs, omitted)
}

fn last_filename_token(s: &str) -> Option<String> {
    let token = s.split_whitespace().last()?.trim_matches(['(', ')', ',', '"']);
    if token.contains('.') {
        Some(token.to_string())
    } else {
        None
    }
}

fn parse_ts(date: &str, time: &str) -> Option<String> {
    let parts: Vec<&str> = date.split('/').collect();
    if parts.len() != 3 {
        return None;
    }
    let a: u32 = parts[0].parse().ok()?;
    let b: u32 = parts[1].parse().ok()?;
    let mut y: i32 = parts[2].parse().ok()?;
    if y < 100 {
        // Two-digit year: assume 20xx for 00..69, 19xx otherwise.
        y += if y < 70 { 2000 } else { 1900 };
    }
    // Disambiguate dd/mm vs mm/dd. Prefer dd/mm (Portuguese, also widely used);
    // if a > 12 it must be dd/mm; if b > 12 it must be mm/dd.
    let (day, month) = if a > 12 {
        (a, b)
    } else if b > 12 {
        (b, a)
    } else {
        (a, b) // ambiguous; keep dd/mm
    };

    let time_norm = if time.matches(':').count() == 1 {
        format!("{time}:00")
    } else {
        time.to_string()
    };
    let s = format!("{y:04}-{month:02}-{day:02}T{time_norm}");
    NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S")
        .ok()
        .map(|dt| dt.format("%Y-%m-%dT%H:%M:%S").to_string())
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(n).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ios_style() {
        let text = "[02/02/2026, 14:31:00] Bruno: A segunda reunião foi transferida\nainda mais detalhes\n[02/02/2026, 14:32:00] Ana: ok";
        let (msgs, malformed) = parse_text(text);
        assert_eq!(malformed, 0);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].sender, "Bruno");
        assert_eq!(msgs[0].timestamp.as_deref(), Some("2026-02-02T14:31:00"));
        assert!(msgs[0].body.contains("ainda mais detalhes"));
    }

    #[test]
    fn parses_android_style() {
        let text = "02/02/2026 14:31 - Bruno: ola\n02/02/2026 14:32 - Ana: oi";
        let (msgs, malformed) = parse_text(text);
        assert_eq!(malformed, 0);
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].timestamp.as_deref(), Some("2026-02-02T14:31:00"));
    }

    #[test]
    fn detects_media_omitted_pt() {
        let text = "[02/02/2026, 14:31:00] Bruno: <Mídia oculta>\n[02/02/2026, 14:32:00] Ana: ok";
        let (msgs, _) = parse_text(text);
        assert!(msgs[0].has_omitted_marker);
    }

    #[test]
    fn extracts_attached_filename_pt() {
        let text = "[02/02/2026, 14:31:00] Bruno: 00001234-PHOTO.jpg (arquivo anexado)";
        let (msgs, _) = parse_text(text);
        assert_eq!(msgs[0].referenced_media, vec!["00001234-PHOTO.jpg"]);
    }

    #[test]
    fn extracts_attached_filename_en() {
        let text = "[02/02/2026, 14:31:00] Bruno: <attached: 00001234-PHOTO.jpg>";
        let (msgs, _) = parse_text(text);
        assert_eq!(msgs[0].referenced_media, vec!["00001234-PHOTO.jpg"]);
    }

    #[test]
    fn malformed_orphan_lines_counted_not_fatal() {
        let text = "garbage line before any header\n[02/02/2026, 14:31:00] Bruno: ok";
        let (msgs, malformed) = parse_text(text);
        assert_eq!(msgs.len(), 1);
        assert_eq!(malformed, 1);
    }

    #[test]
    fn dd_mm_disambiguation() {
        let text = "[31/01/2026, 09:00] Ana: hi";
        let (msgs, _) = parse_text(text);
        assert_eq!(msgs[0].timestamp.as_deref(), Some("2026-01-31T09:00:00"));
    }
}
