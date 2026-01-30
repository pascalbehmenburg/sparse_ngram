//! Query parsing and representation

use sparse_ngram::{NgramBuilder, NgramBuilderOptions, SparseNgramBuilder};

/// A parsed search query
#[derive(Debug, Clone)]
pub struct Query {
    /// Original query string
    pub raw: String,
    /// Extracted ngrams for matching
    pub ngrams: Vec<String>,
    /// Ngram hashes for index lookup
    pub ngram_hashes: Vec<u32>,
    /// Whether the search is case-sensitive
    pub case_sensitive: bool,
    /// Whether this is a regex query
    pub is_regex: bool,
}

impl Query {
    /// Create a new query from a search string
    pub fn new(raw: String, case_sensitive: bool) -> Self {
        let search_text = if case_sensitive {
            raw.clone()
        } else {
            raw.to_lowercase()
        };

        let mut ngrams = Vec::new();
        let options = NgramBuilderOptions::default();

        // Use covering ngrams for minimal query representation
        NgramBuilder::build_covering_ngrams(
            &search_text,
            |ngram: &str| {
                ngrams.push(ngram.to_string());
            },
            options,
        );

        // If no ngrams generated (very short query), use the raw string
        if ngrams.is_empty() && !search_text.is_empty() {
            ngrams.push(search_text.clone());
        }

        let ngram_hashes = ngrams.iter().map(|n| hash_ngram(n)).collect();

        Self {
            raw,
            ngrams,
            ngram_hashes,
            case_sensitive,
            is_regex: false,
        }
    }

    /// Create a regex query
    pub fn regex(pattern: String, case_sensitive: bool) -> Self {
        Self {
            raw: pattern,
            ngrams: Vec::new(),
            ngram_hashes: Vec::new(),
            case_sensitive,
            is_regex: true,
        }
    }

    /// Get the minimum ngram hash for quick filtering
    pub fn min_hash(&self) -> Option<u32> {
        self.ngram_hashes.iter().min().copied()
    }

    /// Get the maximum ngram hash for quick filtering
    pub fn max_hash(&self) -> Option<u32> {
        self.ngram_hashes.iter().max().copied()
    }
}

/// Parser for search queries with operators
pub struct QueryParser;

impl QueryParser {
    /// Parse a query string into a Query
    pub fn parse(input: &str) -> Query {
        let input = input.trim();

        // Check for case sensitivity modifier
        let (input, case_sensitive) = if input.starts_with("case:") {
            (&input[5..], true)
        } else {
            (input, false)
        };

        // Check for regex modifier
        let (input, is_regex) = if input.starts_with("re:") || input.starts_with("regex:") {
            let offset = if input.starts_with("regex:") { 6 } else { 3 };
            (&input[offset..], true)
        } else {
            (input, false)
        };

        if is_regex {
            Query::regex(input.to_string(), case_sensitive)
        } else {
            Query::new(input.to_string(), case_sensitive)
        }
    }
}

/// Hash an ngram string to a u32
fn hash_ngram(ngram: &str) -> u32 {
    let bytes = ngram.as_bytes();
    if bytes.len() >= 2 {
        sparse_ngram::hash_bigram(bytes)
    } else {
        let mut hash = 0u32;
        for &b in bytes {
            hash = hash.wrapping_mul(31).wrapping_add(b as u32);
        }
        hash
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_query_creation() {
        let query = Query::new("hello world".to_string(), false);
        assert!(!query.ngrams.is_empty());
        assert_eq!(query.ngrams.len(), query.ngram_hashes.len());
    }

    #[test]
    fn test_query_parser() {
        let query = QueryParser::parse("case:MyFunction");
        assert!(query.case_sensitive);
        assert!(!query.is_regex);

        let query = QueryParser::parse("re:fn\\s+\\w+");
        assert!(query.is_regex);
    }
}
