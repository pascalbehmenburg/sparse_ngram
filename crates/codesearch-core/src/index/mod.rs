//! Index management for the code search engine
//!
//! Provides incremental indexing with LSM-tree style segment management.

mod builder;
mod manager;
mod reader;

pub use builder::IndexBuilder;
pub use manager::IndexManager;
pub use reader::{intersect_posting_lists, IndexReader};
