use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

use crate::archive::Archive;
use crate::errors::{AppError, Result};
use crate::models::{Record, SourceFile, Warning};

pub const SCHEMA_VERSION: u32 = 1;

const MIGRATIONS: &[&str] = &[
    // v1
    "
    CREATE TABLE IF NOT EXISTS source_files (
        id INTEGER PRIMARY KEY,
        original_path TEXT NOT NULL,
        stored_path TEXT,
        sha256 TEXT NOT NULL,
        size_bytes INTEGER NOT NULL,
        modified_at TEXT,
        imported_at TEXT NOT NULL,
        parser_name TEXT,
        parser_version TEXT,
        parse_status TEXT NOT NULL,
        mime_guess TEXT,
        metadata_json TEXT
    );
    CREATE INDEX IF NOT EXISTS idx_source_files_sha256 ON source_files(sha256);
    CREATE INDEX IF NOT EXISTS idx_source_files_path ON source_files(original_path);

    CREATE TABLE IF NOT EXISTS records (
        id INTEGER PRIMARY KEY,
        source_file_id INTEGER NOT NULL,
        record_type TEXT NOT NULL,
        timestamp TEXT,
        timestamp_source TEXT,
        timestamp_confidence REAL,
        actor TEXT,
        recipient TEXT,
        title TEXT,
        body TEXT,
        source_locator TEXT,
        metadata_json TEXT,
        FOREIGN KEY(source_file_id) REFERENCES source_files(id)
    );
    CREATE INDEX IF NOT EXISTS idx_records_timestamp ON records(timestamp);
    CREATE INDEX IF NOT EXISTS idx_records_type ON records(record_type);
    CREATE INDEX IF NOT EXISTS idx_records_source_file ON records(source_file_id);

    CREATE TABLE IF NOT EXISTS warnings (
        id INTEGER PRIMARY KEY,
        source_file_id INTEGER,
        record_id INTEGER,
        warning_type TEXT NOT NULL,
        severity TEXT NOT NULL,
        message TEXT NOT NULL,
        evidence_json TEXT,
        FOREIGN KEY(source_file_id) REFERENCES source_files(id),
        FOREIGN KEY(record_id) REFERENCES records(id)
    );
    CREATE INDEX IF NOT EXISTS idx_warnings_type ON warnings(warning_type);
    CREATE INDEX IF NOT EXISTS idx_warnings_source_file ON warnings(source_file_id);
    CREATE INDEX IF NOT EXISTS idx_warnings_record ON warnings(record_id);

    CREATE TABLE IF NOT EXISTS import_runs (
        id INTEGER PRIMARY KEY,
        started_at TEXT NOT NULL,
        finished_at TEXT,
        input_folder TEXT NOT NULL,
        app_version TEXT,
        status TEXT NOT NULL,
        summary_json TEXT
    );

    CREATE VIRTUAL TABLE IF NOT EXISTS records_fts USING fts5(
        title,
        body,
        content='records',
        content_rowid='id',
        tokenize='unicode61 remove_diacritics 2'
    );

    CREATE TRIGGER IF NOT EXISTS records_ai AFTER INSERT ON records BEGIN
        INSERT INTO records_fts(rowid, title, body)
        VALUES (new.id, COALESCE(new.title,''), COALESCE(new.body,''));
    END;

    CREATE TRIGGER IF NOT EXISTS records_ad AFTER DELETE ON records BEGIN
        INSERT INTO records_fts(records_fts, rowid, title, body)
        VALUES('delete', old.id, COALESCE(old.title,''), COALESCE(old.body,''));
    END;

    CREATE TRIGGER IF NOT EXISTS records_au AFTER UPDATE ON records BEGIN
        INSERT INTO records_fts(records_fts, rowid, title, body)
        VALUES('delete', old.id, COALESCE(old.title,''), COALESCE(old.body,''));
        INSERT INTO records_fts(rowid, title, body)
        VALUES (new.id, COALESCE(new.title,''), COALESCE(new.body,''));
    END;
    ",
];

pub fn open(archive: &Archive) -> Result<Connection> {
    archive.ensure_exists()?;
    let conn = Connection::open(archive.db_path())?;
    pragma_setup(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// Open without requiring the manifest to exist (used by `init`).
pub fn open_for_init(db_path: &Path) -> Result<Connection> {
    let conn = Connection::open(db_path)?;
    pragma_setup(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn pragma_setup(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "journal_mode", &"WAL")?;
    conn.pragma_update(None, "synchronous", &"NORMAL")?;
    conn.pragma_update(None, "foreign_keys", &"ON")?;
    Ok(())
}

fn migrate(conn: &Connection) -> Result<()> {
    let user_version: u32 =
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))?;
    let mut applied = user_version;
    while (applied as usize) < MIGRATIONS.len() {
        let sql = MIGRATIONS[applied as usize];
        conn.execute_batch(sql)?;
        applied += 1;
    }
    if applied != user_version {
        conn.pragma_update(None, "user_version", &applied)?;
    }
    Ok(())
}

// ----- source_files -----

pub fn insert_source_file(conn: &Connection, sf: &SourceFile) -> Result<i64> {
    conn.execute(
        "INSERT INTO source_files (original_path, stored_path, sha256, size_bytes, modified_at,
            imported_at, parser_name, parser_version, parse_status, mime_guess, metadata_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            sf.original_path,
            sf.stored_path,
            sf.sha256,
            sf.size_bytes,
            sf.modified_at,
            sf.imported_at,
            sf.parser_name,
            sf.parser_version,
            sf.parse_status,
            sf.mime_guess,
            sf.metadata_json,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn update_source_file_parse(
    conn: &Connection,
    id: i64,
    parser_name: &str,
    parser_version: &str,
    parse_status: &str,
) -> Result<()> {
    conn.execute(
        "UPDATE source_files SET parser_name = ?1, parser_version = ?2, parse_status = ?3 WHERE id = ?4",
        params![parser_name, parser_version, parse_status, id],
    )?;
    Ok(())
}

pub fn find_source_files_by_hash(conn: &Connection, sha256: &str) -> Result<Vec<SourceFile>> {
    let mut stmt = conn.prepare(
        "SELECT id, original_path, stored_path, sha256, size_bytes, modified_at, imported_at,
                parser_name, parser_version, parse_status, mime_guess, metadata_json
         FROM source_files WHERE sha256 = ?1",
    )?;
    let rows = stmt
        .query_map(params![sha256], map_source_file)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn list_source_files(conn: &Connection) -> Result<Vec<SourceFile>> {
    let mut stmt = conn.prepare(
        "SELECT id, original_path, stored_path, sha256, size_bytes, modified_at, imported_at,
                parser_name, parser_version, parse_status, mime_guess, metadata_json
         FROM source_files ORDER BY id",
    )?;
    let rows = stmt
        .query_map([], map_source_file)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn get_source_file(conn: &Connection, id: i64) -> Result<Option<SourceFile>> {
    let row = conn
        .query_row(
            "SELECT id, original_path, stored_path, sha256, size_bytes, modified_at, imported_at,
                parser_name, parser_version, parse_status, mime_guess, metadata_json
             FROM source_files WHERE id = ?1",
            params![id],
            map_source_file,
        )
        .optional()?;
    Ok(row)
}

fn map_source_file(row: &rusqlite::Row<'_>) -> rusqlite::Result<SourceFile> {
    Ok(SourceFile {
        id: row.get(0)?,
        original_path: row.get(1)?,
        stored_path: row.get(2)?,
        sha256: row.get(3)?,
        size_bytes: row.get(4)?,
        modified_at: row.get(5)?,
        imported_at: row.get(6)?,
        parser_name: row.get(7)?,
        parser_version: row.get(8)?,
        parse_status: row.get(9)?,
        mime_guess: row.get(10)?,
        metadata_json: row.get(11)?,
    })
}

// ----- records -----

pub fn insert_record(conn: &Connection, r: &Record) -> Result<i64> {
    conn.execute(
        "INSERT INTO records (source_file_id, record_type, timestamp, timestamp_source,
            timestamp_confidence, actor, recipient, title, body, source_locator, metadata_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            r.source_file_id,
            r.record_type,
            r.timestamp,
            r.timestamp_source,
            r.timestamp_confidence,
            r.actor,
            r.recipient,
            r.title,
            r.body,
            r.source_locator,
            r.metadata_json,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn list_records(
    conn: &Connection,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<Vec<Record>> {
    // Records with timestamps in range, then records without timestamps last.
    let mut sql = String::from(
        "SELECT id, source_file_id, record_type, timestamp, timestamp_source, timestamp_confidence,
                actor, recipient, title, body, source_locator, metadata_json
         FROM records WHERE 1=1",
    );
    let mut args: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();
    if let Some(f) = from {
        sql.push_str(" AND (timestamp IS NULL OR timestamp >= ?)");
        args.push(Box::new(f.to_string()));
    }
    if let Some(t) = to {
        sql.push_str(" AND (timestamp IS NULL OR timestamp <= ?)");
        args.push(Box::new(t.to_string()));
    }
    sql.push_str(" ORDER BY (timestamp IS NULL), timestamp ASC, id ASC");
    let mut stmt = conn.prepare(&sql)?;
    let arg_refs: Vec<&dyn rusqlite::ToSql> = args.iter().map(|b| b.as_ref()).collect();
    let rows = stmt
        .query_map(rusqlite::params_from_iter(arg_refs.iter()), map_record)?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn count_warnings_for_record(conn: &Connection, record_id: i64) -> Result<i64> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM warnings WHERE record_id = ?1",
        params![record_id],
        |r| r.get(0),
    )?;
    Ok(n)
}

fn map_record(row: &rusqlite::Row<'_>) -> rusqlite::Result<Record> {
    Ok(Record {
        id: row.get(0)?,
        source_file_id: row.get(1)?,
        record_type: row.get(2)?,
        timestamp: row.get(3)?,
        timestamp_source: row.get(4)?,
        timestamp_confidence: row.get(5)?,
        actor: row.get(6)?,
        recipient: row.get(7)?,
        title: row.get(8)?,
        body: row.get(9)?,
        source_locator: row.get(10)?,
        metadata_json: row.get(11)?,
    })
}

// ----- warnings -----

pub fn insert_warning(
    conn: &Connection,
    source_file_id: Option<i64>,
    record_id: Option<i64>,
    warning_type: &str,
    severity: &str,
    message: &str,
    evidence_json: Option<&str>,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO warnings (source_file_id, record_id, warning_type, severity, message, evidence_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![source_file_id, record_id, warning_type, severity, message, evidence_json],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn list_warnings(conn: &Connection) -> Result<Vec<Warning>> {
    let mut stmt = conn.prepare(
        "SELECT id, source_file_id, record_id, warning_type, severity, message, evidence_json
         FROM warnings ORDER BY id",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(Warning {
                id: r.get(0)?,
                source_file_id: r.get(1)?,
                record_id: r.get(2)?,
                warning_type: r.get(3)?,
                severity: r.get(4)?,
                message: r.get(5)?,
                evidence_json: r.get(6)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

// ----- import_runs -----

pub fn start_import_run(
    conn: &Connection,
    input_folder: &str,
    app_version: &str,
) -> Result<i64> {
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO import_runs (started_at, finished_at, input_folder, app_version, status, summary_json)
         VALUES (?1, NULL, ?2, ?3, 'running', NULL)",
        params![now, input_folder, app_version],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn finish_import_run(
    conn: &Connection,
    id: i64,
    status: &str,
    summary_json: &str,
) -> Result<()> {
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE import_runs SET finished_at = ?1, status = ?2, summary_json = ?3 WHERE id = ?4",
        params![now, status, summary_json, id],
    )?;
    Ok(())
}

// ----- stats -----

#[derive(Debug, Default, serde::Serialize)]
pub struct Stats {
    pub source_files: i64,
    pub total_bytes: i64,
    pub records: i64,
    pub records_by_type: Vec<(String, i64)>,
    pub warnings: i64,
    pub warnings_by_severity: Vec<(String, i64)>,
    pub duplicate_hashes: i64,
    pub import_runs: i64,
}

pub fn stats(conn: &Connection) -> Result<Stats> {
    let mut s = Stats::default();
    s.source_files =
        conn.query_row("SELECT COUNT(*) FROM source_files", [], |r| r.get(0))?;
    s.total_bytes = conn
        .query_row("SELECT COALESCE(SUM(size_bytes),0) FROM source_files", [], |r| {
            r.get(0)
        })?;
    s.records = conn.query_row("SELECT COUNT(*) FROM records", [], |r| r.get(0))?;

    let mut stmt =
        conn.prepare("SELECT record_type, COUNT(*) FROM records GROUP BY record_type ORDER BY 2 DESC")?;
    s.records_by_type = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;

    s.warnings = conn.query_row("SELECT COUNT(*) FROM warnings", [], |r| r.get(0))?;
    let mut stmt = conn.prepare(
        "SELECT severity, COUNT(*) FROM warnings GROUP BY severity ORDER BY 2 DESC",
    )?;
    s.warnings_by_severity = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;

    s.duplicate_hashes = conn.query_row(
        "SELECT COUNT(*) FROM (SELECT sha256 FROM source_files GROUP BY sha256 HAVING COUNT(*) > 1)",
        [],
        |r| r.get(0),
    )?;
    s.import_runs = conn.query_row("SELECT COUNT(*) FROM import_runs", [], |r| r.get(0))?;
    Ok(s)
}

// ----- search -----

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub record: Record,
    pub snippet: String,
    pub source_path: String,
    pub sha256: String,
}

pub fn search_fts(conn: &Connection, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    if query.trim().is_empty() {
        return Err(AppError::Other("search query is empty".into()));
    }
    let mut stmt = conn.prepare(
        "SELECT r.id, r.source_file_id, r.record_type, r.timestamp, r.timestamp_source,
                r.timestamp_confidence, r.actor, r.recipient, r.title, r.body, r.source_locator,
                r.metadata_json,
                snippet(records_fts, 1, '[', ']', '…', 12) as snip,
                sf.original_path, sf.sha256
         FROM records_fts
         JOIN records r ON r.id = records_fts.rowid
         JOIN source_files sf ON sf.id = r.source_file_id
         WHERE records_fts MATCH ?1
         ORDER BY rank
         LIMIT ?2",
    )?;
    let rows = stmt
        .query_map(params![query, limit as i64], |row| {
            let record = Record {
                id: row.get(0)?,
                source_file_id: row.get(1)?,
                record_type: row.get(2)?,
                timestamp: row.get(3)?,
                timestamp_source: row.get(4)?,
                timestamp_confidence: row.get(5)?,
                actor: row.get(6)?,
                recipient: row.get(7)?,
                title: row.get(8)?,
                body: row.get(9)?,
                source_locator: row.get(10)?,
                metadata_json: row.get(11)?,
            };
            Ok(SearchHit {
                record,
                snippet: row.get(12)?,
                source_path: row.get(13)?,
                sha256: row.get(14)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}
