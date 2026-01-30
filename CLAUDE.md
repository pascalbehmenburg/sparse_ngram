# Code Search Engine - Architecture & Implementation Plan

## Project Overview

A high-performance code search engine built on the sparse n-gram algorithm, designed for scalability, incremental indexing, and future extensibility with symbol lookups and semantic search.

**Language Choice: Rust**

Rationale:
- Existing sparse_ngram implementation is in Rust
- Zero-cost abstractions for performance-critical code
- Memory safety without garbage collection pauses
- Excellent async ecosystem (tokio) for I/O-bound operations
- Strong type system prevents bugs at compile time
- Great WASM support for future frontend integration

## Core Principles

### KISS (Keep It Simple, Stupid)
- Single responsibility per module
- Flat module hierarchy where possible
- Avoid premature optimization - profile first
- Clear, self-documenting code over clever solutions
- Minimal external dependencies

### DRY (Don't Repeat Yourself)
- Generic traits for common operations
- Shared serialization/deserialization logic
- Unified error handling across modules
- Reusable file watching and caching abstractions

---

## Architecture Overview

```
┌─────────────────────────────────────────────────────────────────────┐
│                         API Layer (gRPC/REST)                       │
├─────────────────────────────────────────────────────────────────────┤
│                         Search Engine Core                          │
│  ┌─────────────┐  ┌──────────────┐  ┌─────────────────────────────┐ │
│  │ Query Parser│  │ Query Planner│  │ Result Ranker & Highlighter │ │
│  └─────────────┘  └──────────────┘  └─────────────────────────────┘ │
├─────────────────────────────────────────────────────────────────────┤
│                         Index Manager                               │
│  ┌─────────────┐  ┌──────────────┐  ┌───────────────┐              │
│  │ Index Writer│  │ Index Reader │  │ Index Merger  │              │
│  └─────────────┘  └──────────────┘  └───────────────┘              │
├─────────────────────────────────────────────────────────────────────┤
│                         Storage Layer                               │
│  ┌─────────────┐  ┌──────────────┐  ┌───────────────┐              │
│  │ Ngram Index │  │ File Metadata│  │ Content Store │              │
│  │   (SSTable) │  │   (RocksDB)  │  │  (mmap files) │              │
│  └─────────────┘  └──────────────┘  └───────────────┘              │
├─────────────────────────────────────────────────────────────────────┤
│                         File Watcher                                │
│  ┌─────────────┐  ┌──────────────┐  ┌───────────────┐              │
│  │ FS Events   │  │ Change Queue │  │ Debouncer     │              │
│  └─────────────┘  └──────────────┘  └───────────────┘              │
└─────────────────────────────────────────────────────────────────────┘
```

---

## Module Breakdown

### 1. `sparse_ngram` (existing)
Core algorithm for generating sparse n-grams from text.
- `build_ngrams()` - Full ngram set for indexing
- `build_covering_ngrams()` - Minimal set for query tokenization

### 2. `codesearch-core`
Main library crate containing all search logic.

```
codesearch-core/
├── src/
│   ├── lib.rs              # Public API exports
│   ├── index/
│   │   ├── mod.rs          # Index module
│   │   ├── builder.rs      # Incremental index building
│   │   ├── reader.rs       # Index querying
│   │   ├── writer.rs       # Index persistence
│   │   ├── merger.rs       # Segment merging (LSM-style)
│   │   └── segment.rs      # Single index segment
│   ├── storage/
│   │   ├── mod.rs          # Storage abstraction
│   │   ├── sstable.rs      # Sorted string table for ngrams
│   │   ├── metadata.rs     # File metadata store
│   │   └── mmap.rs         # Memory-mapped file content
│   ├── search/
│   │   ├── mod.rs          # Search orchestration
│   │   ├── query.rs        # Query parsing & planning
│   │   ├── executor.rs     # Query execution
│   │   └── ranker.rs       # Result ranking
│   ├── watcher/
│   │   ├── mod.rs          # File system watcher
│   │   ├── events.rs       # Change event types
│   │   └── debounce.rs     # Event debouncing
│   └── util/
│       ├── mod.rs
│       ├── hash.rs         # Consistent hashing utilities
│       └── pool.rs         # Object pooling for perf
```

### 3. `codesearch-server`
gRPC/REST server for the search engine.

```
codesearch-server/
├── src/
│   ├── main.rs             # Server entrypoint
│   ├── grpc/               # gRPC service handlers
│   ├── rest/               # REST API (optional, via tonic-web)
│   └── config.rs           # Server configuration
├── proto/
│   └── search.proto        # gRPC service definitions
```

### 4. `codesearch-cli`
Command-line interface for indexing and searching.

```
codesearch-cli/
├── src/
│   ├── main.rs             # CLI entrypoint
│   ├── commands/
│   │   ├── index.rs        # Index management commands
│   │   ├── search.rs       # Search commands
│   │   └── watch.rs        # File watch daemon
```

---

## Data Structures

### Ngram Index (SSTable Format)

```
┌────────────────────────────────────────────────────────────┐
│ Header: magic(4) | version(2) | flags(2) | ngram_count(8) │
├────────────────────────────────────────────────────────────┤
│ Index Block: [ngram_hash(4) | offset(8) | length(4)] ...  │
├────────────────────────────────────────────────────────────┤
│ Data Block: [posting_list] ...                            │
│   posting_list: file_id(4) | positions: [pos(4)] ...      │
├────────────────────────────────────────────────────────────┤
│ Footer: index_offset(8) | checksum(4)                     │
└────────────────────────────────────────────────────────────┘
```

### File Metadata (RocksDB Schema)

```
Key: file_path_hash (32 bytes)
Value: FileMetadata {
    path: String,
    content_hash: [u8; 32],     // For change detection
    size: u64,
    modified_at: u64,
    indexed_at: u64,
    language: Option<String>,   // Detected language
    segment_ids: Vec<u64>,      // Which segments contain this file
}
```

### Segment Manifest

```rust
struct SegmentManifest {
    id: u64,
    created_at: u64,
    file_count: u32,
    ngram_count: u64,
    min_ngram_hash: u32,
    max_ngram_hash: u32,
    size_bytes: u64,
    level: u8,                  // LSM tree level
}
```

---

## Incremental Indexing Strategy

### Change Detection Flow

```
File System Event
       │
       ▼
┌──────────────┐    ┌─────────────────┐
│ Debouncer    │───▶│ Change Detector │
│ (100ms batch)│    │ (hash compare)  │
└──────────────┘    └─────────────────┘
       │                     │
       │              ┌──────┴──────┐
       │              ▼             ▼
       │        [Modified]    [Unchanged]
       │              │             │
       │              ▼             ▼
       │        Index Update      Skip
       │              │
       ▼              ▼
┌──────────────────────────┐
│ Write to New Segment     │
│ (append-only, immutable) │
└──────────────────────────┘
       │
       ▼
┌──────────────────────────┐
│ Background Merge         │
│ (LSM-style compaction)   │
└──────────────────────────┘
```

### Handling File Changes

1. **File Added**: Index immediately into new segment
2. **File Modified**:
   - Mark old entries as deleted (tombstone)
   - Index new content into new segment
3. **File Deleted**: Add tombstone entry
4. **Merge**: Compact segments, remove tombstones

### LSM-Tree Compaction

- Level 0: Recent changes (many small segments)
- Level 1-N: Merged segments (fewer, larger)
- Tiered compaction strategy for write-heavy workloads

---

## Search Algorithm

### Query Processing

```
User Query: "func handleRequest"
           │
           ▼
┌─────────────────────────────────┐
│ 1. Tokenize with               │
│    build_covering_ngrams()     │
│    Result: ["func", "han",     │
│             "andl", "eReq"...] │
└─────────────────────────────────┘
           │
           ▼
┌─────────────────────────────────┐
│ 2. Query Planning              │
│    - Sort ngrams by frequency  │
│    - Start with rarest ngram   │
└─────────────────────────────────┘
           │
           ▼
┌─────────────────────────────────┐
│ 3. Posting List Intersection   │
│    - Fetch candidates from     │
│      rarest ngram first        │
│    - Intersect with others     │
└─────────────────────────────────┘
           │
           ▼
┌─────────────────────────────────┐
│ 4. Verification                │
│    - Load file content         │
│    - Verify actual match       │
│    - Extract context           │
└─────────────────────────────────┘
           │
           ▼
┌─────────────────────────────────┐
│ 5. Ranking                     │
│    - TF-IDF or BM25            │
│    - Recency boost             │
│    - File path relevance       │
└─────────────────────────────────┘
```

---

## API Design

### gRPC Service Definition

```protobuf
syntax = "proto3";
package codesearch.v1;

service CodeSearch {
  // Search for code matching a query
  rpc Search(SearchRequest) returns (SearchResponse);

  // Stream search results as they're found
  rpc SearchStream(SearchRequest) returns (stream SearchResult);

  // Get file content with highlighting
  rpc GetFile(GetFileRequest) returns (GetFileResponse);

  // Index management
  rpc IndexPath(IndexPathRequest) returns (IndexPathResponse);
  rpc GetIndexStatus(GetIndexStatusRequest) returns (IndexStatus);

  // Watch for changes (bidirectional for control)
  rpc WatchIndex(stream WatchCommand) returns (stream IndexEvent);
}

message SearchRequest {
  string query = 1;
  SearchOptions options = 2;
}

message SearchOptions {
  uint32 max_results = 1;           // Default: 100
  repeated string include_paths = 2; // Glob patterns
  repeated string exclude_paths = 3;
  repeated string languages = 4;
  bool case_sensitive = 5;
  bool regex = 6;
}

message SearchResponse {
  repeated SearchResult results = 1;
  uint64 total_matches = 2;
  uint64 search_time_ms = 3;
}

message SearchResult {
  string file_path = 1;
  uint32 line_number = 2;
  uint32 column = 3;
  string line_content = 4;
  repeated Highlight highlights = 5;
  float score = 6;
}

message Highlight {
  uint32 start = 1;
  uint32 end = 2;
}
```

---

## Performance Optimizations

### Index Performance
- **Memory-mapped I/O**: Direct kernel page cache usage
- **Bloom filters**: Skip segments that can't contain matches
- **Block compression**: LZ4 for posting lists
- **Hash-based ngram lookup**: O(1) average case

### Search Performance
- **Query planning**: Start with rarest ngrams
- **Early termination**: Stop when max results reached
- **Parallel segment search**: Utilize all CPU cores
- **Result streaming**: Return results as found

### Memory Management
- **Object pooling**: Reuse buffers during search
- **Arena allocation**: Batch allocations per query
- **Lazy loading**: Only load needed segments

---

## Future Extensibility

### Phase 2: Symbol Indexing
- Integrate with tree-sitter for AST parsing
- Index function/class/variable definitions
- Support "go to definition" queries

### Phase 3: Semantic Search
- Embed code snippets using CodeBERT/StarCoder
- Vector similarity search with HNSW index
- Hybrid ranking: lexical + semantic scores

### Frontend Integration
- REST API via tonic-web for browser access
- WebSocket for real-time search updates
- WASM compilation of core search for client-side filtering

---

## Implementation Roadmap

### Milestone 1: Core Index (MVP)
- [ ] Implement SSTable format for ngram storage
- [ ] Basic index builder from sparse_ngram output
- [ ] Simple query execution with intersection
- [ ] CLI for indexing and searching

### Milestone 2: Incremental Updates
- [ ] File system watcher integration
- [ ] Change detection with content hashing
- [ ] Segment-based indexing with tombstones
- [ ] Background compaction

### Milestone 3: Search Quality
- [ ] Query parsing with operators (AND, OR, NOT)
- [ ] BM25 ranking implementation
- [ ] Regex support via automaton intersection
- [ ] Context extraction and highlighting

### Milestone 4: Server & API
- [ ] gRPC server implementation
- [ ] Index status monitoring
- [ ] Multi-repository support
- [ ] Authentication & rate limiting

### Milestone 5: Advanced Features
- [ ] Tree-sitter integration for symbols
- [ ] Language detection and filtering
- [ ] Fuzzy matching support
- [ ] Search suggestions/autocomplete

---

## Configuration

```toml
# codesearch.toml

[index]
path = "~/.codesearch/index"
max_segment_size_mb = 64
compaction_threshold = 4
bloom_filter_fp_rate = 0.01

[watcher]
debounce_ms = 100
ignore_patterns = [
  "**/node_modules/**",
  "**/target/**",
  "**/.git/**",
  "**/*.min.js",
]
max_file_size_mb = 10

[search]
max_results = 1000
timeout_ms = 5000
highlight_context_lines = 3

[server]
grpc_port = 50051
rest_port = 8080
max_concurrent_requests = 100
```

---

## Testing Strategy

### Unit Tests
- Ngram generation edge cases
- SSTable read/write correctness
- Query parsing validation
- Intersection algorithm correctness

### Integration Tests
- Full index build and search cycle
- Incremental update scenarios
- Concurrent read/write operations

### Benchmark Tests
- Index build throughput (MB/s)
- Search latency (p50, p95, p99)
- Memory usage under load
- Compaction performance

---

## Dependencies

```toml
[dependencies]
# Async runtime
tokio = { version = "1", features = ["full"] }

# gRPC
tonic = "0.11"
prost = "0.12"

# Storage
rocksdb = "0.22"
memmap2 = "0.9"
lz4_flex = "0.11"

# File watching
notify = "6"
notify-debouncer-full = "0.3"

# Utilities
blake3 = "1"           # Content hashing
dashmap = "5"          # Concurrent hashmap
crossbeam = "0.8"      # Lock-free structures
rayon = "1"            # Parallel iteration
tracing = "0.1"        # Logging/tracing

# Future: Symbol indexing
# tree-sitter = "0.22"

# Future: Semantic search
# ort = "2"             # ONNX Runtime for embeddings
# usearch = "2"         # Vector similarity search
```

---

## Build Commands

```bash
# Build all crates
cargo build --release

# Run tests
cargo test

# Build with optimizations
RUSTFLAGS="-C target-cpu=native" cargo build --release

# Run CLI
cargo run -p codesearch-cli -- index /path/to/code
cargo run -p codesearch-cli -- search "pattern"

# Run server
cargo run -p codesearch-server

# Benchmarks
cargo bench
```
