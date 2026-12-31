//! Core domain models, Stremio addon client, metadata types, and sync models.
//!
//! This crate is UI-agnostic and contains zero Tauri or frontend dependencies.

pub mod addon;
pub mod aggregator;
pub mod aniskip;
pub mod discord;
pub mod discovery;
pub mod error;
pub(crate) mod http;
pub mod introdb;
pub mod stream_cache;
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
pub use aniskip::{merge_skip_segments, AniSkipClient};
pub use discord::{
    build_handshake_payload, build_set_activity_payload, encode_ipc_frame, DiscordActivityInput,
    DEFAULT_DISCORD_CLIENT_ID, DISCORD_OPCODE_CLOSE, DISCORD_OPCODE_FRAME,
    DISCORD_OPCODE_HANDSHAKE,
};
pub use discovery::{
    build_mood_rows, build_top_ten_picks, compute_reason_label, pick_surprise_me, MoodShelf,
    RankedPick, SurprisePick,
};
pub use error::{CoreError, CoreResult};
pub use introdb::{parse_introdb_segments_json, IntroDbClient, SkipSegment, SkipSegmentKind};
pub use stream_cache::{
    next_episode_video_id, PersistentStreamCache, StreamCache, StreamCacheLookup,
    StreamCacheStats, NEGATIVE_STREAM_TTL_SECS, STREAM_FRESH_TTL_SECS, STREAM_SWR_GRACE_SECS,
};
pub use stream_scorer::{
    canonical_stream_key, deduplicate_and_filter_scored, is_cam_or_ts_release,
    is_low_bitrate_fake, score_stream, select_best_stream_index, AutoSelectRules, StreamScore,
};
pub use trakt::{
    ScrobbleDeduplicator, TraktClient, TraktDeviceCode, TraktHistoryPush, TraktIds, TraktMediaRef,
    TraktScrobbleAction, TraktScrobbleItem, TraktScrobbleOutcome, TraktScrobbleService,
    TraktSessionTokens, TraktSyncEpisodeTarget, TraktSyncReport, TraktSyncShowTarget,
    TraktTokenPollResult, TraktTokens, TraktWatchedEpisode, TraktWatchedMovie, TraktWatchedSeason,
    TraktWatchedShow, TraktWatchlistItem, TraktWatchlistPush,
};
