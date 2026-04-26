use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::errors::{AppError, Result};
use crate::models::APP_VERSION;

const MANIFEST_NAME: &str = "archive.json";
const DB_NAME: &str = "db.sqlite3";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveManifest {
    pub app: String,
    pub schema_version: u32,
    pub created_at: String,
    pub created_by_version: String,
}

#[derive(Debug, Clone)]
pub struct Archive {
    pub root: PathBuf,
}

impl Archive {
    pub fn new<P: AsRef<Path>>(p: P) -> Self {
        Self {
            root: p.as_ref().to_path_buf(),
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join(DB_NAME)
    }

    pub fn manifest_path(&self) -> PathBuf {
        self.root.join(MANIFEST_NAME)
    }

    pub fn objects_dir(&self) -> PathBuf {
        self.root.join("objects")
    }

    pub fn ensure_exists(&self) -> Result<()> {
        if !self.root.exists() {
            return Err(AppError::ArchiveMissing(self.root.display().to_string()));
        }
        if !self.manifest_path().exists() {
            return Err(AppError::ArchiveMissing(self.root.display().to_string()));
        }
        Ok(())
    }

    pub fn init(&self) -> Result<ArchiveManifest> {
        if self.manifest_path().exists() {
            return Err(AppError::ArchiveExists(self.root.display().to_string()));
        }
        std::fs::create_dir_all(&self.root)?;
        std::fs::create_dir_all(self.objects_dir())?;

        let manifest = ArchiveManifest {
            app: "SourceWitness".to_string(),
            schema_version: crate::db::SCHEMA_VERSION,
            created_at: chrono::Utc::now().to_rfc3339(),
            created_by_version: APP_VERSION.to_string(),
        };
        let json = serde_json::to_string_pretty(&manifest)?;
        std::fs::write(self.manifest_path(), json)?;
        Ok(manifest)
    }
}
