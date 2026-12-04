//! Core domain models, Stremio addon client, metadata types, and sync models.
//!
//! This crate is UI-agnostic and contains zero Tauri or frontend dependencies.

pub mod addon;
pub mod aggregator;
pub mod error;
pub(crate) mod http;
pub mod introdb;
pub mod stream_scorer;
pub mod trakt;

pub use addon::{
    AddonClient, BehaviorHints, CatalogExtra, CatalogResponse, ClientResolve, HomeCatalogSummary,
    Manifest, ManifestCatalog, ManifestResource, MetaBehaviorHints, MetaCastMember, MetaDetail,
    MetaLink, MetaPreview, MetaResponse, MetaTrailer, PosterShape, ProxyHeaders,
    StreamBehaviorHints, StreamItem, StreamResponse, SubtitleItem, SubtitleResponse, VideoItem,
};
pub use aggregator::{
    AddonAggregator, AddonStreamGroup, AddonSubtitleGroup, AddonTarget, ScoredStreamItem,
    SearchAddonGroup,
};
pub use error::{CoreError, CoreResult};
pub use introdb::{parse_introdb_segments_json, IntroDbClient, SkipSegment, SkipSegmentKind};
pub use stream_scorer::{score_stream, StreamScore};
pub use trakt::{
    ScrobbleDeduplicator, TraktClient, TraktDeviceCode, TraktScrobbleAction, TraktScrobbleItem,
    TraktScrobbleOutcome, TraktScrobbleService, TraktSessionTokens, TraktTokenPollResult,
    TraktTokens,
};
