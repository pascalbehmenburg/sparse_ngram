//! Index builder for creating and updating indices

use crate::storage::{FileMetadata, MetadataStore, Posting, PostingList, SegmentBuilder};
use crate::util::ContentHash;
use crate::{IndexConfig, Result};
use sparse_ngram::{NgramBuilder, SparseNgramBuilder};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Builder for creating search indices from source files
pub struct IndexBuilder {
    config: IndexConfig,
    index_path: PathBuf,
    metadata_store: MetadataStore,
    next_segment_id: AtomicU64,
    pending_entries: HashMap<u32, PostingList>,
    pending_size: usize,
}

impl IndexBuilder {
    /// Create a new index builder
    pub fn new<P: AsRef<Path>>(index_path: P, config: IndexConfig) -> Result<Self> {
        let index_path = index_path.as_ref().to_path_buf();
        fs::create_dir_all(&index_path)?;

        let metadata_path = index_path.join("metadata");
        let metadata_store = MetadataStore::open(&metadata_path)?;

        // Find the highest segment ID
        let next_id = Self::find_max_segment_id(&index_path) + 1;

        Ok(Self {
            config,
            index_path,
            metadata_store,
            next_segment_id: AtomicU64::new(next_id),
            pending_entries: HashMap::new(),
            pending_size: 0,
        })
    }

    /// Index a single file
    pub fn index_file<P: AsRef<Path>>(&mut self, path: P) -> Result<bool> {
        let path = path.as_ref();
        let content = fs::read_to_string(path)?;
        let content_hash = ContentHash::from_bytes(content.as_bytes());

        // Check if file has changed
        let path_str = path.to_string_lossy().to_string();
        if !self.metadata_store.has_changed(&path_str, &content_hash)? {
            return Ok(false); // No change
        }

        // Get or create file ID
        let file_id = match self.metadata_store.get_by_path(&path_str)? {
            Some(meta) => meta.file_id,
            None => self.metadata_store.next_file_id(),
        };

        // Generate ngrams and add to pending entries
        // Collect ngrams to a temp vector since closure captures self mutably
        let mut ngram_data: Vec<(u32, u32)> = Vec::new();
        NgramBuilder::build_ngrams(&content, |ngram: &str| {
            let ngram_hash = hash_ngram(ngram);
            let position = ngram.as_ptr() as usize - content.as_ptr() as usize;
            ngram_data.push((ngram_hash, position as u32));
        });

        for (ngram_hash, position) in ngram_data {
            self.pending_entries
                .entry(ngram_hash)
                .or_insert_with(PostingList::new)
                .push(Posting::new(file_id, position));
            self.pending_size += 8; // Approximate size per posting
        }

        // Update metadata
        let meta = fs::metadata(path)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);

        let file_meta = FileMetadata {
            file_id,
            path: path_str,
            content_hash,
            size: meta.len(),
            modified_at: meta
                .modified()
                .map(|t| t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0))
                .unwrap_or(0),
            indexed_at: now,
            language: detect_language(path),
            segment_ids: vec![],
        };
        self.metadata_store.put(&file_meta)?;

        // Flush if pending size exceeds threshold
        if self.pending_size >= self.config.max_segment_size {
            self.flush()?;
        }

        Ok(true)
    }

    /// Index all files in a directory recursively
    pub fn index_directory<P: AsRef<Path>>(&mut self, path: P) -> Result<IndexStats> {
        let mut stats = IndexStats::default();
        self.index_directory_recursive(path.as_ref(), &mut stats)?;
        self.flush()?;
        Ok(stats)
    }

    fn index_directory_recursive(&mut self, path: &Path, stats: &mut IndexStats) -> Result<()> {
        if !path.is_dir() {
            return Ok(());
        }

        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();

            if self.should_ignore(&path) {
                stats.skipped += 1;
                continue;
            }

            if path.is_dir() {
                self.index_directory_recursive(&path, stats)?;
            } else if path.is_file() {
                // Check file size
                let meta = fs::metadata(&path)?;
                if meta.len() > self.config.max_segment_size as u64 {
                    stats.skipped += 1;
                    continue;
                }

                match self.index_file(&path) {
                    Ok(true) => stats.indexed += 1,
                    Ok(false) => stats.unchanged += 1,
                    Err(_) => stats.errors += 1,
                }
            }
        }

        Ok(())
    }

    /// Flush pending entries to a new segment
    pub fn flush(&mut self) -> Result<()> {
        if self.pending_entries.is_empty() {
            return Ok(());
        }

        let segment_id = self.next_segment_id.fetch_add(1, Ordering::SeqCst);
        let segments_path = self.index_path.join("segments");
        fs::create_dir_all(&segments_path)?;

        let mut builder = SegmentBuilder::new(&segments_path, segment_id, 0);
        for (ngram_hash, posting_list) in self.pending_entries.drain() {
            builder.add(ngram_hash, posting_list);
        }
        builder.build()?;

        self.pending_size = 0;
        Ok(())
    }

    fn should_ignore(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy();
        for pattern in &self.config.ignore_patterns {
            if glob_match(pattern, &path_str) {
                return true;
            }
        }
        false
    }

    fn find_max_segment_id(index_path: &Path) -> u64 {
        let segments_path = index_path.join("segments");
        if !segments_path.exists() {
            return 0;
        }

        fs::read_dir(&segments_path)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                e.file_name()
                    .to_str()
                    .and_then(|s| s.strip_prefix("segment_"))
                    .and_then(|s| s.strip_suffix(".cseg"))
                    .and_then(|s| s.parse::<u64>().ok())
            })
            .max()
            .unwrap_or(0)
    }
}

/// Statistics from an indexing operation
#[derive(Debug, Default)]
pub struct IndexStats {
    pub indexed: usize,
    pub unchanged: usize,
    pub skipped: usize,
    pub errors: usize,
}

/// Hash an ngram string to a u32
fn hash_ngram(ngram: &str) -> u32 {
    // Use the same hashing approach as sparse_ngram for consistency
    let bytes = ngram.as_bytes();
    if bytes.len() >= 2 {
        sparse_ngram::hash_bigram(bytes)
    } else {
        // Fallback for very short ngrams
        let mut hash = 0u32;
        for &b in bytes {
            hash = hash.wrapping_mul(31).wrapping_add(b as u32);
        }
        hash
    }
}

/// Simple glob pattern matching
fn glob_match(pattern: &str, path: &str) -> bool {
    // Simplified glob matching - handles ** and *
    let pattern = pattern.replace("**", "\x00").replace('*', "\x01");
    let mut pat_iter = pattern.split('\x00');
    let mut remaining = path;

    if let Some(first) = pat_iter.next() {
        if !first.is_empty() && !simple_match(first, remaining) {
            return false;
        }
    }

    for part in pat_iter {
        if part.is_empty() {
            continue;
        }
        match remaining.find(part.replace('\x01', "").as_str()) {
            Some(idx) => remaining = &remaining[idx..],
            None => return false,
        }
    }

    true
}

fn simple_match(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('\x01').collect();
    let mut pos = 0;

    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        match text[pos..].find(part) {
            Some(idx) => {
                if i == 0 && idx != 0 {
                    return false;
                }
                pos += idx + part.len();
            }
            None => return false,
        }
    }

    true
}

/// Detect programming language from file extension
fn detect_language(path: &Path) -> Option<String> {
    path.extension().and_then(|ext| ext.to_str()).map(|ext| {
        match ext.to_lowercase().as_str() {
            "rs" => "Rust",
            "go" => "Go",
            "py" => "Python",
            "js" => "JavaScript",
            "ts" => "TypeScript",
            "tsx" => "TypeScript React",
            "jsx" => "JavaScript React",
            "java" => "Java",
            "c" => "C",
            "cpp" | "cc" | "cxx" => "C++",
            "h" | "hpp" => "C/C++ Header",
            "rb" => "Ruby",
            "php" => "PHP",
            "swift" => "Swift",
            "kt" | "kts" => "Kotlin",
            "scala" => "Scala",
            "cs" => "C#",
            "fs" => "F#",
            "hs" => "Haskell",
            "ml" | "mli" => "OCaml",
            "ex" | "exs" => "Elixir",
            "erl" => "Erlang",
            "clj" | "cljs" => "Clojure",
            "lua" => "Lua",
            "sh" | "bash" => "Shell",
            "zsh" => "Zsh",
            "sql" => "SQL",
            "html" | "htm" => "HTML",
            "css" => "CSS",
            "scss" | "sass" => "SCSS",
            "json" => "JSON",
            "yaml" | "yml" => "YAML",
            "toml" => "TOML",
            "xml" => "XML",
            "md" | "markdown" => "Markdown",
            _ => ext,
        }
        .to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_glob_match() {
        assert!(glob_match("**/node_modules/**", "/foo/node_modules/bar"));
        assert!(glob_match("**/.git/**", "/project/.git/config"));
        assert!(glob_match("*.rs", "main.rs"));
        assert!(!glob_match("*.rs", "main.go"));
    }

    #[test]
    fn test_detect_language() {
        assert_eq!(
            detect_language(Path::new("main.rs")),
            Some("Rust".to_string())
        );
        assert_eq!(
            detect_language(Path::new("app.tsx")),
            Some("TypeScript React".to_string())
        );
    }
}
