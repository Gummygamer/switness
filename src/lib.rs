//! SourceWitness library crate.
//!
//! The CLI binary in `src/main.rs` is a thin wrapper around the modules
//! exposed here. Tests and any future Tauri UI are expected to depend on this
//! library, not on the binary.

pub mod archive;
pub mod cli;
pub mod db;
pub mod errors;
pub mod export;
pub mod hashing;
pub mod import;
pub mod models;
pub mod search;
pub mod timeline;
pub mod warnings;
