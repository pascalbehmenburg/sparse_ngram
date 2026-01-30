//! Search functionality for the code search engine

mod executor;
mod query;
mod result;

pub use executor::SearchExecutor;
pub use query::{Query, QueryParser};
pub use result::{SearchMatch, SearchResult};
