//! Real filesystem [`AvatarStorage`] implementation. Mirrors
//! `attachment_storage.rs`'s DI pattern: `crates/users`' business logic
//! stays testable against an in-memory fake, while this is the one
//! implementation actually wired into the running server.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use namphar_vc_users::AvatarStorage;

pub struct LocalFsAvatarStorage {
    dir: PathBuf,
}

impl LocalFsAvatarStorage {
    /// Ensures `dir` exists (creating it, including parents, if missing) —
    /// matches the config doc's "created on startup if missing" contract
    /// (`crates/config`'s `avatars_dir` field).
    pub async fn new(dir: impl Into<PathBuf>) -> std::io::Result<Self> {
        let dir = dir.into();
        tokio::fs::create_dir_all(&dir).await?;
        Ok(Self { dir })
    }
}

#[async_trait]
impl AvatarStorage for LocalFsAvatarStorage {
    async fn save(&self, bytes: &[u8], extension: &str) -> std::io::Result<String> {
        // Server-generated filename only — never derived from client input,
        // per the no-path-traversal requirement in
        // `docs/security/security-model.md` §8.
        let file_name = format!("{}.{extension}", uuid::Uuid::new_v4());
        let path = self.dir.join(&file_name);
        tokio::fs::write(&path, bytes).await?;
        Ok(file_name)
    }

    async fn read(&self, file_name: &str) -> std::io::Result<Vec<u8>> {
        // `file_name` is always one of our own server-generated names (never
        // client-supplied), but guard against a bare filename escaping
        // `self.dir` regardless, in case a future caller ever changes that.
        let name = Path::new(file_name)
            .file_name()
            .ok_or_else(|| std::io::Error::other("invalid file name"))?;
        tokio::fs::read(self.dir.join(name)).await
    }
}
