//! Code Search Engine Core Library
//!
//! High-performance code search engine built on the sparse n-gram algorithm.
//! Supports incremental indexing, cached indices, and efficient querying.

pub mod index;
pub mod search;
pub mod storage;
pub mod util;
pub mod watcher;

use thiserror::Error;

/// Core error type for the code search engine
#[derive(Error, Debug)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Storage error: {0}")]
    Storage(String),

    #[error("Index error: {0}")]
    Index(String),

    #[error("Search error: {0}")]
    Search(String),

    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("RocksDB error: {0}")]
    RocksDb(#[from] rocksdb::Error),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Configuration for the code search engine
#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct Config {
    pub index: IndexConfig,
    pub watcher: WatcherConfig,
    pub search: SearchConfig,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct IndexConfig {
    /// Path to store index files
    pub path: String,
    /// Maximum segment size in bytes before triggering a new segment
    pub max_segment_size: usize,
    /// Number of segments at a level before triggering compaction
    pub compaction_threshold: usize,
    /// False positive rate for bloom filters
    pub bloom_filter_fp_rate: f64,
    /// Glob patterns to ignore when indexing
    #[serde(default)]
    pub ignore_patterns: Vec<String>,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct WatcherConfig {
    /// Debounce interval in milliseconds
    pub debounce_ms: u64,
    /// Glob patterns to ignore
    pub ignore_patterns: Vec<String>,
    /// Maximum file size to index in bytes
    pub max_file_size: usize,
}

#[derive(Debug, Clone, serde::Deserialize, serde::Serialize)]
pub struct SearchConfig {
    /// Maximum number of results to return
    pub max_results: usize,
    /// Search timeout in milliseconds
    pub timeout_ms: u64,
    /// Number of context lines around matches
    pub context_lines: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            index: IndexConfig::default(),
            watcher: WatcherConfig::default(),
            search: SearchConfig::default(),
        }
    }
}

impl Default for IndexConfig {
    fn default() -> Self {
        Self {
            path: "~/.codesearch/index".into(),
            max_segment_size: 64 * 1024 * 1024, // 64 MB
            compaction_threshold: 4,
            bloom_filter_fp_rate: 0.01,
            ignore_patterns: vec![
                "**/node_modules/**".into(),
                "**/target/**".into(),
                "**/.git/**".into(),
                "**/*.min.js".into(),
            ],
        }
    }
}

impl Default for WatcherConfig {
    fn default() -> Self {
        Self {
            debounce_ms: 100,
            ignore_patterns: vec![
                "**/node_modules/**".into(),
                "**/target/**".into(),
                "**/.git/**".into(),
                "**/*.min.js".into(),
            ],
            max_file_size: 10 * 1024 * 1024, // 10 MB
        }
    }
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            max_results: 1000,
            timeout_ms: 5000,
            context_lines: 3,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert_eq!(config.index.max_segment_size, 64 * 1024 * 1024);
        assert_eq!(config.watcher.debounce_ms, 100);
        assert_eq!(config.search.max_results, 1000);
    }
}
