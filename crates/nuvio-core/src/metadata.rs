//! Media metadata identifiers and shared catalog/meta descriptors.

use serde::{Deserialize, Serialize};

/// Canonical media category supported by the app.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Movie,
    Series,
    Channel,
    Tv,
    #[serde(other)]
    Other,
}

/// Minimal identifier for an item across catalogs, library, and watch progress.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MediaId {
    pub media_type: MediaType,
    pub id: String,
}
