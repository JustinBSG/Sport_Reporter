//! Shared core domain types, configuration, HTTP/image caches, XML parsing,
//! news deduplication, embed chunking, and structured logging for Sport Reporter.

pub mod config;
pub mod domain;
pub mod embed;
pub mod embed_chunker;
pub mod http;
pub mod image_cache;
pub mod league_branding;
pub mod logger;
pub mod news_batch;
pub mod news_dedup;
pub mod xml;
