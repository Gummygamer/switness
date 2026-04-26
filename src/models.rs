use serde::{Deserialize, Serialize};

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
#[allow(dead_code)]
pub const APP_NAME: &str = "SourceWitness";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordType {
    WhatsappMessage,
    Email,
    PdfDocument,
    Image,
    Video,
    TextDocument,
    GenericFile,
}

impl RecordType {
    pub fn as_str(&self) -> &'static str {
        match self {
            RecordType::WhatsappMessage => "whatsapp_message",
            RecordType::Email => "email",
            RecordType::PdfDocument => "pdf_document",
            RecordType::Image => "image",
            RecordType::Video => "video",
            RecordType::TextDocument => "text_document",
            RecordType::GenericFile => "generic_file",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParseStatus {
    Ok,
    Partial,
    Failed,
    Skipped,
}

impl ParseStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ParseStatus::Ok => "ok",
            ParseStatus::Partial => "partial",
            ParseStatus::Failed => "failed",
            ParseStatus::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Info,
    Low,
    Medium,
    High,
}

impl Severity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Low => "low",
            Severity::Medium => "medium",
            Severity::High => "high",
        }
    }
}

/// Standardized warning_type values. These are documented and stable.
pub mod warning_type {
    pub const DUPLICATE_FILE_HASH: &str = "duplicate_file_hash";
    pub const PARSER_FAILED: &str = "parser_failed";
    pub const PARTIAL_PARSE: &str = "partial_parse";
    pub const WHATSAPP_MEDIA_OMITTED: &str = "whatsapp_media_omitted";
    pub const REFERENCED_MEDIA_MISSING: &str = "referenced_media_missing";
    pub const PDF_TEXT_NOT_EXTRACTED: &str = "pdf_text_not_extracted";
    pub const TIMESTAMP_MISSING: &str = "timestamp_missing";
    pub const TIMESTAMP_LOW_CONFIDENCE: &str = "timestamp_low_confidence";
    pub const EMAIL_ATTACHMENT_NOT_EXTRACTED: &str = "email_attachment_not_extracted";
    #[allow(dead_code)]
    pub const UNSUPPORTED_FILE_TYPE: &str = "unsupported_file_type";
    pub const MALFORMED_LINE: &str = "malformed_line";
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceFile {
    pub id: i64,
    pub original_path: String,
    pub stored_path: Option<String>,
    pub sha256: String,
    pub size_bytes: i64,
    pub modified_at: Option<String>,
    pub imported_at: String,
    pub parser_name: Option<String>,
    pub parser_version: Option<String>,
    pub parse_status: String,
    pub mime_guess: Option<String>,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: i64,
    pub source_file_id: i64,
    pub record_type: String,
    pub timestamp: Option<String>,
    pub timestamp_source: Option<String>,
    pub timestamp_confidence: Option<f64>,
    pub actor: Option<String>,
    pub recipient: Option<String>,
    pub title: Option<String>,
    pub body: Option<String>,
    pub source_locator: Option<String>,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Warning {
    pub id: i64,
    pub source_file_id: Option<i64>,
    pub record_id: Option<i64>,
    pub warning_type: String,
    pub severity: String,
    pub message: String,
    pub evidence_json: Option<String>,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportRun {
    pub id: i64,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub input_folder: String,
    pub app_version: Option<String>,
    pub status: String,
    pub summary_json: Option<String>,
}
