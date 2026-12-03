//! Core domain models, Stremio addon client, metadata types, and sync models.
//!
//! This crate is UI-agnostic and contains zero Tauri or frontend dependencies.

pub mod addon;
pub mod error;
pub mod metadata;
pub mod sync;

pub use addon::{
    AddonClient, BehaviorHints, CatalogExtra, CatalogResponse, ClientResolve, Manifest,
    ManifestCatalog, ManifestResource, MetaBehaviorHints, MetaCastMember, MetaDetail, MetaLink,
    MetaPreview, MetaResponse, MetaTrailer, PosterShape, ProxyHeaders, StreamBehaviorHints,
    StreamItem, StreamResponse, SubtitleItem, SubtitleResponse, VideoItem,
};
pub use error::{CoreError, CoreResult};
