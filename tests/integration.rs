//! End-to-end integration test for SourceWitness.
//!
//! Drives the library directly (not the CLI binary) to keep the test fast and
//! deterministic. Builds a small input folder of WhatsApp / mbox / text /
//! duplicate fixtures, imports it, and asserts on stats, search, timeline,
//! warnings, and export output.

use std::path::Path;

use source_witness::archive::Archive;
use source_witness::db;
use source_witness::export;
use source_witness::import;
use source_witness::timeline;

fn copy_fixture(dst_root: &Path, rel: &str) {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(rel);
    let dst = dst_root.join(rel);
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::copy(&src, &dst).expect("copy fixture");
}

#[test]
fn end_to_end_import_search_timeline_export() {
    let tmp = tempfile::tempdir().unwrap();
    let archive_dir = tmp.path().join("archive");
    let input_dir = tmp.path().join("input");

    // Stage fixtures.
    std::fs::create_dir_all(&input_dir).unwrap();
    copy_fixture(&input_dir, "whatsapp/chat_pt_ios.txt");
    copy_fixture(&input_dir, "whatsapp/chat_android.txt");
    copy_fixture(&input_dir, "whatsapp/chat_malformed.txt");
    copy_fixture(&input_dir, "email/sample.mbox");
    copy_fixture(&input_dir, "docs/notes.txt");
    copy_fixture(&input_dir, "docs/notes_dup.txt"); // duplicate hash

    // 1. init
    let archive = Archive::new(&archive_dir);
    archive.init().expect("init");
    db::open_for_init(&archive.db_path()).expect("schema");

    // 2. import
    let summary = import::run_import(&archive, &input_dir, false).expect("import");
    assert!(summary.files_seen >= 6);
    assert!(summary.records_created >= 5);

    // 3. stats
    let conn = db::open(&archive).unwrap();
    let stats = db::stats(&conn).unwrap();
    assert!(stats.source_files >= 6, "stats={stats:?}");
    assert!(stats.duplicate_hashes >= 1, "expected dup hashes; stats={stats:?}");
    let has_whatsapp = stats
        .records_by_type
        .iter()
        .any(|(k, n)| k == "whatsapp_message" && *n > 0);
    assert!(has_whatsapp, "no whatsapp records; stats={stats:?}");
    let has_email = stats
        .records_by_type
        .iter()
        .any(|(k, n)| k == "email" && *n > 0);
    assert!(has_email, "no email records; stats={stats:?}");

    // 4. FTS search — should find Portuguese content with diacritic-folded query.
    let hits = db::search_fts(&conn, "pagamento", 50).unwrap();
    assert!(!hits.is_empty(), "expected search hits");
    for h in &hits {
        assert!(!h.sha256.is_empty(), "search hit must include sha256");
        assert!(!h.source_path.is_empty(), "search hit must include source path");
    }

    // 5. Timeline — items must be ordered by timestamp ascending.
    let items =
        timeline::collect_timeline(&conn, None, None, usize::MAX).expect("timeline");
    let timestamped: Vec<_> = items.iter().filter_map(|i| i.record.timestamp.clone()).collect();
    let mut sorted = timestamped.clone();
    sorted.sort();
    assert_eq!(timestamped, sorted, "timeline not sorted ascending");
    // Every timeline item must point to a real source file with a hash.
    for it in &items {
        assert!(!it.source_path.is_empty());
    }

    // 6. Warnings — duplicate file detection should have fired.
    let warnings = db::list_warnings(&conn).unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.warning_type == "duplicate_file_hash"),
        "expected duplicate_file_hash warning; got {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.warning_type == "whatsapp_media_omitted"),
        "expected whatsapp_media_omitted warning"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.warning_type == "referenced_media_missing"),
        "expected referenced_media_missing for missing 00001234-PHOTO.jpg"
    );

    // 7. Export evidence bundle.
    let out_dir = tmp.path().join("export");
    export::cmd_export(&archive, &out_dir, None, None, false).expect("export");
    for f in [
        "index.html",
        "timeline.html",
        "warnings.html",
        "records.csv",
        "source_files.csv",
        "hashes.csv",
        "metadata.json",
    ] {
        let p = out_dir.join(f);
        assert!(p.exists(), "missing export artifact: {}", p.display());
        let meta = std::fs::metadata(&p).unwrap();
        assert!(meta.len() > 0, "empty export artifact: {}", p.display());
    }

    // metadata.json should mention SourceWitness and an exported_at timestamp.
    let manifest = std::fs::read_to_string(out_dir.join("metadata.json")).unwrap();
    assert!(manifest.contains("\"app\": \"SourceWitness\""), "manifest: {manifest}");
    assert!(manifest.contains("exported_at"));

    // hashes.csv first column should be the sha256.
    let hashes = std::fs::read_to_string(out_dir.join("hashes.csv")).unwrap();
    let mut data_lines = hashes.lines().skip(1);
    let first = data_lines.next().expect("at least one source file");
    let sha = first.split(',').next().unwrap();
    assert_eq!(sha.len(), 64, "expected sha256 hex; got {sha}");
}
