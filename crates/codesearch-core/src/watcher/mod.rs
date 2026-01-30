//! File system watching for incremental indexing

mod events;
mod handler;

pub use events::{FileChange, FileChangeKind};
pub use handler::FileWatcher;
