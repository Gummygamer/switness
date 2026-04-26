# SourceWitness

**SourceWitness** is a local-first personal evidence archive that turns messy
exports, emails, chats, PDFs, images, and documents into searchable,
source-backed timelines with hashes, warnings, and reproducible evidence
bundles.

The name is intentional:

- **Source** — every record points back to its original file, location,
  parser, and SHA-256 hash.
- **Witness** — the app preserves evidence and shows what the files can
  actually support, including missing media, broken exports, timestamp
  conflicts, duplicates, and incomplete records.

This is **not** an AI chatbot, a cloud backup service, or a generic notes
app. There is no LLM, no remote API, and no telemetry. Everything runs
locally against a SQLite database stored inside the archive directory.

## Install / build

Requires a recent Rust toolchain (tested with Rust 1.85+).

```bash
cargo build --release
# binary: ./target/release/switness
```

The crate is `source-witness`; the CLI binary is `switness`.

## Quick start

```bash
# 1. Create an archive
switness init .sourcewitness

# 2. Import a folder (recursively walks, hashes, parses)
switness import ./exports --archive .sourcewitness

# 3. See what's in there
switness stats    --archive .sourcewitness
switness timeline --archive .sourcewitness --from 2026-01-01 --to 2026-12-31
switness search   "pagamento Bruno fevereiro" --archive .sourcewitness
switness warnings --archive .sourcewitness

# 4. Export a verifiable evidence bundle
switness export --archive .sourcewitness --out ./evidence_export
```

## What the importer does

For every file under the input folder:

1. Computes a SHA-256 hash and stores `original_path`, `sha256`, `size_bytes`,
   and filesystem `modified_at` in `source_files`.
2. If the SHA-256 already exists in the archive, the new path is recorded but
   the file is **not** re-parsed; a `duplicate_file_hash` warning links the
   two locations together.
3. Dispatches to the appropriate parser based on extension (and content
   sniffing for `.txt` files that look like WhatsApp exports):

| Parser | Inputs | Notes |
|---|---|---|
| `whatsapp-txt` | `*.txt` matching WhatsApp shape | iOS-style `[dd/mm/yyyy, HH:MM:SS] Sender: …` and Android-style `dd/mm/yyyy HH:MM - Sender: …`, multi-line bodies, en + pt media markers |
| `mbox-minimal` | `*.mbox`, `*.eml` | RFC-822 splitting on `From `; `From`/`To`/`Subject`/`Date`/text body via `mailparse` |
| `pdf-placeholder` | `*.pdf` | Imports as `pdf_document`. **No text extraction in this build** — emits `pdf_text_not_extracted` warning |
| `media-fs-mtime` | jpg/png/mp4/mov/… | Records `image` / `video` with filesystem mtime as low-confidence timestamp |
| `text-document` | `*.txt`/`*.md`/`*.log`/`*.csv` | First 200k chars indexed |
| `generic-file` | anything else | Source file is hashed and registered, no record |

Per-file failures **never abort** the import. They are recorded as
`parser_failed` warnings against the offending source file.

## Timeline & search

- The timeline orders records by `timestamp ASC`, with records that have no
  timestamp listed at the end.
- Each timeline item includes timestamp, timestamp source
  (`whatsapp_header`, `email_date_header`, `filesystem_modified_at`, …),
  confidence (`high`/`medium`/`low`/`none`), record type, actor/title, body
  preview, source file path, SHA-256, source locator (line/message/page),
  and warning count.
- Search uses SQLite **FTS5** with `unicode61 remove_diacritics 2`, so
  Portuguese queries like `pagamento` will match `pagamentó` (etc.). Every
  hit comes with the source path and hash.

## Warning types

| Type | Meaning |
|---|---|
| `duplicate_file_hash` | Two files have identical SHA-256 in different paths |
| `parser_failed` | A parser threw an unrecoverable error on this file |
| `partial_parse` | The parser produced some output but flagged missing pieces |
| `whatsapp_media_omitted` | Message contains `<Media omitted>` / `<Mídia oculta>` etc. |
| `referenced_media_missing` | Message references a filename not present in the import |
| `pdf_text_not_extracted` | PDF imported but text layer was not extracted |
| `timestamp_missing` | Record has no parseable timestamp |
| `timestamp_low_confidence` | Timestamp came from filesystem mtime, not embedded metadata |
| `email_attachment_not_extracted` | Email has attachments but this build does not extract them |
| `malformed_line` | WhatsApp lines didn't match any header pattern |

## Evidence export bundle

`switness export --archive <archive> --out <out>` produces:

```
out/
  index.html         entry page with counts and links
  timeline.html      chronological evidence table with hashes
  warnings.html      severity-coded warnings table
  records.csv        all timeline records, CSV
  source_files.csv   one row per imported file
  hashes.csv         sha256, size_bytes, original_path
  metadata.json      app version, export time, archive path, filters used
  originals/         (unless --no-originals) hardlink/copy of every source
                     file, bucketed under its sha256 prefix
```

Two reasons this exists: the CSVs are easy to diff or feed into other tools,
and the `originals/` directory is a content-addressed copy that lets a third
party re-verify every hash referenced in `timeline.html`.

## Schema

SQLite tables:

- `source_files(id, original_path, stored_path, sha256, size_bytes, modified_at,
  imported_at, parser_name, parser_version, parse_status, mime_guess,
  metadata_json)`
- `records(id, source_file_id, record_type, timestamp, timestamp_source,
  timestamp_confidence, actor, recipient, title, body, source_locator,
  metadata_json)`
- `warnings(id, source_file_id, record_id, warning_type, severity, message,
  evidence_json)`
- `import_runs(id, started_at, finished_at, input_folder, app_version, status,
  summary_json)`
- `records_fts` — FTS5 virtual table over `records.title` + `records.body`,
  kept in sync via triggers.

Schema versioning is tracked via `PRAGMA user_version`; migrations live in
`src/db.rs`.

## Layout

```
src/
  main.rs           CLI entry
  cli.rs            clap derive definitions
  archive.rs        archive directory + manifest
  db.rs             schema, migrations, CRUD, FTS5 search
  hashing.rs        SHA-256 helper
  models.rs         shared types and warning_type constants
  errors.rs         AppError / Result
  import/
    mod.rs          walk, dispatch, dedup, summary
    generic.rs      text + generic-file fallback
    whatsapp.rs     WhatsApp .txt parser
    mbox.rs         mbox / eml parser
    pdf.rs          PDF placeholder
    media.rs        image/video filesystem-mtime importer
  search.rs         FTS5 search command
  timeline.rs       timeline collection and rendering
  warnings.rs       warnings command
  export.rs         CSV + HTML + originals export
tests/
  integration.rs    end-to-end test against the library
  fixtures/         WhatsApp / email / text fixtures
```

## Privacy & non-goals

- **No cloud, no LLM, no telemetry.** The app does not import any cloud
  SDK, does not call out to any external API, and does not modify the
  original files on disk.
- The archive stores its own SQLite database under `<archive>/db.sqlite3`
  next to a small `archive.json` manifest. With `--copy-originals` the
  archive can also keep a content-addressed copy under `<archive>/objects/`
  (planned; not yet enabled by default).
- The MVP intentionally does not do: chatbot, semantic / vector search,
  cloud sync, mobile app, browser extension, live Gmail/Google/WhatsApp
  login, automatic legal advice, OCR. **The exported timeline is not a
  legal document by itself**; it is a faithful, hash-linked report of what
  the input files actually contain, with explicit warnings where the
  evidence is incomplete.

## Current limitations

- **PDF text is not extracted.** PDFs are still imported, hashed, and listed
  on the timeline, but every PDF gets a `pdf_text_not_extracted` warning.
- **Email attachments are not extracted.** The MIME tree is inspected; if
  attachments exist, an `email_attachment_not_extracted` warning is emitted.
- **EXIF and embedded media metadata** are not parsed; image/video timestamps
  fall back to filesystem mtime with low confidence.
- **No content-addressed copies yet.** `--copy-originals` on `import` is
  accepted but the file is not yet copied into `<archive>/objects/`. The
  `export` command does copy originals into the bundle.

These are the natural next milestones; everything else in the spec is wired
up and tested.

## Running the tests

```bash
cargo test
```

Runs the WhatsApp/mbox/hashing unit tests and an end-to-end integration test
that imports a fixture folder, asserts on stats / timeline / search /
warnings, and verifies the evidence bundle.
