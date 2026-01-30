//! Index manager for coordinating indexing and searching

use crate::index::{IndexBuilder, IndexReader};
use crate::{Config, Result};
use std::path::Path;
use std::sync::{Arc, RwLock};

/// Manages the search index lifecycle
pub struct IndexManager {
    config: Config,
    reader: Arc<RwLock<IndexReader>>,
}

impl IndexManager {
    /// Create a new index manager
    pub fn new<P: AsRef<Path>>(index_path: P, config: Config) -> Result<Self> {
        let index_path = index_path.as_ref();
        std::fs::create_dir_all(index_path)?;

        let reader = IndexReader::open(index_path, config.index.clone())?;

        Ok(Self {
            config,
            reader: Arc::new(RwLock::new(reader)),
        })
    }

    /// Get a reference to the index reader
    pub fn reader(&self) -> Arc<RwLock<IndexReader>> {
        Arc::clone(&self.reader)
    }

    /// Index a directory
    pub fn index_directory<P: AsRef<Path>>(
        &self,
        source_path: P,
    ) -> Result<crate::index::builder::IndexStats> {
        let index_path = self.expand_path(&self.config.index.path);
        let mut builder = IndexBuilder::new(&index_path, self.config.index.clone())?;

        let stats = builder.index_directory(source_path)?;

        // Reload reader to pick up new segments
        self.reader.write().unwrap().reload()?;

        Ok(stats)
    }

    /// Index a single file
    pub fn index_file<P: AsRef<Path>>(&self, file_path: P) -> Result<bool> {
        let index_path = self.expand_path(&self.config.index.path);
        let mut builder = IndexBuilder::new(&index_path, self.config.index.clone())?;

        let changed = builder.index_file(file_path)?;
        builder.flush()?;

        if changed {
            self.reader.write().unwrap().reload()?;
        }

        Ok(changed)
    }

    /// Get index statistics
    pub fn stats(&self) -> IndexStats {
        let reader = self.reader.read().unwrap();
        IndexStats {
            segment_count: reader.segment_count(),
            total_ngrams: reader.total_ngrams(),
        }
    }

    fn expand_path(&self, path: &str) -> String {
        if path.starts_with("~/") {
            if let Some(home) = dirs_home() {
                return path.replacen("~", &home, 1);
            }
        }
        path.to_string()
    }
}

/// Statistics about the index
#[derive(Debug, Clone)]
pub struct IndexStats {
    pub segment_count: usize,
    pub total_ngrams: u64,
}

fn dirs_home() -> Option<String> {
    std::env::var("HOME").ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_index_manager() {
        let tmp = TempDir::new().unwrap();
        let index_path = tmp.path().join("index");

        let mut config = Config::default();
        config.index.path = index_path.to_string_lossy().to_string();

        let manager = IndexManager::new(&index_path, config).unwrap();
        let stats = manager.stats();

        assert_eq!(stats.segment_count, 0);
        assert_eq!(stats.total_ngrams, 0);
    }
}
