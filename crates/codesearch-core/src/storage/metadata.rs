//! File metadata storage using RocksDB

use crate::util::ContentHash;
use crate::{Error, Result};
use rocksdb::{Options, DB};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Metadata about an indexed file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileMetadata {
    /// Unique file ID for this file
    pub file_id: u32,
    /// Full path to the file
    pub path: String,
    /// Content hash for change detection
    pub content_hash: ContentHash,
    /// File size in bytes
    pub size: u64,
    /// Last modified timestamp (Unix epoch)
    pub modified_at: u64,
    /// When the file was last indexed (Unix epoch)
    pub indexed_at: u64,
    /// Detected programming language
    pub language: Option<String>,
    /// Segment IDs that contain entries for this file
    pub segment_ids: Vec<u64>,
}

impl FileMetadata {
    /// Create a new file metadata entry
    pub fn new(file_id: u32, path: String, content_hash: ContentHash) -> Self {
        Self {
            file_id,
            path,
            content_hash,
            size: 0,
            modified_at: 0,
            indexed_at: 0,
            language: None,
            segment_ids: Vec::new(),
        }
    }
}

/// Persistent store for file metadata using RocksDB
pub struct MetadataStore {
    db: DB,
    next_file_id: std::sync::atomic::AtomicU32,
}

impl MetadataStore {
    /// Open or create a metadata store at the given path
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let mut opts = Options::default();
        opts.create_if_missing(true);
        opts.set_compression_type(rocksdb::DBCompressionType::Lz4);

        let db = DB::open(&opts, path)?;

        // Load the next file ID from the database
        let next_id = db
            .get(b"__next_file_id__")
            .map_err(|e| Error::Storage(e.to_string()))?
            .map(|bytes| {
                let arr: [u8; 4] = bytes.as_slice().try_into().unwrap_or([0; 4]);
                u32::from_le_bytes(arr)
            })
            .unwrap_or(1);

        Ok(Self {
            db,
            next_file_id: std::sync::atomic::AtomicU32::new(next_id),
        })
    }

    /// Allocate a new file ID
    pub fn next_file_id(&self) -> u32 {
        let id = self
            .next_file_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // Persist the next ID
        let _ = self
            .db
            .put(b"__next_file_id__", (id + 1).to_le_bytes());
        id
    }

    /// Get file metadata by path
    pub fn get_by_path(&self, path: &str) -> Result<Option<FileMetadata>> {
        let key = Self::path_key(path);
        match self.db.get(&key)? {
            Some(bytes) => {
                let meta = serde_json::from_slice(&bytes)?;
                Ok(Some(meta))
            }
            None => Ok(None),
        }
    }

    /// Get file metadata by file ID
    pub fn get_by_id(&self, file_id: u32) -> Result<Option<FileMetadata>> {
        let key = Self::id_key(file_id);
        match self.db.get(&key)? {
            Some(path_bytes) => {
                let path = String::from_utf8_lossy(&path_bytes);
                self.get_by_path(&path)
            }
            None => Ok(None),
        }
    }

    /// Insert or update file metadata
    pub fn put(&self, metadata: &FileMetadata) -> Result<()> {
        let path_key = Self::path_key(&metadata.path);
        let id_key = Self::id_key(metadata.file_id);
        let bytes = serde_json::to_vec(metadata)?;

        // Store both mappings
        self.db.put(&path_key, &bytes)?;
        self.db.put(&id_key, metadata.path.as_bytes())?;

        Ok(())
    }

    /// Delete file metadata
    pub fn delete(&self, path: &str) -> Result<Option<FileMetadata>> {
        let meta = self.get_by_path(path)?;
        if let Some(ref m) = meta {
            let path_key = Self::path_key(path);
            let id_key = Self::id_key(m.file_id);
            self.db.delete(&path_key)?;
            self.db.delete(&id_key)?;
        }
        Ok(meta)
    }

    /// Check if a file has changed based on content hash
    pub fn has_changed(&self, path: &str, content_hash: &ContentHash) -> Result<bool> {
        match self.get_by_path(path)? {
            Some(meta) => Ok(&meta.content_hash != content_hash),
            None => Ok(true), // New file
        }
    }

    /// Iterate over all file metadata
    pub fn iter(&self) -> impl Iterator<Item = Result<FileMetadata>> + '_ {
        self.db.prefix_iterator(b"path:").map(|result| {
            let (_, value) = result.map_err(|e| Error::Storage(e.to_string()))?;
            serde_json::from_slice(&value).map_err(Error::from)
        })
    }

    fn path_key(path: &str) -> Vec<u8> {
        let mut key = b"path:".to_vec();
        key.extend_from_slice(path.as_bytes());
        key
    }

    fn id_key(file_id: u32) -> Vec<u8> {
        let mut key = b"id:".to_vec();
        key.extend_from_slice(&file_id.to_le_bytes());
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_metadata_store() {
        let tmp = TempDir::new().unwrap();
        let store = MetadataStore::open(tmp.path()).unwrap();

        let hash = ContentHash::from_bytes(b"test content");
        let mut meta = FileMetadata::new(store.next_file_id(), "/test/file.rs".into(), hash);
        meta.size = 1024;

        store.put(&meta).unwrap();

        let retrieved = store.get_by_path("/test/file.rs").unwrap().unwrap();
        assert_eq!(retrieved.path, "/test/file.rs");
        assert_eq!(retrieved.size, 1024);

        let by_id = store.get_by_id(meta.file_id).unwrap().unwrap();
        assert_eq!(by_id.path, meta.path);
    }

    #[test]
    fn test_change_detection() {
        let tmp = TempDir::new().unwrap();
        let store = MetadataStore::open(tmp.path()).unwrap();

        let hash1 = ContentHash::from_bytes(b"content v1");
        let meta = FileMetadata::new(store.next_file_id(), "/test/file.rs".into(), hash1);
        store.put(&meta).unwrap();

        // Same hash - no change
        assert!(!store.has_changed("/test/file.rs", &hash1).unwrap());

        // Different hash - changed
        let hash2 = ContentHash::from_bytes(b"content v2");
        assert!(store.has_changed("/test/file.rs", &hash2).unwrap());

        // New file - always changed
        assert!(store.has_changed("/new/file.rs", &hash1).unwrap());
    }
}
