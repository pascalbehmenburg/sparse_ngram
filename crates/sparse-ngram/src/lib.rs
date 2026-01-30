use std::collections::VecDeque;

const DEFAULT_MAX_NGRAM_SIZE: usize = 16;

pub trait SparseNgramBuilder {
    /// O(s.size()) algorithm to construct at most 2n - 2 ngrams. On a substring,
    /// returns a subset of these ngrams. consumer returns begin and end of a
    /// string. Used by indexing.
    fn build_ngrams(s: &str, consumer: impl FnMut(&str) -> ()) -> ();

    /// O(s.size()) algorithm to construct at most n-2 ngrams. Covers with the
    /// minimal amount of ngrams from the BuildAllNgrams. Useful for reducing
    /// the amount of ngram search and making it an intersection of all found docs
    /// Useful for a substring search and retrieval.
    fn build_covering_ngrams(
        s: &str,
        consumer: impl FnMut(&str) -> (),
        ngram_build_options: NgramBuilderOptions,
    ) -> ();
}

#[derive(Debug, Clone, Copy)]
pub struct NgramBuilderOptions {
    pub max_ngram_size: usize,
}

impl Default for NgramBuilderOptions {
    fn default() -> Self {
        Self {
            max_ngram_size: DEFAULT_MAX_NGRAM_SIZE,
        }
    }
}

pub fn hash_bigram(bytes: &[u8]) -> u32 {
    const KMUL1: u64 = 0xc6a4a7935bd1e995;
    const KMUL2: u64 = 0x0228876a7198b743;

    if bytes.len() < 2 {
        panic!("Input string must be at least 2 bytes long");
    }

    let a = (bytes[0] as u64)
        .wrapping_mul(KMUL1)
        .wrapping_add((bytes[1] as u64).wrapping_mul(KMUL2));

    (a.wrapping_add(!a >> 47)) as u32
}

#[derive(Default)]
pub struct NgramBuilder;

impl SparseNgramBuilder for NgramBuilder {
    /// O(s.size()) algorithm to construct at most 2n - 2 ngrams. On a substring,
    /// returns a subset of these ngrams. consumer returns begin and end of a
    /// string. Used by indexing.
    fn build_ngrams(s: &str, mut consumer: impl FnMut(&str) -> ()) -> () {
        struct HashAndPos {
            hash: u32,
            pos: usize,
        }

        let s_bytes = s.as_bytes();
        let mut st: Vec<HashAndPos> = Vec::new();
        for i in 0..s.len().saturating_sub(1) {
            let hash = hash_bigram(&s_bytes[i..i + 2]);
            let p = HashAndPos { hash, pos: i };
            // remove from the end until hashes are bigger
            while !st.is_empty() && p.hash > st.last().unwrap().hash {
                // consume all while removing bigger hashes as it may be relevant for a substring search
                consumer(&s[st.last().unwrap().pos..i + 2]);

                // same hashes get glued to the left
                while st.len() > 1 && st.last().unwrap().hash == st[st.len() - 2].hash {
                    st.pop();
                }
                st.pop();
            }
            if !st.is_empty() {
                consumer(&s[st.last().unwrap().pos..i + 2]);
            }
            st.push(p);
        }
    }

    /// O(s.size()) algorithm to construct at most n-2 ngrams. Covers with the
    /// minimal amount of ngrams from the BuildAllNgrams. Useful for reducing
    /// the amount of ngram search and making it an intersection of all found docs
    /// Useful for a substring search and retrieval.
    fn build_covering_ngrams(
        s: &str,
        mut consumer: impl FnMut(&str) -> (),
        ngram_build_options: NgramBuilderOptions,
    ) -> () {
        struct HashAndPos {
            hash: u32,
            pos: usize,
        }

        let s_bytes = s.as_bytes();
        let mut st: VecDeque<HashAndPos> = VecDeque::new();
        // look at increasing and decreasing sequences
        for i in 0..s.len().saturating_sub(1) {
            let hash = hash_bigram(&s_bytes[i..i + 2]);
            let p = HashAndPos { hash, pos: i };
            if st.len() > 1 && i - st.front().unwrap().pos + 3 >= ngram_build_options.max_ngram_size
            {
                let front = st.front().unwrap();
                consumer(&s[front.pos..front.pos + 2]);
                st.pop_front();
            }
            while !st.is_empty() && p.hash > st.back().unwrap().hash {
                // glue same hashes
                if st.front().unwrap().hash == st.back().unwrap().hash {
                    consumer(&s[st.back().unwrap().pos..i + 2]);
                    while st.len() > 1 {
                        let last_pos = st.pop_back().unwrap().pos + 2;
                        consumer(&s[st.back().unwrap().pos..last_pos]);
                    }
                }
                st.pop_back();
            }
            st.push_back(p);
        }
        while st.len() > 1 {
            let last_pos = st.pop_back().unwrap().pos + 2;
            consumer(&s[st.back().unwrap().pos..last_pos]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_ngrams() {
        let input = "hello world";
        let mut ngrams = Vec::new();

        NgramBuilder::build_ngrams(input, |ngram| {
            ngrams.push(ngram.to_string());
        });

        println!("Generated ngrams: {:?}", ngrams);
        assert_eq!(
            ngrams,
            vec![
                "hel", "ell", "llo", "lo ", "o w", "lo w", " wo", "lo wo", "wor", "orl", "worl",
                "rld"
            ]
        );
    }

    #[test]
    fn test_build_covering_ngrams() {
        let input = "hello world";
        let mut ngrams = Vec::new();

        NgramBuilder::build_covering_ngrams(
            input,
            |ngram| {
                ngrams.push(ngram.to_string());
            },
            NgramBuilderOptions::default(),
        );

        println!("Generated covering ngrams: {:?}", ngrams);
        assert_eq!(ngrams, vec!["hel", "ell", "llo", "rld", "worl", "lo wo"]);
    }
}
