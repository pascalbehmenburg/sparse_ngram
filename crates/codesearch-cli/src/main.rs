//! Code Search CLI
//!
//! Command-line interface for the code search engine.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use codesearch_core::{
    index::IndexManager,
    search::{Query, QueryParser, SearchExecutor},
    Config,
};
use std::path::PathBuf;
use tracing_subscriber::{fmt, prelude::*, EnvFilter};

#[derive(Parser)]
#[command(name = "codesearch")]
#[command(about = "High-performance code search engine", long_about = None)]
struct Cli {
    /// Path to configuration file
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,

    /// Verbose output
    #[arg(short, long, global = true)]
    verbose: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Index source files
    Index {
        /// Path to index
        path: PathBuf,

        /// Index path (default: ~/.codesearch/index)
        #[arg(short, long)]
        index_path: Option<PathBuf>,
    },

    /// Search for code
    Search {
        /// Search query
        query: String,

        /// Case-sensitive search
        #[arg(short = 'S', long)]
        case_sensitive: bool,

        /// Regex search
        #[arg(short, long)]
        regex: bool,

        /// Maximum results
        #[arg(short, long, default_value = "20")]
        max_results: usize,

        /// Index path
        #[arg(short, long)]
        index_path: Option<PathBuf>,
    },

    /// Show index statistics
    Stats {
        /// Index path
        #[arg(short, long)]
        index_path: Option<PathBuf>,
    },

    /// Watch for file changes and update index
    Watch {
        /// Paths to watch
        paths: Vec<PathBuf>,

        /// Index path
        #[arg(short, long)]
        index_path: Option<PathBuf>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Initialize logging
    let filter = if cli.verbose {
        EnvFilter::from_default_env().add_directive("codesearch=debug".parse()?)
    } else {
        EnvFilter::from_default_env().add_directive("codesearch=info".parse()?)
    };

    tracing_subscriber::registry()
        .with(fmt::layer().with_writer(std::io::stderr))
        .with(filter)
        .init();

    // Load configuration
    let config = load_config(cli.config.as_deref())?;

    match cli.command {
        Commands::Index { path, index_path } => {
            cmd_index(path, index_path, config)?;
        }
        Commands::Search {
            query,
            case_sensitive,
            regex,
            max_results,
            index_path,
        } => {
            cmd_search(query, case_sensitive, regex, max_results, index_path, config)?;
        }
        Commands::Stats { index_path } => {
            cmd_stats(index_path, config)?;
        }
        Commands::Watch { paths, index_path } => {
            cmd_watch(paths, index_path, config)?;
        }
    }

    Ok(())
}

fn load_config(path: Option<&std::path::Path>) -> Result<Config> {
    if let Some(path) = path {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {:?}", path))?;
        toml::from_str(&content).with_context(|| "Failed to parse config file")
    } else {
        Ok(Config::default())
    }
}

fn get_index_path(index_path: Option<PathBuf>, config: &Config) -> PathBuf {
    index_path.unwrap_or_else(|| {
        let path = &config.index.path;
        if path.starts_with("~/") {
            if let Ok(home) = std::env::var("HOME") {
                return PathBuf::from(path.replacen("~", &home, 1));
            }
        }
        PathBuf::from(path)
    })
}

fn cmd_index(path: PathBuf, index_path: Option<PathBuf>, config: Config) -> Result<()> {
    let index_path = get_index_path(index_path, &config);

    tracing::info!("Indexing {:?} -> {:?}", path, index_path);

    let manager = IndexManager::new(&index_path, config)?;
    let stats = manager.index_directory(&path)?;

    println!("Indexing complete:");
    println!("  Files indexed: {}", stats.indexed);
    println!("  Files unchanged: {}", stats.unchanged);
    println!("  Files skipped: {}", stats.skipped);
    println!("  Errors: {}", stats.errors);

    Ok(())
}

fn cmd_search(
    query_str: String,
    case_sensitive: bool,
    regex: bool,
    max_results: usize,
    index_path: Option<PathBuf>,
    mut config: Config,
) -> Result<()> {
    let index_path = get_index_path(index_path, &config);
    config.search.max_results = max_results;

    let manager = IndexManager::new(&index_path, config.clone())?;
    let executor = SearchExecutor::new(manager.reader(), config.search);

    let query = if regex {
        Query::regex(query_str, case_sensitive)
    } else if case_sensitive {
        Query::new(query_str, true)
    } else {
        QueryParser::parse(&query_str)
    };

    let results = executor.search(&query)?;

    // Display results
    for result in &results.results {
        println!("\x1b[36m{}\x1b[0m", result.path);

        for m in &result.matches {
            print!("  \x1b[33m{}:{}\x1b[0m  ", m.line, m.column);

            // Print line with highlights
            let line = &m.content;
            let mut last_end = 0;

            for (start, end) in &m.highlights {
                print!("{}", &line[last_end..*start]);
                print!("\x1b[1;31m{}\x1b[0m", &line[*start..*end]);
                last_end = *end;
            }
            println!("{}", &line[last_end..]);
        }
        println!();
    }

    println!(
        "Found {} matches in {} files ({} ms)",
        results.total_matches,
        results.results.len(),
        results.duration_ms
    );

    if results.truncated {
        println!("(results truncated)");
    }

    Ok(())
}

fn cmd_stats(index_path: Option<PathBuf>, config: Config) -> Result<()> {
    let index_path = get_index_path(index_path, &config);

    let manager = IndexManager::new(&index_path, config)?;
    let stats = manager.stats();

    println!("Index Statistics:");
    println!("  Segments: {}", stats.segment_count);
    println!("  Total ngrams: {}", stats.total_ngrams);

    Ok(())
}

fn cmd_watch(paths: Vec<PathBuf>, index_path: Option<PathBuf>, config: Config) -> Result<()> {
    use codesearch_core::watcher::FileWatcher;

    let index_path = get_index_path(index_path, &config);

    println!("Watching for changes...");
    println!("Index path: {:?}", index_path);
    println!("Watched paths: {:?}", paths);

    let manager = IndexManager::new(&index_path, config.clone())?;
    let mut watcher = FileWatcher::new(config.watcher)?;

    for path in &paths {
        watcher.watch(path)?;
        println!("Watching: {:?}", path);
    }

    println!("Press Ctrl+C to stop");

    loop {
        if let Some(change) = watcher.next() {
            tracing::debug!("File changed: {:?}", change);

            match change.kind {
                codesearch_core::watcher::FileChangeKind::Created
                | codesearch_core::watcher::FileChangeKind::Modified => {
                    if let Err(e) = manager.index_file(&change.path) {
                        tracing::warn!("Failed to index {:?}: {}", change.path, e);
                    } else {
                        println!("Indexed: {:?}", change.path);
                    }
                }
                codesearch_core::watcher::FileChangeKind::Deleted => {
                    println!("Deleted: {:?} (tombstone added)", change.path);
                }
                codesearch_core::watcher::FileChangeKind::Renamed => {
                    if let Some(old) = &change.old_path {
                        println!("Renamed: {:?} -> {:?}", old, change.path);
                    }
                    if let Err(e) = manager.index_file(&change.path) {
                        tracing::warn!("Failed to index {:?}: {}", change.path, e);
                    }
                }
            }
        }
    }
}
