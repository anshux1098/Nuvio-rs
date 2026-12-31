import type { AspectMode, SubtitleStyle } from "./player";

export interface ProfileRecord {
  profile_index: number;
  name: string;
  avatar_color_hex: string;
  avatar_id: string | null;
  avatar_url: string | null;
  uses_primary_addons: boolean;
  pin_enabled: boolean;
  is_active: boolean;
  created_at_ms: number;
  updated_at_ms: number;
}

export interface InstalledAddon {
  profile_id: number;
  manifest_url: string;
  enabled: boolean;
  sort_order: number;
}

export interface CatalogExtra {
  name: string;
  isRequired: boolean;
  options: string[];
  optionsLimit: number | null;
}

export interface ManifestCatalog {
  type: string;
  id: string;
  name: string | null;
  extra: CatalogExtra[];
}

export interface ManifestResource {
  name: string;
  types: string[];
  idPrefixes: string[];
}

export interface Manifest {
  id: string;
  name: string;
  version: string;
  description: string;
  logo: string | null;
  types: string[];
  idPrefixes: string[];
  resources: ManifestResource[];
  catalogs: ManifestCatalog[];
}

export interface HomeCatalogSummary {
  catalogId: string;
  mediaType: string;
  name: string;
  isHomeCatalog: boolean;
  supportsSkip: boolean;
}

export interface AddonWithManifest {
  addon: InstalledAddon;
  manifest: Manifest | null;
  home_catalogs: HomeCatalogSummary[];
  error: string | null;
}

export interface MetaPreview {
  id: string;
  type: string;
  name: string;
  poster: string | null;
  banner: string | null;
  background: string | null;
  landscapePoster: string | null;
  logo: string | null;
  posterShape: "poster" | "square" | "landscape";
  description: string | null;
  releaseInfo: string | null;
  released: string | null;
  imdbRating: string | null;
  genres: string[];
  runtime: string | null;
  status: string | null;
}

export interface CatalogResponse {
  metas: MetaPreview[];
  raw_item_count: number;
  next_skip: number | null;
}

export interface ProxyHeaders {
  request: Record<string, string>;
  response: Record<string, string>;
}

export interface StreamBehaviorHints {
  bingeGroup: string | null;
  notWebReady: boolean;
  videoHash: string | null;
  videoSize: number | null;
  filename: string | null;
  proxyHeaders?: ProxyHeaders | null;
}

export interface CachedStreamLink {
  profile_id: number;
  cache_key: string;
  url: string;
  headers: Record<string, string>;
  resolution: string | null;
  updated_at_epoch_ms: number;
}

export interface LocalSearchEntry {
  media_type: string;
  content_id: string;
  name: string;
  poster: string | null;
  release_info: string | null;
  source_kind: string;
}

export interface StreamsChunkPayload {
  request_id: string;
  group: AddonStreamGroup;
}

export interface StreamScore {
  badges: string[];
  score: number;
  resolution: string | null;
  is_direct: boolean;
  is_cached: boolean;
  is_p2p: boolean;
  size_bytes?: number | null;
}

export interface StreamItem {
  name: string | null;
  title: string | null;
  description: string | null;
  url: string | null;
  infoHash: string | null;
  fileIdx: number | null;
  externalUrl: string | null;
  ytId: string | null;
  sources: string[];
  type: string | null;
  nzbUrl: string | null;
  fileMustInclude?: string | null;
  behaviorHints: StreamBehaviorHints | null;
  clientResolve: unknown | null;
  score?: StreamScore;
}

export interface P2pStartResponse {
  session_id: string;
  stream_url: string;
  file_name: string;
  file_len: number;
}

export interface TorrentCacheStats {
  size_bytes: number;
  cache_dir: string;
}

export interface TorrentStats {
  download_speed_bps: number;
  upload_speed_bps: number;
  peers: number;
  progress_percent: number;
  buffered_bytes: number;
  total_bytes: number;
  file_name: string;
}

export type SkipSegmentKind = "intro" | "recap" | "outro" | "post_credits";

export interface SkipSegment {
  kind: SkipSegmentKind;
  start_sec: number;
  end_sec: number;
}

export interface MetaCastMember {
  name: string;
  role: string | null;
  photo: string | null;
}

export interface MetaTrailer {
  id: string;
  key: string;
  name: string;
  site: string;
  size: number | null;
  type: string;
  official: boolean;
  publishedAt: string | null;
  seasonNumber: number | null;
}

export interface VideoItem {
  id: string;
  title: string;
  released: string | null;
  available: boolean;
  thumbnail: string | null;
  seasonPoster: string | null;
  season: number | null;
  episode: number | null;
  overview: string | null;
  runtimeMinutes: number | null;
  rating: number | null;
  streams: StreamItem[];
}

export interface MetaDetail {
  id: string;
  type: string;
  name: string;
  imdbId: string | null;
  poster: string | null;
  background: string | null;
  logo: string | null;
  description: string | null;
  releaseInfo: string | null;
  status: string | null;
  imdbRating: string | null;
  runtime: string | null;
  genres: string[];
  director: string[];
  writer: string[];
  cast: MetaCastMember[];
  trailers: MetaTrailer[];
  videos: VideoItem[];
}

export interface MetaResponse {
  meta: MetaDetail;
}

export interface SubtitleItem {
  id: string;
  url: string;
  lang: string;
  label: string | null;
}

export interface WatchProgressEntry {
  profile_id: number;
  progress_key: string;
  content_id: string;
  content_type: string;
  video_id: string;
  title: string;
  poster: string | null;
  backdrop: string | null;
  season_number: number | null;
  episode_number: number | null;
  episode_title: string | null;
  position_ms: number;
  duration_ms: number;
  progress_percent: number;
  is_completed: boolean;
  last_updated_epoch_ms: number;
}

export interface UpsertWatchProgress {
  content_id: string;
  content_type: string;
  video_id: string;
  title: string;
  poster: string | null;
  backdrop: string | null;
  season_number: number | null;
  episode_number: number | null;
  episode_title: string | null;
  position_ms: number;
  duration_ms: number;
  is_ended: boolean;
  last_updated_epoch_ms: number | null;
}

export interface LibraryItem {
  profile_id: number;
  item_key: string;
  content_id: string;
  content_type: string;
  name: string;
  poster: string | null;
  banner: string | null;
  logo: string | null;
  description: string | null;
  release_info: string | null;
  imdb_rating: string | null;
  genres: string[];
  addon_base_url: string | null;
  saved_at_epoch_ms: number;
}

export interface LibraryItemInput {
  content_id: string;
  content_type: string;
  name: string;
  poster: string | null;
  banner: string | null;
  logo: string | null;
  description: string | null;
  release_info: string | null;
  imdb_rating: string | null;
  genres: string[];
  addon_base_url: string | null;
  saved_at_epoch_ms: number | null;
}

export interface LibraryToggleResult {
  saved: boolean;
  item: LibraryItem | null;
}

export interface SearchAddonGroup {
  addon_id: string;
  addon_name: string;
  manifest_url: string;
  catalog_id: string;
  catalog_name: string;
  media_type: string;
  metas: MetaPreview[];
}

export interface AddonStreamGroup {
  addon_id: string;
  addon_name: string;
  manifest_url: string;
  streams: StreamItem[];
}

export interface AddonSubtitleGroup {
  addon_id: string;
  addon_name: string;
  manifest_url: string;
  subtitles: SubtitleItem[];
}

export type SubtitleMode = "internal" | "addon" | "disabled";

export type GraphicsProfile = "low_memory" | "balanced" | "high_quality";
export type HwdecMode = "auto_safe" | "software";

export interface PlayerSettings {
  default_aspect_mode: AspectMode;
  preferred_audio_lang: string | null;
  preferred_subtitle_lang: string | null;
  subtitle_style: SubtitleStyle;
  skip_intro_enabled: boolean;
  auto_skip_types: string[];
  p2p_enabled: boolean;
  hidden_home_catalogs: string[];
  custom_home_catalog_order: string[];
  graphics_profile: GraphicsProfile;
  hwdec_mode: HwdecMode;
  ambient_screensaver_enabled: boolean;
  blur_unwatched_episodes: boolean;
  map_dv7_to_hevc: boolean;
  nvidia_rtx_super_resolution_enabled: boolean;
  nvidia_rtx_hdr_enabled: boolean;
  auto_select_enabled: boolean;
  auto_select_max_resolution: string;
  auto_select_prefer_cached: boolean;
  auto_select_exclude_dv: boolean;
  auto_select_exclude_hdr: boolean;
  auto_select_max_size_gb: number | null;
  external_player_preset: string;
  external_player_path: string | null;
  discover_last_type: string | null;
  discover_last_catalog_key: string | null;
  discover_last_genre: string | null;
  discord_rpc_enabled: boolean;
  discord_client_id: string | null;
  watch_party_relay_url: string | null;
  watch_party_nickname: string | null;
  hover_preview_mode: "fast" | "cinema" | "off" | string;
  hover_preview_sound: boolean;
  instant_play_mode: boolean;
  smart_rewind_subtitles: boolean;
  ambient_tint_enabled: boolean;
}

export interface RankedPick {
  rank: number;
  reasonLabel: string;
  item: MetaPreview;
}

export interface MoodShelf {
  id: string;
  title: string;
  subtitle: string;
  items: MetaPreview[];
}

export interface SurprisePick {
  reasonLabel: string;
  item: MetaPreview;
}

export interface HomeDiscoveryFeed {
  topTen: RankedPick[];
  moodRows: MoodShelf[];
  surprisePick: SurprisePick | null;
}

export interface HandoffPayload {
  url: string;
  headers: Record<string, string>;
  title: string;
  subtitle?: string | null;
  contentId: string;
  contentType: string;
  videoId: string;
  imdbId?: string | null;
  poster?: string | null;
  backdrop?: string | null;
  seasonNumber?: number | null;
  episodeNumber?: number | null;
  episodeTitle?: string | null;
  positionMs: number;
  audioLang?: string | null;
  subLang?: string | null;
  sentAtMs?: number;
}

export interface HandoffReceiverInfo {
  receiveUrl: string;
  port: number;
}

export type OfflineDownloadStatus =
  | "queued"
  | "downloading"
  | "paused"
  | "completed"
  | "failed";

export interface OfflineDownloadRecord {
  id: string;
  profile_id: number;
  content_id: string;
  content_type: string;
  video_id: string;
  title: string;
  episode_title: string | null;
  season_number: number | null;
  episode_number: number | null;
  poster: string | null;
  backdrop: string | null;
  file_path: string;
  file_name: string;
  source_kind: string;
  source_url: string | null;
  info_hash: string | null;
  file_idx: number | null;
  file_must_include: string | null;
  sources_json: string;
  headers_json: string;
  status: OfflineDownloadStatus | string;
  bytes_downloaded: number;
  total_bytes: number | null;
  error: string | null;
  created_at_ms: number;
  updated_at_ms: number;
}

export interface DownloadsSnapshotDto {
  items: OfflineDownloadRecord[];
  totalDiskBytes: number;
  downloadsDir: string;
}

export interface StartDownloadInput {
  contentId: string;
  contentType: string;
  videoId: string;
  title: string;
  episodeTitle: string | null;
  seasonNumber: number | null;
  episodeNumber: number | null;
  poster: string | null;
  backdrop: string | null;
  url: string | null;
  headers: Record<string, string> | null;
  infoHash: string | null;
  fileIdx: number | null;
  fileMustInclude: string | null;
  sources: string[] | null;
  suggestedFileName: string | null;
  totalBytes: number | null;
}

export interface WatchPartySyncPayload {
  playing: boolean;
  position_sec: number;
  speed: number;
  video_id: string | null;
  title: string | null;
  sent_at_ms: number;
}

export interface WatchPartyStatus {
  connected: boolean;
  is_host: boolean;
  room_code: string | null;
  server_url: string | null;
  share_url: string | null;
  nickname: string;
  client_id: string;
  peer_count: number;
}

export type WatchPartyUiEvent =
  | { event: "status_changed"; status: WatchPartyStatus }
  | {
      event: "remote_sync";
      sender_id: string;
      sender_name: string;
      state: WatchPartySyncPayload;
    }
  | { event: "chat_message"; sender_name: string; text: string; ts_ms: number }
  | { event: "notice"; message: string };

export interface LocalMediaPlayResult {
  session_id: string;
  stream_url: string;
  file_name: string;
  parsed_title: string;
  season_number: number | null;
  episode_number: number | null;
}

export interface CalendarEpisodeItem {
  content_id: string;
  content_type: string;
  series_title: string;
  series_poster: string | null;
  video_id: string;
  episode_title: string;
  season_number: number;
  episode_number: number;
  thumbnail: string | null;
  released_iso: string;
  released_epoch_ms: number;
}

export interface ContentTrackPref {
  profile_id: number;
  content_id: string;
  audio_lang: string | null;
  sub_lang: string | null;
  sub_disabled: boolean;
  updated_at_epoch_ms: number;
}

export interface UpsertContentTrackPref {
  content_id: string;
  audio_lang: string | null;
  sub_lang: string | null;
  sub_disabled: boolean;
}

export interface DiagnosticsSummary {
  app_version: string;
  target_arch: string;
  target_os: string;
  graphics_profile: GraphicsProfile;
  hwdec_mode: HwdecMode;
  log_dir: string;
  cache_dir: string;
  cache_size_bytes: number;
}

export interface UpdateCheckResult {
  current_version: string;
  latest_version: string;
  update_available: boolean;
  release_url: string;
  download_url: string | null;
  asset_name: string | null;
  portable_url?: string | null;
  portable_asset_name?: string | null;
  notes: string | null;
  source: string;
}

export interface TrackPreference {
  content_id: string;
  audio_track_id: number | null;
  audio_lang: string | null;
  subtitle_mode: SubtitleMode;
  subtitle_track_id: number | null;
  subtitle_lang: string | null;
  addon_subtitle_url: string | null;
  subtitle_delay_sec: number;
}

export interface TraktStatusResponse {
  connected: boolean;
  client_id: string;
  has_client_secret: boolean;
  expires_at_epoch_sec: number | null;
}

export interface TraktDeviceCode {
  device_code: string;
  user_code: string;
  verification_url: string;
  expires_in: number;
  interval: number;
}

export type TraktTokenPollStatus =
  | "authorized"
  | "pending"
  | "slow_down"
  | "expired"
  | "denied";

export interface TraktDevicePollResponse {
  status: TraktTokenPollStatus;
  expires_at_epoch_sec: number | null;
}

export type TraktScrobbleAction = "start" | "pause" | "stop";

export interface TraktSyncReport {
  pulled_watched_movies: number;
  pulled_watched_episodes: number;
  pushed_watched_movies: number;
  pushed_watched_episodes: number;
  pulled_watchlist: number;
  pushed_watchlist: number;
  synced_at_epoch_sec: number;
}

export interface BootstrapPayload {
  active_profile: ProfileRecord;
  profiles: ProfileRecord[];
  addons: AddonWithManifest[];
  continue_watching: WatchProgressEntry[];
  watched_keys: string[];
  library_items: LibraryItem[];
  settings: PlayerSettings;
  trakt_connected: boolean;
}

export interface NextEpisodeTargetInfo {
  videoId: string;
  title: string;
  seasonNumber: number | null;
  episodeNumber: number | null;
  backdrop: string | null;
}

export interface StreamPreferenceHint {
  preferP2p: boolean;
  resolution: string | null;
  bingeGroup?: string | null;
}

export interface MarkWatchedInput {
  content_id: string;
  content_type: string;
  video_id: string;
  title: string;
  poster: string | null;
  backdrop: string | null;
  season_number: number | null;
  episode_number: number | null;
  episode_title: string | null;
  duration_ms: number | null;
}

export interface PlayerLaunchTarget {
  url: string;
  headers?: Record<string, string> | null;
  linkCacheKey?: string | null;
  fallbackStreams?: StreamItem[];
  fallbackReason?: string | null;
  title: string;
  subtitle?: string;
  contentId: string;
  contentType: string;
  videoId: string;
  imdbId?: string | null;
  p2pSessionId?: string | null;
  localSessionId?: string | null;
  videoSizeBytes?: number | null;
  poster: string | null;
  backdrop?: string | null;
  logo?: string | null;
  cast?: MetaCastMember[];
  plot?: string | null;
  seasonNumber: number | null;
  episodeNumber: number | null;
  episodeTitle: string | null;
  resumePositionMs: number;
  showTestBar?: boolean;
  episodesQueue?: NextEpisodeTargetInfo[];
  preferredStreamHint?: StreamPreferenceHint | null;
}
