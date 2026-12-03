//! Stremio-compatible addon client, URL builders, and protocol models.

pub mod client;
pub mod models;
pub mod url;

#[cfg(test)]
mod tests;

pub use client::AddonClient;
pub use models::{
    BehaviorHints, CatalogExtra, CatalogResponse, ClientResolve, HomeCatalogSummary, Manifest,
    ManifestCatalog, ManifestResource, MetaBehaviorHints, MetaCastMember, MetaDetail, MetaLink,
    MetaPreview, MetaResponse, MetaTrailer, PosterShape, ProxyHeaders, StreamBehaviorHints,
    StreamItem, StreamResponse, SubtitleItem, SubtitleResponse, VideoItem,
};
pub use url::{
    addon_transport_base, build_addon_resource_url, build_catalog_url, build_episode_video_id,
    build_subtitles_url, canonical_subtitle_type, encode_addon_path_segment,
    normalize_manifest_url,
};
