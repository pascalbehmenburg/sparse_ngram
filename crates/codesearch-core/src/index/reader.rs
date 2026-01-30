//! Index reader for querying the search index

use crate::storage::{MetadataStore, PostingList, Segment};
use crate::{IndexConfig, Result};
use rayon::prelude::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Reader for querying search indices
pub struct IndexReader {
    #[allow(dead_code)]
    config: IndexConfig,
    index_path: PathBuf,
    metadata_store: Arc<MetadataStore>,
    segments: Vec<Arc<Segment>>,
}

impl IndexReader {
    /// Open an index for reading
    pub fn open<P: AsRef<Path>>(index_path: P, config: IndexConfig) -> Result<Self> {
        let index_path = index_path.as_ref().to_path_buf();

        let metadata_path = index_path.join("metadata");
        let metadata_store = Arc::new(MetadataStore::open(&metadata_path)?);

        let segments = Self::load_segments(&index_path)?;

        Ok(Self {
            config,
            index_path,
            metadata_store,
            segments,
        })
    }

    /// Reload segments (call after indexing new files)
    pub fn reload(&mut self) -> Result<()> {
        self.segments = Self::load_segments(&self.index_path)?;
        Ok(())
    }

    /// Look up an ngram across all segments
    pub fn lookup(&self, ngram_hash: u32) -> PostingList {
        let mut result = PostingList::new();

        for segment in &self.segments {
            if segment.may_contain(ngram_hash) {
                if let Some(list) = segment.get(ngram_hash) {
                    result.merge(&list);
                }
            }
        }

        result
    }

    /// Look up an ngram in parallel across all segments
    pub fn lookup_parallel(&self, ngram_hash: u32) -> PostingList {
        let lists: Vec<PostingList> = self
            .segments
            .par_iter()
            .filter(|seg| seg.may_contain(ngram_hash))
            .filter_map(|seg| seg.get(ngram_hash))
            .collect();

        let mut result = PostingList::new();
        for list in lists {
            result.merge(&list);
        }
        result
    }

    /// Get file path by file ID
    pub fn get_file_path(&self, file_id: u32) -> Result<Option<String>> {
        match self.metadata_store.get_by_id(file_id)? {
            Some(meta) => Ok(Some(meta.path)),
            None => Ok(None),
        }
    }

    /// Get metadata store reference
    pub fn metadata(&self) -> &MetadataStore {
        &self.metadata_store
    }

    /// Get the number of loaded segments
    pub fn segment_count(&self) -> usize {
        self.segments.len()
    }

    /// Get total number of indexed ngrams across all segments
    pub fn total_ngrams(&self) -> u64 {
        self.segments.iter().map(|s| s.manifest().ngram_count).sum()
    }

    fn load_segments(index_path: &Path) -> Result<Vec<Arc<Segment>>> {
        let segments_path = index_path.join("segments");
        if !segments_path.exists() {
            return Ok(Vec::new());
        }

        let mut segments = Vec::new();

        for entry in fs::read_dir(&segments_path)? {
            let entry = entry?;
            let path = entry.path();

            if path.extension().is_some_and(|e| e == "cseg") {
                match Segment::open(&path) {
                    Ok(segment) => segments.push(Arc::new(segment)),
                    Err(e) => {
                        tracing::warn!("Failed to load segment {:?}: {}", path, e);
                    }
                }
            }
        }

        // Sort by segment ID for consistent ordering
        segments.sort_by_key(|s| s.manifest().id);

        Ok(segments)
    }
}

/// Intersection of multiple posting lists
pub fn intersect_posting_lists(lists: Vec<PostingList>) -> PostingList {
    if lists.is_empty() {
        return PostingList::new();
    }

    // Sort by size (smallest first for early termination)
    let mut sorted: Vec<_> = lists.into_iter().collect();
    sorted.sort_by_key(|l| l.len());

    let mut result = sorted.remove(0);
    for list in sorted {
        result = result.intersect_by_file(&list);
        if result.is_empty() {
            break;
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Posting;

    #[test]
    fn test_intersect_posting_lists() {
        let mut list1 = PostingList::new();
        list1.push(Posting::new(1, 0));
        list1.push(Posting::new(2, 0));
        list1.push(Posting::new(3, 0));

        let mut list2 = PostingList::new();
        list2.push(Posting::new(2, 0));
        list2.push(Posting::new(3, 0));
        list2.push(Posting::new(4, 0));

        let mut list3 = PostingList::new();
        list3.push(Posting::new(3, 0));
        list3.push(Posting::new(5, 0));

        let result = intersect_posting_lists(vec![list1, list2, list3]);
        assert_eq!(result.len(), 1);
        assert_eq!(result.postings()[0].file_id, 3);
    }
}
