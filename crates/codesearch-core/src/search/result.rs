//! Search result types

use serde::{Deserialize, Serialize};

/// A single match within a file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchMatch {
    /// Line number (1-indexed)
    pub line: u32,
    /// Column number (1-indexed)
    pub column: u32,
    /// The matching line content
    pub content: String,
    /// Highlight ranges (start, end) within the line
    pub highlights: Vec<(usize, usize)>,
}

/// A search result for a single file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResult {
    /// Path to the file
    pub path: String,
    /// Matches within this file
    pub matches: Vec<SearchMatch>,
    /// Relevance score
    pub score: f32,
    /// Detected language
    pub language: Option<String>,
}

impl SearchResult {
    /// Create a new search result
    pub fn new(path: String) -> Self {
        Self {
            path,
            matches: Vec::new(),
            score: 0.0,
            language: None,
        }
    }

    /// Add a match to this result
    pub fn add_match(&mut self, m: SearchMatch) {
        self.matches.push(m);
    }

    /// Get the total number of matches
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }
}

/// Aggregated search results
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct SearchResults {
    /// Individual file results
    pub results: Vec<SearchResult>,
    /// Total number of matches across all files
    pub total_matches: usize,
    /// Search duration in milliseconds
    pub duration_ms: u64,
    /// Whether results were truncated
    pub truncated: bool,
}

impl SearchResults {
    /// Create new empty results
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a result
    pub fn add(&mut self, result: SearchResult) {
        self.total_matches += result.match_count();
        self.results.push(result);
    }

    /// Sort results by score (highest first)
    pub fn sort_by_score(&mut self) {
        self.results
            .sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    }

    /// Limit results to max count
    pub fn truncate(&mut self, max: usize) {
        if self.results.len() > max {
            self.results.truncate(max);
            self.truncated = true;
        }
    }
}
