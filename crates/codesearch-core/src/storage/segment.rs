//! Index segment storage (SSTable-like format)

use super::PostingList;
use crate::{Error, Result};
use memmap2::Mmap;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// Unique identifier for a segment
pub type SegmentId = u64;

/// Magic bytes for segment file format
const SEGMENT_MAGIC: [u8; 4] = *b"CSEG";
const SEGMENT_VERSION: u16 = 1;

/// Metadata about a segment
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SegmentManifest {
    pub id: SegmentId,
    pub created_at: u64,
    pub file_count: u32,
    pub ngram_count: u64,
    pub min_ngram_hash: u32,
    pub max_ngram_hash: u32,
    pub size_bytes: u64,
    pub level: u8, // LSM tree level
}

/// A read-only segment backed by a memory-mapped file
pub struct Segment {
    manifest: SegmentManifest,
    #[allow(dead_code)]
    mmap: Mmap,
    index: BTreeMap<u32, (u64, u32)>, // ngram_hash -> (offset, length)
}

impl Segment {
    /// Open an existing segment file
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let file = File::open(path.as_ref())?;
        let mmap = unsafe { Mmap::map(&file)? };

        // Validate header
        if mmap.len() < 16 {
            return Err(Error::Storage("Segment file too small".into()));
        }

        if &mmap[0..4] != SEGMENT_MAGIC {
            return Err(Error::Storage("Invalid segment magic bytes".into()));
        }

        let version = u16::from_le_bytes([mmap[4], mmap[5]]);
        if version != SEGMENT_VERSION {
            return Err(Error::Storage(format!(
                "Unsupported segment version: {}",
                version
            )));
        }

        // Read footer to get index offset
        let footer_start = mmap.len() - 12;
        let index_offset =
            u64::from_le_bytes(mmap[footer_start..footer_start + 8].try_into().unwrap()) as usize;

        // Parse index entries
        let mut index = BTreeMap::new();
        let mut pos = index_offset;
        while pos < footer_start {
            if pos + 16 > footer_start {
                break;
            }
            let ngram_hash = u32::from_le_bytes(mmap[pos..pos + 4].try_into().unwrap());
            let offset = u64::from_le_bytes(mmap[pos + 4..pos + 12].try_into().unwrap());
            let length = u32::from_le_bytes(mmap[pos + 12..pos + 16].try_into().unwrap());
            index.insert(ngram_hash, (offset, length));
            pos += 16;
        }

        // Build manifest from file metadata
        let manifest = SegmentManifest {
            id: Self::id_from_path(path.as_ref()),
            created_at: std::fs::metadata(path.as_ref())
                .and_then(|m| m.created())
                .map(|t| {
                    t.duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs())
                        .unwrap_or(0)
                })
                .unwrap_or(0),
            file_count: 0, // Would need to scan posting lists
            ngram_count: index.len() as u64,
            min_ngram_hash: index.keys().next().copied().unwrap_or(0),
            max_ngram_hash: index.keys().last().copied().unwrap_or(0),
            size_bytes: mmap.len() as u64,
            level: 0,
        };

        Ok(Self {
            manifest,
            mmap,
            index,
        })
    }

    /// Get the segment manifest
    pub fn manifest(&self) -> &SegmentManifest {
        &self.manifest
    }

    /// Look up a posting list by ngram hash
    pub fn get(&self, ngram_hash: u32) -> Option<PostingList> {
        let (offset, length) = self.index.get(&ngram_hash)?;
        let start = *offset as usize;
        let end = start + *length as usize;

        if end > self.mmap.len() {
            return None;
        }

        PostingList::decode(&self.mmap[start..end])
    }

    /// Check if this segment might contain the given ngram (bloom filter would go here)
    pub fn may_contain(&self, ngram_hash: u32) -> bool {
        ngram_hash >= self.manifest.min_ngram_hash
            && ngram_hash <= self.manifest.max_ngram_hash
    }

    /// Get all ngram hashes in this segment
    pub fn ngram_hashes(&self) -> impl Iterator<Item = u32> + '_ {
        self.index.keys().copied()
    }

    fn id_from_path(path: &Path) -> SegmentId {
        path.file_stem()
            .and_then(|s| s.to_str())
            .and_then(|s| s.strip_prefix("segment_"))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }
}

/// Builder for creating new segments
pub struct SegmentBuilder {
    path: PathBuf,
    entries: BTreeMap<u32, PostingList>,
    level: u8,
}

impl SegmentBuilder {
    /// Create a new segment builder
    pub fn new<P: AsRef<Path>>(path: P, segment_id: SegmentId, level: u8) -> Self {
        let mut path = path.as_ref().to_path_buf();
        path.push(format!("segment_{}.cseg", segment_id));

        Self {
            path,
            entries: BTreeMap::new(),
            level,
        }
    }

    /// Add a posting list for an ngram
    pub fn add(&mut self, ngram_hash: u32, posting_list: PostingList) {
        self.entries
            .entry(ngram_hash)
            .and_modify(|existing| existing.merge(&posting_list))
            .or_insert(posting_list);
    }

    /// Build and write the segment to disk
    pub fn build(self) -> Result<SegmentManifest> {
        let file = File::create(&self.path)?;
        let mut writer = BufWriter::new(file);

        // Write header
        writer.write_all(&SEGMENT_MAGIC)?;
        writer.write_all(&SEGMENT_VERSION.to_le_bytes())?;
        writer.write_all(&[0u8; 2])?; // flags (reserved)

        // Track data section offset (after 8-byte header)
        let data_start = 8u64;
        let mut current_offset = data_start;

        // Index entries: (ngram_hash, offset, length)
        let mut index_entries = Vec::with_capacity(self.entries.len());

        // Write posting lists
        for (ngram_hash, posting_list) in &self.entries {
            let encoded = posting_list.encode();
            writer.write_all(&encoded)?;
            index_entries.push((*ngram_hash, current_offset, encoded.len() as u32));
            current_offset += encoded.len() as u64;
        }

        // Write index
        let index_offset = current_offset;
        for (ngram_hash, offset, length) in &index_entries {
            writer.write_all(&ngram_hash.to_le_bytes())?;
            writer.write_all(&offset.to_le_bytes())?;
            writer.write_all(&length.to_le_bytes())?;
        }

        // Write footer
        writer.write_all(&index_offset.to_le_bytes())?;
        writer.write_all(&[0u8; 4])?; // checksum placeholder

        writer.flush()?;

        let size_bytes = std::fs::metadata(&self.path)?.len();
        let min_hash = self.entries.keys().next().copied().unwrap_or(0);
        let max_hash = self.entries.keys().last().copied().unwrap_or(0);

        Ok(SegmentManifest {
            id: Segment::id_from_path(&self.path),
            created_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0),
            file_count: 0, // Would need to track unique files
            ngram_count: self.entries.len() as u64,
            min_ngram_hash: min_hash,
            max_ngram_hash: max_hash,
            size_bytes,
            level: self.level,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Posting;
    use tempfile::TempDir;

    #[test]
    fn test_segment_roundtrip() {
        let tmp = TempDir::new().unwrap();

        // Build segment
        let mut builder = SegmentBuilder::new(tmp.path(), 1, 0);

        let mut list1 = PostingList::new();
        list1.push(Posting::new(1, 10));
        list1.push(Posting::new(1, 50));
        builder.add(12345, list1);

        let mut list2 = PostingList::new();
        list2.push(Posting::new(2, 20));
        builder.add(67890, list2);

        let manifest = builder.build().unwrap();
        assert_eq!(manifest.ngram_count, 2);

        // Read segment
        let segment = Segment::open(tmp.path().join("segment_1.cseg")).unwrap();

        let retrieved = segment.get(12345).unwrap();
        assert_eq!(retrieved.len(), 2);

        let retrieved2 = segment.get(67890).unwrap();
        assert_eq!(retrieved2.len(), 1);

        assert!(segment.get(99999).is_none());
    }
}
