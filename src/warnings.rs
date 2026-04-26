use crate::archive::Archive;
use crate::db;
use crate::errors::Result;

pub fn cmd_warnings(
    archive: &Archive,
    severity_filter: Option<&str>,
    kind_filter: Option<&str>,
) -> Result<()> {
    let conn = db::open(archive)?;
    let mut warnings = db::list_warnings(&conn)?;
    if let Some(sev) = severity_filter {
        warnings.retain(|w| w.severity.eq_ignore_ascii_case(sev));
    }
    if let Some(k) = kind_filter {
        warnings.retain(|w| w.warning_type.eq_ignore_ascii_case(k));
    }
    if warnings.is_empty() {
        println!("(no warnings)");
        return Ok(());
    }
    for w in &warnings {
        println!(
            "[{sev}] {kind}",
            sev = w.severity.to_uppercase(),
            kind = w.warning_type
        );
        println!("  message     : {}", w.message);
        if let Some(sfid) = w.source_file_id {
            if let Some(sf) = db::get_source_file(&conn, sfid)? {
                println!("  source_file : {} ({})", sf.original_path, sf.sha256);
            }
        }
        if let Some(rid) = w.record_id {
            println!("  record_id   : {rid}");
        }
        if let Some(ev) = &w.evidence_json {
            println!("  evidence    : {ev}");
        }
        println!();
    }
    println!(
        "({} warning{})",
        warnings.len(),
        if warnings.len() == 1 { "" } else { "s" }
    );
    Ok(())
}
