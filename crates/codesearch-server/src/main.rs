//! Code Search gRPC Server
//!
//! Provides a gRPC API for the code search engine.

use anyhow::Result;
use codesearch_core::{
    index::IndexManager,
    search::{Query, SearchExecutor},
    Config,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::net::SocketAddr;
use tonic::Status;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

mod generated;

// Re-export proto types when they're generated
// use generated::codesearch::v1::*;

/// gRPC service implementation
pub struct CodeSearchService {
    manager: Arc<IndexManager>,
    config: Config,
}

impl CodeSearchService {
    pub fn new(manager: Arc<IndexManager>, config: Config) -> Self {
        Self { manager, config }
    }
}

#[derive(Debug, serde::Deserialize)]
struct ServerConfig {
    #[serde(default = "default_grpc_port")]
    grpc_port: u16,
    #[serde(default = "default_index_path")]
    index_path: String,
}

fn default_grpc_port() -> u16 {
    50051
}

fn default_index_path() -> String {
    "~/.codesearch/index".to_string()
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            grpc_port: default_grpc_port(),
            index_path: default_index_path(),
        }
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    // Initialize logging
    tracing_subscriber::registry()
        .with(fmt::layer().with_writer(std::io::stderr))
        .with(EnvFilter::from_default_env().add_directive("codesearch=info".parse()?))
        .init();

    // Load configuration
    let server_config = ServerConfig::default();
    let config = Config::default();

    // Expand index path
    let index_path = if server_config.index_path.starts_with("~/") {
        if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(server_config.index_path.replacen("~", &home, 1))
        } else {
            PathBuf::from(&server_config.index_path)
        }
    } else {
        PathBuf::from(&server_config.index_path)
    };

    tracing::info!("Starting Code Search Server");
    tracing::info!("Index path: {:?}", index_path);
    tracing::info!("gRPC port: {}", server_config.grpc_port);

    // Create index manager
    let manager = Arc::new(IndexManager::new(&index_path, config.clone())?);

    // Create service
    let _service = CodeSearchService::new(manager, config);

    let addr: SocketAddr = format!("0.0.0.0:{}", server_config.grpc_port).parse()?;

    tracing::info!("Listening on {}", addr);

    // Note: Full gRPC service implementation would go here
    // For now, we just start a simple server placeholder
    println!("Code Search Server starting on port {}", server_config.grpc_port);
    println!("Note: Full gRPC implementation requires running `cargo build` to generate proto code");

    // Keep the server running
    tokio::signal::ctrl_c().await?;
    tracing::info!("Shutting down");

    Ok(())
}

/// Example of how search would be implemented once proto code is generated
#[allow(dead_code)]
async fn handle_search(
    service: &CodeSearchService,
    query_str: String,
    case_sensitive: bool,
    regex: bool,
    max_results: usize,
) -> Result<Vec<(String, Vec<(u32, String)>)>, Status> {
    let mut config = service.config.clone();
    config.search.max_results = max_results;

    let executor = SearchExecutor::new(service.manager.reader(), config.search);

    let query = if regex {
        Query::regex(query_str, case_sensitive)
    } else {
        Query::new(query_str, case_sensitive)
    };

    let results = executor
        .search(&query)
        .map_err(|e| Status::internal(e.to_string()))?;

    // Convert to simplified format
    let response: Vec<_> = results
        .results
        .into_iter()
        .map(|r| {
            let matches: Vec<_> = r
                .matches
                .into_iter()
                .map(|m| (m.line, m.content))
                .collect();
            (r.path, matches)
        })
        .collect();

    Ok(response)
}
