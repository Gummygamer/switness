use crate::archive::Archive;
use crate::db;
use crate::errors::Result;

pub fn cmd_search(archive: &Archive, query: &str, limit: usize) -> Result<()> {
    let conn = db::open(archive)?;
    let hits = db::search_fts(&conn, query, limit)?;
    if hits.is_empty() {
        println!("(no matches)");
        return Ok(());
    }
    for h in &hits {
        let ts = h.record.timestamp.as_deref().unwrap_or("(no-timestamp)");
        let actor = h.record.actor.as_deref().unwrap_or("");
        let title = h.record.title.as_deref().unwrap_or("");
        println!(
            "{ts} | {kind} | {actor}{sep}{title}",
            kind = h.record.record_type,
            sep = if !actor.is_empty() && !title.is_empty() { " | " } else { "" },
        );
        println!("  source : {}", h.source_path);
        println!("  sha256 : {}", h.sha256);
        if let Some(loc) = &h.record.source_locator {
            println!("  locator: {loc}");
        }
        println!("  snippet: {}", h.snippet.replace('\n', " "));
        println!();
    }
    println!("({} match{})", hits.len(), if hits.len() == 1 { "" } else { "es" });
    Ok(())
}
