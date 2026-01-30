//! Posting list structures for n-gram indices

use serde::{Deserialize, Serialize};

/// A single posting entry (file + position)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Posting {
    /// File ID in the index
    pub file_id: u32,
    /// Byte offset position in the file
    pub position: u32,
}

impl Posting {
    pub fn new(file_id: u32, position: u32) -> Self {
        Self { file_id, position }
    }
}

/// A list of postings for a single n-gram
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PostingList {
    postings: Vec<Posting>,
}

impl PostingList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            postings: Vec::with_capacity(capacity),
        }
    }

    /// Add a posting to the list
    pub fn push(&mut self, posting: Posting) {
        self.postings.push(posting);
    }

    /// Get all postings
    pub fn postings(&self) -> &[Posting] {
        &self.postings
    }

    /// Get the number of postings
    pub fn len(&self) -> usize {
        self.postings.len()
    }

    /// Check if the list is empty
    pub fn is_empty(&self) -> bool {
        self.postings.is_empty()
    }

    /// Iterate over file IDs (deduplicated)
    pub fn file_ids(&self) -> impl Iterator<Item = u32> + '_ {
        let mut seen = std::collections::HashSet::new();
        self.postings
            .iter()
            .filter_map(move |p| seen.insert(p.file_id).then_some(p.file_id))
    }

    /// Intersect with another posting list by file ID
    pub fn intersect_by_file(&self, other: &PostingList) -> PostingList {
        let other_files: std::collections::HashSet<_> = other.file_ids().collect();
        let postings: Vec<_> = self
            .postings
            .iter()
            .filter(|p| other_files.contains(&p.file_id))
            .copied()
            .collect();
        PostingList { postings }
    }

    /// Merge with another posting list (union)
    pub fn merge(&mut self, other: &PostingList) {
        self.postings.extend(other.postings.iter().copied());
        // Sort by file_id then position for deterministic ordering
        self.postings.sort_by_key(|p| (p.file_id, p.position));
    }

    /// Encode to bytes using variable-length encoding
    pub fn encode(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(self.postings.len() * 5);

        // Encode count
        encode_varint(self.postings.len() as u64, &mut buf);

        // Delta encode positions within each file
        let mut prev_file_id = 0u32;
        let mut prev_position = 0u32;

        for posting in &self.postings {
            if posting.file_id != prev_file_id {
                // New file: encode file_id delta and reset position
                encode_varint((posting.file_id - prev_file_id) as u64, &mut buf);
                encode_varint(posting.position as u64, &mut buf);
                prev_file_id = posting.file_id;
                prev_position = posting.position;
            } else {
                // Same file: encode position delta
                encode_varint(0, &mut buf); // 0 = same file
                encode_varint((posting.position - prev_position) as u64, &mut buf);
                prev_position = posting.position;
            }
        }

        buf
    }

    /// Decode from bytes
    pub fn decode(data: &[u8]) -> Option<Self> {
        let mut pos = 0;
        let count = decode_varint(data, &mut pos)?;

        let mut postings = Vec::with_capacity(count as usize);
        let mut file_id = 0u32;
        let mut position = 0u32;

        for _ in 0..count {
            let file_delta = decode_varint(data, &mut pos)? as u32;
            let pos_value = decode_varint(data, &mut pos)? as u32;

            if file_delta > 0 {
                file_id += file_delta;
                position = pos_value;
            } else {
                position += pos_value;
            }

            postings.push(Posting { file_id, position });
        }

        Some(PostingList { postings })
    }
}

fn encode_varint(mut value: u64, buf: &mut Vec<u8>) {
    while value >= 0x80 {
        buf.push((value as u8) | 0x80);
        value >>= 7;
    }
    buf.push(value as u8);
}

fn decode_varint(data: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0;

    loop {
        if *pos >= data.len() {
            return None;
        }
        let byte = data[*pos];
        *pos += 1;

        result |= ((byte & 0x7F) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_posting_list_encode_decode() {
        let mut list = PostingList::new();
        list.push(Posting::new(1, 10));
        list.push(Posting::new(1, 20));
        list.push(Posting::new(2, 5));
        list.push(Posting::new(3, 100));

        let encoded = list.encode();
        let decoded = PostingList::decode(&encoded).unwrap();

        assert_eq!(list.postings(), decoded.postings());
    }

    #[test]
    fn test_intersect_by_file() {
        let mut list1 = PostingList::new();
        list1.push(Posting::new(1, 10));
        list1.push(Posting::new(2, 20));
        list1.push(Posting::new(3, 30));

        let mut list2 = PostingList::new();
        list2.push(Posting::new(2, 5));
        list2.push(Posting::new(4, 15));

        let result = list1.intersect_by_file(&list2);
        assert_eq!(result.len(), 1);
        assert_eq!(result.postings()[0].file_id, 2);
    }

    #[test]
    fn test_varint() {
        let mut buf = Vec::new();
        encode_varint(300, &mut buf);
        let mut pos = 0;
        assert_eq!(decode_varint(&buf, &mut pos), Some(300));
    }
}
