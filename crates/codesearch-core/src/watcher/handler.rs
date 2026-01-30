//! File watcher implementation

use super::events::FileChange;
use crate::{Result, WatcherConfig};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{new_debouncer, DebounceEventResult, Debouncer, NoCache};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

/// Watches file system for changes and sends events
pub struct FileWatcher {
    #[allow(dead_code)]
    config: WatcherConfig,
    debouncer: Debouncer<RecommendedWatcher, NoCache>,
    receiver: Receiver<FileChange>,
    watched_paths: Vec<PathBuf>,
}

impl FileWatcher {
    /// Create a new file watcher
    pub fn new(config: WatcherConfig) -> Result<Self> {
        let (tx, rx) = channel();

        let debouncer = Self::create_debouncer(&config, tx)?;

        Ok(Self {
            config,
            debouncer,
            receiver: rx,
            watched_paths: Vec::new(),
        })
    }

    /// Start watching a path
    pub fn watch<P: AsRef<Path>>(&mut self, path: P) -> Result<()> {
        let path = path.as_ref().to_path_buf();
        self.debouncer
            .watch(&path, RecursiveMode::Recursive)
            .map_err(|e| crate::Error::Io(std::io::Error::other(e)))?;
        self.watched_paths.push(path);
        Ok(())
    }

    /// Stop watching a path
    pub fn unwatch<P: AsRef<Path>>(&mut self, path: P) -> Result<()> {
        let path = path.as_ref();
        self.debouncer
            .unwatch(path)
            .map_err(|e| crate::Error::Io(std::io::Error::other(e)))?;
        self.watched_paths.retain(|p| p != path);
        Ok(())
    }

    /// Get the next file change (blocking)
    pub fn next(&self) -> Option<FileChange> {
        self.receiver.recv().ok()
    }

    /// Try to get the next file change (non-blocking)
    pub fn try_next(&self) -> Option<FileChange> {
        self.receiver.try_recv().ok()
    }

    /// Get all pending changes
    pub fn drain(&self) -> Vec<FileChange> {
        let mut changes = Vec::new();
        while let Ok(change) = self.receiver.try_recv() {
            changes.push(change);
        }
        changes
    }

    fn create_debouncer(
        config: &WatcherConfig,
        tx: Sender<FileChange>,
    ) -> Result<Debouncer<RecommendedWatcher, NoCache>> {
        let ignore_patterns: Vec<String> = config.ignore_patterns.clone();

        let debouncer = new_debouncer(
            Duration::from_millis(config.debounce_ms),
            None,
            move |result: DebounceEventResult| {
                if let Ok(events) = result {
                    for event in events {
                        let paths: Vec<_> = event
                            .paths
                            .iter()
                            .filter(|p| !Self::should_ignore_path(p, &ignore_patterns))
                            .cloned()
                            .collect();

                        if paths.is_empty() {
                            continue;
                        }

                        let changes = Self::convert_event(event.kind, paths);
                        for change in changes {
                            let _ = tx.send(change);
                        }
                    }
                }
            },
        )
        .map_err(|e| crate::Error::Io(std::io::Error::other(e)))?;

        Ok(debouncer)
    }

    fn should_ignore_path(path: &Path, patterns: &[String]) -> bool {
        let path_str = path.to_string_lossy();

        for pattern in patterns {
            if Self::glob_match(pattern, &path_str) {
                return true;
            }
        }

        false
    }

    fn glob_match(pattern: &str, path: &str) -> bool {
        // Simple glob matching for common patterns
        if pattern.contains("**") {
            let parts: Vec<&str> = pattern.split("**").collect();
            if parts.len() == 2 {
                let start = parts[0].trim_end_matches('/');
                let end = parts[1].trim_start_matches('/');

                let matches_start = start.is_empty() || path.contains(start);
                let matches_end = end.is_empty() || path.contains(end);

                return matches_start && matches_end;
            }
        }

        if pattern.starts_with('*') {
            let suffix = &pattern[1..];
            return path.ends_with(suffix);
        }

        path.contains(pattern)
    }

    fn convert_event(kind: notify::EventKind, paths: Vec<PathBuf>) -> Vec<FileChange> {
        use notify::EventKind::*;

        match kind {
            Create(_) => paths.into_iter().map(FileChange::created).collect(),
            Modify(_) => paths.into_iter().map(FileChange::modified).collect(),
            Remove(_) => paths.into_iter().map(FileChange::deleted).collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::events::FileChangeKind;

    #[test]
    fn test_glob_match() {
        assert!(FileWatcher::glob_match("**/node_modules/**", "/foo/node_modules/bar"));
        assert!(FileWatcher::glob_match("**/.git/**", "/project/.git/config"));
        assert!(FileWatcher::glob_match("*.min.js", "bundle.min.js"));
        assert!(!FileWatcher::glob_match("*.min.js", "bundle.js"));
    }

    #[test]
    fn test_file_change() {
        let change = FileChange::modified(PathBuf::from("/test/file.rs"));
        assert_eq!(change.kind, FileChangeKind::Modified);
        assert!(change.old_path.is_none());

        let rename = FileChange::renamed(
            PathBuf::from("/old/path.rs"),
            PathBuf::from("/new/path.rs"),
        );
        assert_eq!(rename.kind, FileChangeKind::Renamed);
        assert!(rename.old_path.is_some());
    }
}
