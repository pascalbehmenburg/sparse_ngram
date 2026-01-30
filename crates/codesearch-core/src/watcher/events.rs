//! File change events

use std::path::PathBuf;

/// Kind of file change
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileChangeKind {
    Created,
    Modified,
    Deleted,
    Renamed,
}

/// A file change event
#[derive(Debug, Clone)]
pub struct FileChange {
    pub path: PathBuf,
    pub kind: FileChangeKind,
    pub old_path: Option<PathBuf>, // For renames
}

impl FileChange {
    pub fn created(path: PathBuf) -> Self {
        Self {
            path,
            kind: FileChangeKind::Created,
            old_path: None,
        }
    }

    pub fn modified(path: PathBuf) -> Self {
        Self {
            path,
            kind: FileChangeKind::Modified,
            old_path: None,
        }
    }

    pub fn deleted(path: PathBuf) -> Self {
        Self {
            path,
            kind: FileChangeKind::Deleted,
            old_path: None,
        }
    }

    pub fn renamed(old_path: PathBuf, new_path: PathBuf) -> Self {
        Self {
            path: new_path,
            kind: FileChangeKind::Renamed,
            old_path: Some(old_path),
        }
    }
}
