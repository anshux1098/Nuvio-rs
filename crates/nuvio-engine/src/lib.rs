//! Stream resolution, P2P torrent engine boundary (`librqbit`), and local HTTP streaming bridge.
//!
//! All I/O executes asynchronously on Tokio; this crate has zero UI or Tauri dependencies.

pub mod error;
pub mod http_bridge;
pub mod p2p;
pub mod resolver;

pub use error::{EngineError, EngineResult};
