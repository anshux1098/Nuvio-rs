//! Core domain models, Stremio addon client, metadata types, and sync models.
//!
//! This crate is UI-agnostic and contains zero Tauri or frontend dependencies.

pub mod addon;
pub mod error;
pub mod introdb;
pub mod metadata;
pub mod stream_scorer;
pub mod sync;
pub mod trakt;

pub use addon::{
    AddonClient, BehaviorHints, CatalogExtra, CatalogResponse, ClientResolve, HomeCatalogSummary,
    Manifest, ManifestCatalog, ManifestResource, MetaBehaviorHints, MetaCastMember, MetaDetail,
    MetaLink, MetaPreview, MetaResponse, MetaTrailer, PosterShape, ProxyHeaders,
    StreamBehaviorHints, StreamItem, StreamResponse, SubtitleItem, SubtitleResponse, VideoItem,
};
pub use error::{CoreError, CoreResult};
pub use introdb::{parse_introdb_segments_json, IntroDbClient, SkipSegment, SkipSegmentKind};
pub use stream_scorer::{score_stream, StreamScore};
pub use trakt::{
    ScrobbleDeduplicator, TraktClient, TraktDeviceCode, TraktScrobbleAction, TraktScrobbleItem,
    TraktTokenPollResult, TraktTokens,
};
