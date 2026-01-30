//! Storage layer for the code search engine
//!
//! Provides persistent storage for:
//! - N-gram indices (SSTable format)
//! - File metadata (RocksDB)
//! - Memory-mapped file content

mod metadata;
mod posting;
mod segment;

pub use metadata::{FileMetadata, MetadataStore};
pub use posting::{Posting, PostingList};
pub use segment::{Segment, SegmentBuilder, SegmentId, SegmentManifest};
