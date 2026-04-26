use rusqlite::Connection;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::archive::Archive;
use crate::db;
use crate::errors::{AppError, Result};
use crate::hashing::sha256_file;
use crate::models::{warning_type, ParseStatus, Severity, SourceFile, APP_VERSION};

pub mod generic;
pub mod mbox;
pub mod media;
pub mod pdf;
pub mod whatsapp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    WhatsappTxt,
    Mbox,
    Pdf,
    Image,
    Video,
    Text,
    Other,
}

#[derive(Debug, Default, Serialize)]
pub struct ImportSummary {
    pub input_folder: String,
    pub files_seen: usize,
    pub files_imported: usize,
    pub files_skipped: usize,
    pub records_created: usize,
    pub warnings_created: usize,
    pub by_kind: HashMap<String, usize>,
}

impl ImportSummary {
    pub fn format(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("input_folder      : {}\n", self.input_folder));
        s.push_str(&format!("files_seen        : {}\n", self.files_seen));
        s.push_str(&format!("files_imported    : {}\n", self.files_imported));
        s.push_str(&format!("files_skipped     : {}\n", self.files_skipped));
        s.push_str(&format!("records_created   : {}\n", self.records_created));
        s.push_str(&format!("warnings_created  : {}\n", self.warnings_created));
        if !self.by_kind.is_empty() {
            s.push_str("by_kind:\n");
            let mut kinds: Vec<_> = self.by_kind.iter().collect();
            kinds.sort_by(|a, b| b.1.cmp(a.1));
            for (k, v) in kinds {
                s.push_str(&format!("  {:<14} {}\n", k, v));
            }
        }
        s.trim_end().to_string()
    }
}

pub struct ImportContext<'a> {
    pub conn: &'a mut Connection,
    #[allow(dead_code)]
    pub run_id: i64,
    #[allow(dead_code)]
    pub copy_originals: bool,
    #[allow(dead_code)]
    pub archive_root: PathBuf,
    /// All file names present in the input folder (lowercase, basename only).
    /// Used to detect referenced media missing from the export.
    pub known_basenames: Vec<String>,
    pub summary: ImportSummary,
}

pub fn run_import(
    archive: &Archive,
    input_folder: &Path,
    copy_originals: bool,
) -> Result<ImportSummary> {
    archive.ensure_exists()?;
    if !input_folder.exists() {
        return Err(AppError::Other(format!(
            "input folder does not exist: {}",
            input_folder.display()
        )));
    }
    let mut conn = db::open(archive)?;

    let abs_input = input_folder
        .canonicalize()
        .unwrap_or_else(|_| input_folder.to_path_buf());
    let run_id = db::start_import_run(&conn, &abs_input.display().to_string(), APP_VERSION)?;

    let known_basenames: Vec<String> = WalkDir::new(input_folder)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            e.path()
                .file_name()
                .and_then(|s| s.to_str())
                .map(|s| s.to_lowercase())
        })
        .collect();

    let mut ctx = ImportContext {
        conn: &mut conn,
        run_id,
        copy_originals,
        archive_root: archive.root.clone(),
        known_basenames,
        summary: ImportSummary {
            input_folder: abs_input.display().to_string(),
            ..Default::default()
        },
    };

    for entry in WalkDir::new(input_folder).into_iter().filter_map(|e| e.ok()) {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        ctx.summary.files_seen += 1;
        if let Err(e) = import_one(&mut ctx, path) {
            // Tolerate per-file errors. Record as a parser_failed warning if we have a hash;
            // otherwise log to stderr.
            eprintln!("import error for {}: {}", path.display(), e);
            ctx.summary.files_skipped += 1;
        }
    }

    let summary_json = serde_json::to_string(&ctx.summary)?;
    db::finish_import_run(ctx.conn, run_id, "ok", &summary_json)?;
    Ok(ctx.summary)
}

fn import_one(ctx: &mut ImportContext, path: &Path) -> Result<()> {
    let meta = std::fs::metadata(path)?;
    let size = meta.len() as i64;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| {
            let dt: chrono::DateTime<chrono::Utc> = t.into();
            Some(dt.to_rfc3339())
        });
    let hash = sha256_file(path)?;

    // Duplicate detection: if a file with the same hash already exists, warn.
    let existing = db::find_source_files_by_hash(ctx.conn, &hash)?;
    if !existing.is_empty() {
        let evidence = serde_json::json!({
            "duplicate_of_paths": existing.iter().map(|s| &s.original_path).collect::<Vec<_>>(),
            "this_path": path.display().to_string(),
            "sha256": hash,
        });
        // Still register this duplicate file (paths differ); but skip parsing it again.
        let kind = detect_kind(path);
        let sf = build_source_file(path, &hash, size, modified.clone(), &kind);
        let sfid = db::insert_source_file(ctx.conn, &sf)?;
        db::insert_warning(
            ctx.conn,
            Some(sfid),
            None,
            warning_type::DUPLICATE_FILE_HASH,
            Severity::Low.as_str(),
            &format!(
                "duplicate file content (sha256 already imported in {} other path(s))",
                existing.len()
            ),
            Some(&evidence.to_string()),
        )?;
        ctx.summary.warnings_created += 1;
        ctx.summary.files_imported += 1;
        bump_kind(&mut ctx.summary.by_kind, &kind);
        // Do not re-parse content for duplicates.
        db::update_source_file_parse(
            ctx.conn,
            sfid,
            "duplicate",
            APP_VERSION,
            ParseStatus::Skipped.as_str(),
        )?;
        return Ok(());
    }

    let kind = detect_kind(path);
    let sf = build_source_file(path, &hash, size, modified, &kind);
    let sfid = db::insert_source_file(ctx.conn, &sf)?;
    ctx.summary.files_imported += 1;
    bump_kind(&mut ctx.summary.by_kind, &kind);

    let outcome = match kind {
        FileKind::WhatsappTxt => whatsapp::parse_file(ctx, sfid, path),
        FileKind::Mbox => mbox::parse_file(ctx, sfid, path),
        FileKind::Pdf => pdf::parse_file(ctx, sfid, path),
        FileKind::Image | FileKind::Video => media::parse_file(ctx, sfid, path, kind),
        FileKind::Text => generic::parse_text_file(ctx, sfid, path),
        FileKind::Other => generic::parse_other_file(ctx, sfid, path),
    };

    let (parser_name, parser_version, status) = match outcome {
        Ok((name, status)) => (name, APP_VERSION.to_string(), status),
        Err(e) => {
            db::insert_warning(
                ctx.conn,
                Some(sfid),
                None,
                warning_type::PARSER_FAILED,
                Severity::High.as_str(),
                &format!("parser failed: {e}"),
                None,
            )?;
            ctx.summary.warnings_created += 1;
            ("unknown".to_string(), APP_VERSION.to_string(), ParseStatus::Failed)
        }
    };
    db::update_source_file_parse(ctx.conn, sfid, &parser_name, &parser_version, status.as_str())?;
    Ok(())
}

pub fn detect_kind(path: &Path) -> FileKind {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    if ext == "txt" && (name.contains("whatsapp") || name.contains("chat") || looks_like_whatsapp(path)) {
        return FileKind::WhatsappTxt;
    }
    match ext.as_str() {
        "mbox" => FileKind::Mbox,
        "eml" => FileKind::Mbox, // single-message rfc822, treat with mbox parser
        "pdf" => FileKind::Pdf,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "tiff" | "bmp" => FileKind::Image,
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "m4v" => FileKind::Video,
        "txt" | "md" | "log" | "csv" => FileKind::Text,
        _ => FileKind::Other,
    }
}

/// Read up to 4 KiB and check for a WhatsApp-looking header line.
fn looks_like_whatsapp(path: &Path) -> bool {
    use std::io::Read;
    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut buf = [0u8; 4096];
    let n = match f.read(&mut buf) {
        Ok(n) => n,
        Err(_) => return false,
    };
    let head = String::from_utf8_lossy(&buf[..n]);
    whatsapp::looks_like_whatsapp_text(&head)
}

fn build_source_file(
    path: &Path,
    hash: &str,
    size: i64,
    modified: Option<String>,
    kind: &FileKind,
) -> SourceFile {
    SourceFile {
        id: 0,
        original_path: path.display().to_string(),
        stored_path: None,
        sha256: hash.to_string(),
        size_bytes: size,
        modified_at: modified,
        imported_at: chrono::Utc::now().to_rfc3339(),
        parser_name: None,
        parser_version: None,
        parse_status: ParseStatus::Skipped.as_str().to_string(),
        mime_guess: Some(mime_for_kind(kind).to_string()),
        metadata_json: None,
    }
}

fn mime_for_kind(k: &FileKind) -> &'static str {
    match k {
        FileKind::WhatsappTxt => "text/plain; whatsapp-export",
        FileKind::Mbox => "application/mbox",
        FileKind::Pdf => "application/pdf",
        FileKind::Image => "image/*",
        FileKind::Video => "video/*",
        FileKind::Text => "text/plain",
        FileKind::Other => "application/octet-stream",
    }
}

fn bump_kind(map: &mut HashMap<String, usize>, k: &FileKind) {
    let key = match k {
        FileKind::WhatsappTxt => "whatsapp",
        FileKind::Mbox => "mbox",
        FileKind::Pdf => "pdf",
        FileKind::Image => "image",
        FileKind::Video => "video",
        FileKind::Text => "text",
        FileKind::Other => "other",
    };
    *map.entry(key.to_string()).or_insert(0) += 1;
}
