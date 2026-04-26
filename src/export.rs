use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::archive::Archive;
use crate::db;
use crate::errors::{AppError, Result};
use crate::models::APP_VERSION;
use crate::timeline::{self, TimelineItem};

pub fn cmd_export(
    archive: &Archive,
    out: &Path,
    from: Option<&str>,
    to: Option<&str>,
    include_originals: bool,
) -> Result<()> {
    let conn = db::open(archive)?;

    if out.exists() {
        let entries: Vec<_> = fs::read_dir(out)?.collect();
        if !entries.is_empty() {
            return Err(AppError::Other(format!(
                "output folder is not empty: {}",
                out.display()
            )));
        }
    } else {
        fs::create_dir_all(out)?;
    }

    let from_norm = from.map(timeline::normalize_date_lower).transpose()?;
    let to_norm = to.map(timeline::normalize_date_upper).transpose()?;
    let items = timeline::collect_timeline(
        &conn,
        from_norm.as_deref(),
        to_norm.as_deref(),
        usize::MAX,
    )?;
    let warnings = db::list_warnings(&conn)?;
    let source_files = db::list_source_files(&conn)?;

    write_records_csv(&out.join("records.csv"), &items)?;
    write_source_files_csv(&out.join("source_files.csv"), &source_files)?;
    write_hashes_csv(&out.join("hashes.csv"), &source_files)?;
    write_timeline_html(&out.join("timeline.html"), &items)?;
    write_warnings_html(&out.join("warnings.html"), &warnings, &conn)?;
    write_index_html(&out.join("index.html"), &items, &warnings, &source_files)?;

    let manifest = serde_json::json!({
        "app": "SourceWitness",
        "app_version": APP_VERSION,
        "exported_at": chrono::Utc::now().to_rfc3339(),
        "archive_path": archive.root.display().to_string(),
        "filters": {
            "from": from,
            "to": to,
            "include_originals": include_originals,
        },
        "counts": {
            "records": items.len(),
            "warnings": warnings.len(),
            "source_files": source_files.len(),
        },
    });
    fs::write(
        out.join("metadata.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;

    if include_originals {
        let originals = out.join("originals");
        fs::create_dir_all(&originals)?;
        copy_originals(&originals, &source_files)?;
    }

    println!(
        "exported {} record(s), {} warning(s), {} source file(s) to {}",
        items.len(),
        warnings.len(),
        source_files.len(),
        out.display()
    );
    Ok(())
}

fn write_records_csv(path: &Path, items: &[TimelineItem]) -> Result<()> {
    let mut f = fs::File::create(path)?;
    writeln!(
        f,
        "id,timestamp,timestamp_source,timestamp_confidence,record_type,actor,recipient,title,body,source_path,sha256,source_locator,warning_count"
    )?;
    for it in items {
        let r = &it.record;
        writeln!(
            f,
            "{},{},{},{},{},{},{},{},{},{},{},{},{}",
            r.id,
            csv_field(r.timestamp.as_deref().unwrap_or("")),
            csv_field(r.timestamp_source.as_deref().unwrap_or("")),
            r.timestamp_confidence.map(|x| format!("{x:.2}")).unwrap_or_default(),
            csv_field(&r.record_type),
            csv_field(r.actor.as_deref().unwrap_or("")),
            csv_field(r.recipient.as_deref().unwrap_or("")),
            csv_field(r.title.as_deref().unwrap_or("")),
            csv_field(r.body.as_deref().unwrap_or("")),
            csv_field(&it.source_path),
            csv_field(&it.sha256),
            csv_field(r.source_locator.as_deref().unwrap_or("")),
            it.warning_count
        )?;
    }
    Ok(())
}

fn write_source_files_csv(path: &Path, source_files: &[crate::models::SourceFile]) -> Result<()> {
    let mut f = fs::File::create(path)?;
    writeln!(
        f,
        "id,original_path,sha256,size_bytes,modified_at,imported_at,parser_name,parser_version,parse_status,mime_guess"
    )?;
    for s in source_files {
        writeln!(
            f,
            "{},{},{},{},{},{},{},{},{},{}",
            s.id,
            csv_field(&s.original_path),
            csv_field(&s.sha256),
            s.size_bytes,
            csv_field(s.modified_at.as_deref().unwrap_or("")),
            csv_field(&s.imported_at),
            csv_field(s.parser_name.as_deref().unwrap_or("")),
            csv_field(s.parser_version.as_deref().unwrap_or("")),
            csv_field(&s.parse_status),
            csv_field(s.mime_guess.as_deref().unwrap_or("")),
        )?;
    }
    Ok(())
}

fn write_hashes_csv(path: &Path, source_files: &[crate::models::SourceFile]) -> Result<()> {
    let mut f = fs::File::create(path)?;
    writeln!(f, "sha256,size_bytes,original_path")?;
    for s in source_files {
        writeln!(
            f,
            "{},{},{}",
            s.sha256,
            s.size_bytes,
            csv_field(&s.original_path)
        )?;
    }
    Ok(())
}

fn write_timeline_html(path: &Path, items: &[TimelineItem]) -> Result<()> {
    let mut f = fs::File::create(path)?;
    write!(f, "{}", html_header("SourceWitness — Timeline"))?;
    writeln!(f, "<h1>Timeline</h1>")?;
    writeln!(f, "<p>{} record(s).</p>", items.len())?;
    writeln!(f, "<table><thead><tr>")?;
    for col in [
        "Timestamp",
        "Confidence",
        "Source",
        "Type",
        "Actor",
        "Title / Body preview",
        "Source path",
        "SHA-256",
        "Locator",
        "Warnings",
    ] {
        writeln!(f, "<th>{col}</th>")?;
    }
    writeln!(f, "</tr></thead><tbody>")?;
    for it in items {
        let r = &it.record;
        let conf = r.timestamp_confidence.unwrap_or(0.0);
        let label = timeline::confidence_label(conf);
        let preview = r.body.as_deref().unwrap_or("");
        let preview: String = preview.chars().take(160).collect();
        writeln!(
            f,
            "<tr><td class=\"ts\">{}</td><td>{} ({:.2})</td><td>{}</td><td>{}</td><td>{}</td><td>{}{}</td><td class=\"path\">{}</td><td class=\"hash\">{}</td><td>{}</td><td>{}</td></tr>",
            esc(r.timestamp.as_deref().unwrap_or("(no-timestamp)")),
            label,
            conf,
            esc(r.timestamp_source.as_deref().unwrap_or("-")),
            esc(&r.record_type),
            esc(r.actor.as_deref().unwrap_or("")),
            esc(r.title.as_deref().unwrap_or("")),
            if r.title.is_some() && !preview.is_empty() { "<br>" } else { "" },
            esc(&it.source_path),
            esc(&it.sha256),
            esc(r.source_locator.as_deref().unwrap_or("")),
            it.warning_count
        )?;
    }
    writeln!(f, "</tbody></table>")?;
    write!(f, "{}", html_footer())?;
    Ok(())
}

fn write_warnings_html(
    path: &Path,
    warnings: &[crate::models::Warning],
    conn: &rusqlite::Connection,
) -> Result<()> {
    let mut f = fs::File::create(path)?;
    write!(f, "{}", html_header("SourceWitness — Warnings"))?;
    writeln!(f, "<h1>Warnings</h1>")?;
    writeln!(f, "<p>{} warning(s).</p>", warnings.len())?;
    writeln!(
        f,
        "<table><thead><tr><th>Severity</th><th>Type</th><th>Message</th><th>Source file</th><th>Record</th><th>Evidence</th></tr></thead><tbody>"
    )?;
    for w in warnings {
        let sf_label = match w.source_file_id {
            Some(id) => match db::get_source_file(conn, id)? {
                Some(s) => format!("{} ({})", s.original_path, &s.sha256[..16.min(s.sha256.len())]),
                None => format!("#{id}"),
            },
            None => "-".to_string(),
        };
        writeln!(
            f,
            "<tr class=\"sev-{sev}\"><td>{sev}</td><td>{kind}</td><td>{msg}</td><td class=\"path\">{sf}</td><td>{rid}</td><td><code>{ev}</code></td></tr>",
            sev = esc(&w.severity),
            kind = esc(&w.warning_type),
            msg = esc(&w.message),
            sf = esc(&sf_label),
            rid = w.record_id.map(|i| i.to_string()).unwrap_or_else(|| "-".to_string()),
            ev = esc(w.evidence_json.as_deref().unwrap_or(""))
        )?;
    }
    writeln!(f, "</tbody></table>")?;
    write!(f, "{}", html_footer())?;
    Ok(())
}

fn write_index_html(
    path: &Path,
    items: &[TimelineItem],
    warnings: &[crate::models::Warning],
    source_files: &[crate::models::SourceFile],
) -> Result<()> {
    let mut f = fs::File::create(path)?;
    write!(f, "{}", html_header("SourceWitness — Evidence Bundle"))?;
    writeln!(f, "<h1>Evidence Bundle</h1>")?;
    writeln!(
        f,
        "<p>Generated {} by SourceWitness {}.</p>",
        chrono::Utc::now().to_rfc3339(),
        APP_VERSION
    )?;
    writeln!(f, "<ul>")?;
    writeln!(
        f,
        "<li><strong>{}</strong> record(s) — see <a href=\"timeline.html\">timeline.html</a> / <a href=\"records.csv\">records.csv</a></li>",
        items.len()
    )?;
    writeln!(
        f,
        "<li><strong>{}</strong> warning(s) — see <a href=\"warnings.html\">warnings.html</a></li>",
        warnings.len()
    )?;
    writeln!(
        f,
        "<li><strong>{}</strong> source file(s) — see <a href=\"source_files.csv\">source_files.csv</a> and <a href=\"hashes.csv\">hashes.csv</a></li>",
        source_files.len()
    )?;
    writeln!(
        f,
        "<li>Manifest: <a href=\"metadata.json\">metadata.json</a></li>"
    )?;
    writeln!(f, "</ul>")?;
    writeln!(f, "<h2>Provenance promise</h2><p>Every record links to its source file and SHA-256. Records are derived deterministically by SourceWitness parsers; no AI inference is used.</p>")?;
    write!(f, "{}", html_footer())?;
    Ok(())
}

fn copy_originals(out_dir: &Path, source_files: &[crate::models::SourceFile]) -> Result<()> {
    for s in source_files {
        let src = PathBuf::from(&s.original_path);
        if !src.is_file() {
            continue;
        }
        // Place files under originals/<sha256-prefix>/<sha256>__<basename>
        let prefix = &s.sha256[..2.min(s.sha256.len())];
        let bucket = out_dir.join(prefix);
        fs::create_dir_all(&bucket)?;
        let basename = src
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let dest = bucket.join(format!("{}__{}", &s.sha256, basename));
        if dest.exists() {
            continue;
        }
        // Try hardlink first, fall back to copy.
        if std::fs::hard_link(&src, &dest).is_err() {
            std::fs::copy(&src, &dest)?;
        }
    }
    Ok(())
}

fn html_header(title: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{title}</title>\n<style>\nbody{{font-family:-apple-system,Segoe UI,Roboto,sans-serif;margin:2rem;color:#222}}\nh1{{margin-top:0}}\ntable{{border-collapse:collapse;width:100%;font-size:13px}}\nth,td{{border:1px solid #ccc;padding:.4rem .6rem;vertical-align:top;text-align:left}}\nth{{background:#f3f3f3}}\n.ts{{white-space:nowrap;font-variant-numeric:tabular-nums}}\n.path{{font-family:ui-monospace,Menlo,monospace;font-size:12px;word-break:break-all}}\n.hash{{font-family:ui-monospace,Menlo,monospace;font-size:11px;word-break:break-all}}\n.sev-high{{background:#fde2e2}}\n.sev-medium{{background:#fff3cd}}\n.sev-low{{background:#eef6ff}}\n.sev-info{{background:#f6f6f6}}\ncode{{white-space:pre-wrap;word-break:break-all;font-size:11px}}\n</style></head><body>\n"
    )
}

fn html_footer() -> &'static str {
    "</body></html>\n"
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn csv_field(s: &str) -> String {
    let needs_quote = s.contains([',', '"', '\n', '\r']);
    if !needs_quote {
        return s.to_string();
    }
    let escaped = s.replace('"', "\"\"");
    format!("\"{escaped}\"")
}
