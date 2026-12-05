//! Real filesystem [`AttachmentStorage`] implementation. Mirrors
//! `namphar_vc_voice::adapters`' DI pattern: `crates/messaging`'s business
//! logic stays testable against an in-memory fake, while this is the one
//! implementation actually wired into the running server.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use namphar_vc_messaging::AttachmentStorage;

pub struct LocalFsAttachmentStorage {
    dir: PathBuf,
}

impl LocalFsAttachmentStorage {
    /// Ensures `dir` exists (creating it, including parents, if missing) —
    /// matches the config doc's "created on startup if missing" contract
    /// (`crates/config`'s `attachments_dir` field).
    pub async fn new(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        let dir = dir.into();
        tokio::fs::create_dir_all(&dir).await?;
        Ok(Self { dir })
    }
}

#[async_trait]
impl AttachmentStorage for LocalFsAttachmentStorage {
    async fn save(&self, bytes: &[u8], extension: &str) -> std::io::Result<String> {
        // Server-generated filename only — never derived from client input,
        // per the no-path-traversal requirement in
        // `docs/security/security-model.md` §8.
        let file_name = if extension.is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            format!("{}.{extension}", uuid::Uuid::new_v4())
        };
        let path = self.dir.join(&file_name);
        tokio::fs::write(&path, bytes).await?;
        Ok(file_name)
    }

    async fn read(&self, storage_path: &str) -> std::io::Result<Vec<u8>> {
        // `storage_path` is always one of our own server-generated names
        // (never client-supplied), but guard against a bare filename escaping
        // `self.dir` regardless, in case a future caller ever changes that.
        let name = Path::new(storage_path)
            .file_name()
            .ok_or_else(|| std::io::Error::other("invalid storage path"))?;
        tokio::fs::read(self.dir.join(name)).await
    }
}
