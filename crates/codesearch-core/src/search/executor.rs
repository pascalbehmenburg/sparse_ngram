//! Search execution engine

use super::query::Query;
use super::result::{SearchMatch, SearchResult, SearchResults};
use crate::index::{intersect_posting_lists, IndexReader};
use crate::{Result, SearchConfig};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, RwLock};
use std::time::Instant;

/// Executes search queries against the index
pub struct SearchExecutor {
    config: SearchConfig,
    reader: Arc<RwLock<IndexReader>>,
}

impl SearchExecutor {
    /// Create a new search executor
    pub fn new(reader: Arc<RwLock<IndexReader>>, config: SearchConfig) -> Self {
        Self { config, reader }
    }

    /// Execute a search query
    pub fn search(&self, query: &Query) -> Result<SearchResults> {
        let start = Instant::now();
        let mut results = SearchResults::new();

        if query.is_regex {
            // Regex search requires full scan (or regex-aware index)
            self.search_regex(query, &mut results)?;
        } else {
            self.search_ngrams(query, &mut results)?;
        }

        results.duration_ms = start.elapsed().as_millis() as u64;
        results.sort_by_score();
        results.truncate(self.config.max_results);

        Ok(results)
    }

    fn search_ngrams(&self, query: &Query, results: &mut SearchResults) -> Result<()> {
        if query.ngram_hashes.is_empty() {
            return Ok(());
        }

        let reader = self.reader.read().unwrap();

        // Look up posting lists for each ngram
        let posting_lists: Vec<_> = query
            .ngram_hashes
            .iter()
            .map(|&hash| reader.lookup_parallel(hash))
            .collect();

        // Intersect to find candidate files
        let candidates = intersect_posting_lists(posting_lists);

        // Group by file ID
        let mut file_positions: HashMap<u32, Vec<u32>> = HashMap::new();
        for posting in candidates.postings() {
            file_positions
                .entry(posting.file_id)
                .or_default()
                .push(posting.position);
        }

        // Verify matches and build results
        let file_results: Vec<_> = file_positions
            .par_iter()
            .filter_map(|(&file_id, positions)| {
                let path = reader.get_file_path(file_id).ok()??;
                self.verify_and_extract(&path, &query.raw, query.case_sensitive, positions)
            })
            .collect();

        for result in file_results {
            results.add(result);
        }

        Ok(())
    }

    fn search_regex(&self, query: &Query, results: &mut SearchResults) -> Result<()> {
        let reader = self.reader.read().unwrap();

        // Build regex
        let pattern = if query.case_sensitive {
            regex::Regex::new(&query.raw)
        } else {
            regex::RegexBuilder::new(&query.raw)
                .case_insensitive(true)
                .build()
        };

        let regex = match pattern {
            Ok(r) => r,
            Err(_) => return Ok(()), // Invalid regex
        };

        // Iterate all indexed files
        let file_results: Vec<_> = reader
            .metadata()
            .iter()
            .filter_map(|r| r.ok())
            .collect::<Vec<_>>()
            .par_iter()
            .filter_map(|meta| self.search_file_regex(&meta.path, &regex))
            .collect();

        for result in file_results {
            results.add(result);
        }

        Ok(())
    }

    fn verify_and_extract(
        &self,
        path: &str,
        pattern: &str,
        case_sensitive: bool,
        _positions: &[u32],
    ) -> Option<SearchResult> {
        let content = fs::read_to_string(path).ok()?;
        let search_content = if case_sensitive {
            content.clone()
        } else {
            content.to_lowercase()
        };
        let search_pattern = if case_sensitive {
            pattern.to_string()
        } else {
            pattern.to_lowercase()
        };

        let mut result = SearchResult::new(path.to_string());

        for (line_num, line) in content.lines().enumerate() {
            let search_line = if case_sensitive {
                line.to_string()
            } else {
                line.to_lowercase()
            };

            let mut col = 0;
            let mut highlights = Vec::new();

            while let Some(idx) = search_line[col..].find(&search_pattern) {
                let start = col + idx;
                let end = start + pattern.len();
                highlights.push((start, end));
                col = end;
            }

            if !highlights.is_empty() {
                result.add_match(SearchMatch {
                    line: (line_num + 1) as u32,
                    column: (highlights[0].0 + 1) as u32,
                    content: line.to_string(),
                    highlights,
                });
            }
        }

        if result.matches.is_empty() {
            None
        } else {
            result.score = self.calculate_score(&result);
            Some(result)
        }
    }

    fn search_file_regex(&self, path: &str, regex: &regex::Regex) -> Option<SearchResult> {
        let content = fs::read_to_string(path).ok()?;
        let mut result = SearchResult::new(path.to_string());

        for (line_num, line) in content.lines().enumerate() {
            let highlights: Vec<_> = regex
                .find_iter(line)
                .map(|m| (m.start(), m.end()))
                .collect();

            if !highlights.is_empty() {
                result.add_match(SearchMatch {
                    line: (line_num + 1) as u32,
                    column: (highlights[0].0 + 1) as u32,
                    content: line.to_string(),
                    highlights,
                });
            }
        }

        if result.matches.is_empty() {
            None
        } else {
            result.score = self.calculate_score(&result);
            Some(result)
        }
    }

    fn calculate_score(&self, result: &SearchResult) -> f32 {
        // Simple scoring based on match count
        // Could be enhanced with TF-IDF, BM25, recency, etc.
        let match_count = result.matches.len() as f32;

        // Boost for matches in "important" files
        let path_boost = if result.path.contains("src/") {
            1.2
        } else if result.path.contains("test") {
            0.8
        } else {
            1.0
        };

        match_count * path_boost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_search_match() {
        let m = SearchMatch {
            line: 1,
            column: 5,
            content: "hello world".to_string(),
            highlights: vec![(0, 5)],
        };
        assert_eq!(m.line, 1);
        assert_eq!(m.highlights.len(), 1);
    }
}
