use crate::audio::io_error;
use crate::paths::{cover_key, cover_path};
use crate::Cache;
use player_domain::PlayerResult;
use std::path::PathBuf;

impl Cache {
    pub fn cover_file(&self, cover_url: &str, px: u32) -> Option<PathBuf> {
        let path = cover_path(&self.root, &cover_key(cover_url, px), px);
        if path.is_file() {
            self.touch(&path);
            Some(path)
        } else {
            None
        }
    }

    pub fn write_cover(
        &self,
        cover_url: &str,
        px: u32,
        bytes: &[u8],
    ) -> PlayerResult<(String, PathBuf)> {
        let key = cover_key(cover_url, px);
        let path = cover_path(&self.root, &key, px);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(io_error)?;
        }
        std::fs::write(&path, bytes).map_err(io_error)?;
        Ok((key, path))
    }
}
