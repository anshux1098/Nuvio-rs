import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  AspectMode,
  PlayerCommand,
  PlayerErrorPayload,
  PlayerInitStatus,
  PlayerSnapshot,
  VideoAdjustments,
} from "../types/player";
import { DEFAULT_VIDEO_ADJUSTMENTS } from "../types/player";
import {
  isEphemeralLoopbackProxyUrl,
  prepareHttpStreamForPlayback,
} from "../utils/httpProxy";
import type {
  AddonStreamGroup,
  AddonSubtitleGroup,
  ContentTrackPref,
  MarkWatchedInput,
  MetaResponse,
  NextEpisodeTargetInfo,
  P2pStartResponse,
  PlayerLaunchTarget,
  PlayerSettings,
  SkipSegment,
  SkipSegmentKind,
  StreamItem,
  StreamPreferenceHint,
  SubtitleItem,
  SubtitleMode,
  TorrentStats,
  TrackPreference,
  TraktScrobbleAction,
  UpsertContentTrackPref,
  UpsertWatchProgress,
  WatchPartyStatus,
  WatchPartySyncPayload,
  WatchPartyUiEvent,
} from "../types/stremio";
import {
  buildOrderedEpisodesQueue,
  findNextEpisode,
  resolveEpisodeIdentity,
} from "../utils/episodes";
import { optimizeImageUrl } from "../utils/imageUrl";
import {
  IconArrowLeft,
  IconAspect,
  IconAudio,
  IconCamera,
  IconChapters,
  IconChevronLeft,
  IconClose,
  IconEpisodes,
  IconExitFullscreen,
  IconFastForward,
  IconForward,
  IconFullscreen,
  IconInfo,
  IconKeyboard,
  IconMore,
  IconMute,
  IconNext,
  IconParty,
  IconPause,
  IconPicture,
  IconPin,
  IconPiP,
  IconPlay,
  IconRewind,
  IconSkip,
  IconSleep,
  IconSources,
  IconSpeed,
  IconStats,
  IconSubtitles,
  IconVolume,
} from "./Icons";

const SAMPLE_HLS_URL = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";
const HUD_IDLE_HIDE_MS = 3500;
const SKIP_AUTO_HIDE_MS = 10000;
const NEXT_EPISODE_COUNTDOWN_SEC = 10;
const PROGRESS_SAVE_INTERVAL_MS = 15000;
const SPEED_PRESETS = [0.5, 0.75, 1, 1.25, 1.5, 2];
const ASPECT_OPTIONS: { mode: AspectMode; label: string; desc: string }[] = [
  { mode: "fit", label: "Fit", desc: "Preserve original aspect ratio" },
  { mode: "zoom", label: "Zoom", desc: "Fill screen without distortion" },
  { mode: "stretch", label: "Stretch", desc: "Stretch to fill window" },
];

type ActivePopover =
  | "audio"
  | "subtitles"
  | "video"
  | "episodes"
  | "chapters"
  | "sources"
  | "watch_party"
  | "sleep"
  | "speed"
  | "aspect"
  | "insight"
  | "more"
  | null;

function isSecondaryPopover(popover: ActivePopover): boolean {
  return (
    popover === "video" ||
    popover === "chapters" ||
    popover === "watch_party" ||
    popover === "sleep" ||
    popover === "speed" ||
    popover === "aspect" ||
    popover === "insight"
  );
}
const HOLD_TO_SPEED_MS = 220;
const HOLD_TO_SPEED_RATE = 2.0;
type SleepTimerMode = "off" | "15" | "30" | "60" | "end_of_episode";

const SLEEP_TIMER_OPTIONS: { mode: SleepTimerMode; label: string; desc: string }[] = [
  { mode: "off", label: "Off", desc: "Disable sleep timer" },
  { mode: "15", label: "15 min", desc: "Pause and return Home after 15 minutes" },
  { mode: "30", label: "30 min", desc: "Pause and return Home after 30 minutes" },
  { mode: "60", label: "60 min", desc: "Pause and return Home after 60 minutes" },
  { mode: "end_of_episode", label: "End of Episode", desc: "Stop cleanly when current video ends" },
];

interface FlattenedSourceOption {
  key: string;
  addonName: string;
  stream: StreamItem;
  isDirect: boolean;
  peersLabel: string | null;
}

function extractPeersLabel(stream: StreamItem): string | null {
  const haystack = `${stream.title ?? ""} ${stream.description ?? ""}`;
  const match = haystack.match(/(?:👤|👥|seeders?:?\s*|peers?:?\s*|\bS:?\s*)(\d+)/i);
  return match ? `${match[1]} peers` : null;
}

function matchesTrackLangOrTitle(
  track: { language: string | null; title: string | null },
  preferred: string | null
): boolean {
  return matchesLanguage(track.language, preferred) || matchesLanguage(track.title, preferred);
}

function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 KB/s";
  const mb = bps / (1024 * 1024);
  if (mb >= 1) return `${mb.toFixed(1)} MB/s`;
  return `${Math.round(bps / 1024)} KB/s`;
}

function skipLabel(kind: SkipSegmentKind): string {
  switch (kind) {
    case "intro":
      return "Skip Intro (Enter)";
    case "recap":
      return "Skip Recap (Enter)";
    case "outro":
      return "Skip Outro (Enter)";
    case "post_credits":
      return "Skip Post-Credits (Enter)";
  }
}

function skipKey(seg: SkipSegment): string {
  return `${seg.kind}:${seg.start_sec}:${seg.end_sec}`;
}

function skipSegmentShortLabel(kind: SkipSegmentKind | string): string {
  switch (kind) {
    case "intro":
      return "Intro";
    case "recap":
      return "Recap";
    case "outro":
      return "Outro";
    case "credits":
      return "Credits";
    case "post_credits":
      return "Post-Credits";
    default:
      return kind.replace(/_/g, " ");
  }
}

function skipSegmentBarClass(kind: SkipSegmentKind | string): string {
  switch (kind) {
    case "intro":
      return "bg-amber-400/80";
    case "recap":
      return "bg-sky-400/80";
    case "outro":
    case "credits":
      return "bg-emerald-400/80";
    case "post_credits":
      return "bg-purple-400/80";
    default:
      return "bg-white/60";
  }
}

function skipSegmentDotClass(kind: SkipSegmentKind | string): string {
  switch (kind) {
    case "intro":
      return "bg-amber-400";
    case "recap":
      return "bg-sky-400";
    case "outro":
    case "credits":
      return "bg-emerald-400";
    case "post_credits":
      return "bg-purple-400";
    default:
      return "bg-white/70";
  }
}

function skipSegmentTextClass(kind: SkipSegmentKind | string): string {
  switch (kind) {
    case "intro":
      return "text-amber-300";
    case "recap":
      return "text-sky-300";
    case "outro":
    case "credits":
      return "text-emerald-300";
    case "post_credits":
      return "text-purple-300";
    default:
      return "text-white/80";
  }
}

const PLAYER_SHORTCUTS: { keys: string; label: string }[] = [
  { keys: "Space", label: "Play / Pause" },
  { keys: "Hold Space", label: "2× speed while held" },
  { keys: "← / →", label: "Seek -10s / +10s" },
  { keys: "↑ / ↓", label: "Volume +5% / -5%" },
  { keys: "M", label: "Mute / Unmute" },
  { keys: "F", label: "Toggle fullscreen" },
  { keys: "P", label: "Mini-Player (PiP)" },
  { keys: "A", label: "Audio tracks" },
  { keys: "S", label: "Subtitles & delay" },
  { keys: "E", label: "Episodes drawer" },
  { keys: "C", label: "Chapters menu" },
  { keys: "Q", label: "Switch source" },
  { keys: "G / H", label: "Subtitle delay -0.1s / +0.1s" },
  { keys: "V", label: "Picture adjustments" },
  { keys: "W", label: "Watch Party" },
  { keys: "I", label: "Stats for Nerds" },
  { keys: "F12", label: "Take screenshot" },
  { keys: "Enter", label: "Skip active segment" },
  { keys: "N", label: "Next episode (Shift+N anytime)" },
  { keys: "?", label: "Toggle shortcuts" },
  { keys: "Esc", label: "Close menu / Exit player" },
];

const INITIAL_SNAPSHOT: PlayerSnapshot = {
  position_sec: 0,
  duration_sec: 0,
  buffered_sec: 0,
  paused: true,
  volume: 100,
  muted: false,
  speed: 1,
  aspect_mode: "fit",
  subtitle_delay_sec: 0,
  audio_delay_sec: 0,
  night_mode: false,
  dialogue_boost: false,
  video_adjustments: DEFAULT_VIDEO_ADJUSTMENTS,
  stats: null,
  audio_tracks: [],
  subtitle_tracks: [],
  active_audio_id: null,
  active_sub_id: null,
  active_secondary_sub_id: null,
  eof_reached: false,
  error: null,
};

function isHttpPlayableStream(stream: StreamItem): boolean {
  const raw = stream.url?.trim().toLowerCase() ?? "";
  return raw.startsWith("http://") || raw.startsWith("https://");
}

function isP2pPlayableStream(stream: StreamItem): boolean {
  const raw = stream.url?.trim().toLowerCase() ?? "";
  return (
    raw.startsWith("magnet:") ||
    raw.startsWith("torrent://") ||
    Boolean(stream.infoHash && stream.infoHash.trim() !== "")
  );
}

function pickBestNextEpisodeStream(
  groups: AddonStreamGroup[],
  hint: StreamPreferenceHint | null | undefined,
  p2pEnabled: boolean
): StreamItem | null {
  const candidates = groups
    .flatMap((g) => g.streams)
    .filter((s) => isHttpPlayableStream(s) || (p2pEnabled && isP2pPlayableStream(s)));
  if (candidates.length === 0) return null;

  const rank = (s: StreamItem) => {
    const isP2p = isP2pPlayableStream(s) && !isHttpPlayableStream(s);
    const matchesBinge =
      hint?.bingeGroup && s.behaviorHints?.bingeGroup === hint.bingeGroup ? 25_000 : 0;
    const matchesKind = hint ? (isP2p === hint.preferP2p ? 10_000 : 0) : 0;
    const matchesRes =
      hint?.resolution && s.score?.resolution === hint.resolution ? 2_500 : 0;
    return matchesBinge + matchesKind + matchesRes + (s.score?.score ?? 0);
  };

  candidates.sort((a, b) => rank(b) - rank(a));
  return candidates[0] ?? null;
}

function computeProgressPercent(snap: PlayerSnapshot): number {
  if (snap.duration_sec <= 0 || !Number.isFinite(snap.position_sec)) return 0;
  return Math.max(0, Math.min(100, (snap.position_sec / snap.duration_sec) * 100));
}

function matchesLanguage(trackLang: string | null, preferred: string | null): boolean {
  if (!trackLang || !preferred) return false;
  const a = trackLang.trim().toLowerCase();
  const b = preferred.trim().toLowerCase();
  if (!a || !b) return false;
  return a === b || a.startsWith(b) || b.startsWith(a);
}

function formatAspectLabel(mode: AspectMode): string {
  switch (mode) {
    case "fit":
      return "Fit";
    case "zoom":
      return "Zoom";
    case "stretch":
      return "Stretch";
  }
}

function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return "00:00";
  const total = Math.floor(seconds);
  const hrs = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return hrs > 0 ? `${hrs}:${pad(mins)}:${pad(secs)}` : `${pad(mins)}:${pad(secs)}`;
}

function normalizeError(err: unknown): PlayerErrorPayload {
  if (typeof err === "object" && err !== null && "message" in err) {
    const record = err as Partial<PlayerErrorPayload>;
    return {
      code: record.code ?? "PLAYER_ERROR",
      message: String(record.message ?? "Unknown player error"),
      detail: String(record.detail ?? ""),
      dll_search_paths: Array.isArray(record.dll_search_paths)
        ? record.dll_search_paths.map(String)
        : [],
    };
  }
  return {
    code: "PLAYER_ERROR",
    message: typeof err === "string" ? err : "Playback command failed",
    detail: "",
    dll_search_paths: [],
  };
}

interface AddonSubOption {
  addonName: string;
  sub: SubtitleItem;
}

interface PlayerOverlayProps {
  target: PlayerLaunchTarget;
  settings: PlayerSettings;
  profileIndex?: number;
  traktConnected: boolean;
  onSettingsChanged?: (next: PlayerSettings) => void;
  onReplaceTarget?: (next: PlayerLaunchTarget) => void;
  onClose: () => void;
}

export function PlayerOverlay({
  target,
  settings,
  profileIndex = 1,
  traktConnected,
  onSettingsChanged,
  onReplaceTarget,
  onClose,
}: PlayerOverlayProps) {
  const [streamUrl, setStreamUrl] = useState<string>(target.url || SAMPLE_HLS_URL);
  const [snapshot, setSnapshot] = useState<PlayerSnapshot>(INITIAL_SNAPSHOT);
  const [isFullscreen, setIsFullscreen] = useState<boolean>(false);
  const [miniMode, setMiniMode] = useState<boolean>(false);
  const [alwaysOnTop, setAlwaysOnTop] = useState<boolean>(false);
  const [statsEnabled, setStatsEnabled] = useState<boolean>(false);
  const [hudVisible, setHudVisible] = useState<boolean>(true);
  const [activePopover, setActivePopover] = useState<ActivePopover>(null);
  const [showShortcuts, setShowShortcuts] = useState<boolean>(false);
  const [hoverPreview, setHoverPreview] = useState<{ sec: number; pct: number } | null>(null);
  const [liveSubFontSize, setLiveSubFontSize] = useState<number>(
    settings.subtitle_style.font_size
  );
  const volumeStorageKey = `nuvio_volume_p${profileIndex}`;
  const volumeRestoredRef = useRef<boolean>(false);
  const [playerError, setPlayerError] = useState<PlayerErrorPayload | null>(null);
  const [scrubSec, setScrubSec] = useState<number | null>(null);
  const [addonSubtitles, setAddonSubtitles] = useState<AddonSubOption[]>([]);
  const [selectedAddonSubUrl, setSelectedAddonSubUrl] = useState<string>("");
  const [savedTrackPref, setSavedTrackPref] = useState<TrackPreference | null>(null);
  const [savedContentTrackPref, setSavedContentTrackPref] = useState<ContentTrackPref | null>(
    null
  );
  const [trackPrefsLoaded, setTrackPrefsLoaded] = useState<boolean>(false);
  const [p2pStats, setP2pStats] = useState<TorrentStats | null>(null);
  const [skipSegments, setSkipSegments] = useState<SkipSegment[]>([]);
  const [dismissedSkipKeys, setDismissedSkipKeys] = useState<Record<string, boolean>>({});
  const [skipAutoHidden, setSkipAutoHidden] = useState<boolean>(false);
  const [toastMessage, setToastMessage] = useState<string | null>(null);
  const [nextEpCountdown, setNextEpCountdown] = useState<number | null>(null);
  const [nextEpStarting, setNextEpStarting] = useState<boolean>(false);
  const [cancelledNextEpVideoId, setCancelledNextEpVideoId] = useState<string | null>(null);
  const [fallbackEpisodesQueue, setFallbackEpisodesQueue] = useState<NextEpisodeTargetInfo[]>(
    []
  );
  const [sourceGroups, setSourceGroups] = useState<AddonStreamGroup[] | null>(null);
  const [sourcesLoading, setSourcesLoading] = useState<boolean>(false);
  const [sourcesError, setSourcesError] = useState<string | null>(null);
  const [switchingSourceKey, setSwitchingSourceKey] = useState<string | null>(null);
  const [sleepMode, setSleepMode] = useState<SleepTimerMode>("off");
  const [sleepRemainingSec, setSleepRemainingSec] = useState<number | null>(null);
  const [audioOnlyMode, setAudioOnlyMode] = useState<boolean>(false);
  const audioOnlyRef = useRef<boolean>(false);
  audioOnlyRef.current = audioOnlyMode;
  const [fallbackReasonPill, setFallbackReasonPill] = useState<string | null>(null);
  const [drawerSeason, setDrawerSeason] = useState<number | null>(null);
  const [episodeSwitchId, setEpisodeSwitchId] = useState<string | null>(null);
  const [holdSpeedActive, setHoldSpeedActive] = useState<boolean>(false);
  const [watchPartyStatus, setWatchPartyStatus] = useState<WatchPartyStatus>({
    connected: false,
    is_host: false,
    room_code: null,
    server_url: null,
    share_url: null,
    nickname: settings.watch_party_nickname ?? "Nuvio Viewer",
    client_id: "",
    peer_count: 0,
  });
  const [wpNicknameInput, setWpNicknameInput] = useState<string>(
    settings.watch_party_nickname ?? "Nuvio Viewer"
  );
  const [wpServerInput, setWpServerInput] = useState<string>(
    settings.watch_party_relay_url ?? ""
  );
  const [wpRoomInput, setWpRoomInput] = useState<string>("");
  const [wpBusy, setWpBusy] = useState<boolean>(false);
  const [wpError, setWpError] = useState<string | null>(null);
  const [wpChatInput, setWpChatInput] = useState<string>("");
  const [wpChatMessages, setWpChatMessages] = useState<
    { sender: string; text: string; ts_ms: number }[]
  >([]);

  const idleTimerRef = useRef<number | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const holdTimerRef = useRef<number | null>(null);
  const holdTriggeredRef = useRef<boolean>(false);
  const holdRestoreSpeedRef = useRef<number>(1);
  const suppressNextCenterClickRef = useRef<boolean>(false);
  const resumeSoughtRef = useRef<boolean>(false);
  const initialPrefsAppliedRef = useRef<boolean>(false);
  const addonSubRestoredRef = useRef<boolean>(false);
  const savedTrackPrefRef = useRef<TrackPreference | null>(null);
  const savedContentTrackPrefRef = useRef<ContentTrackPref | null>(null);
  const sleepTriggeredRef = useRef<boolean>(false);
  const autoSkippedKeysRef = useRef<Set<string>>(new Set());
  const traktStartedRef = useRef<boolean>(false);
  const snapshotRef = useRef<PlayerSnapshot>(INITIAL_SNAPSHOT);
  const activeUrlRef = useRef<string>(target.url);
  const closedExplicitlyRef = useRef<boolean>(false);
  const mountedRef = useRef<boolean>(false);
  const unmountCleanupTimerRef = useRef<number | null>(null);
  const autoPlayTriggeredForRef = useRef<string | null>(null);
  const watchPartyConnectedRef = useRef<boolean>(false);
  const suppressWpBroadcastUntilRef = useRef<number>(0);
  const activePopoverRef = useRef<ActivePopover>(null);
  const showShortcutsRef = useRef<boolean>(false);
  const prefetchedStreamsRef = useRef<Map<string, AddonStreamGroup[]>>(new Map());
  const prefetchingVideoIdRef = useRef<string | null>(null);
  const fallbackInFlightRef = useRef<boolean>(false);
  const fallbackFetchedForRef = useRef<string | null>(null);
  const loadingNewStreamRef = useRef<boolean>(false);
  const scrubCommittedRef = useRef<boolean>(false);

  const hasDuration = snapshot.duration_sec > 0;
  const isPaused = snapshot.paused;
  const targetUrl = target.url;
  const targetHeaders = target.headers ?? null;
  const targetHeadersKey = targetHeaders ? JSON.stringify(targetHeaders) : "";
  const targetHeadersRef = useRef<Record<string, string> | null>(targetHeaders);
  targetHeadersRef.current = targetHeaders;
  const targetLinkCacheKey = target.linkCacheKey ?? null;
  const targetFallbackStreams = target.fallbackStreams;
  const targetVideoId = target.videoId;
  const targetContentId = target.contentId;
  const targetContentType = target.contentType;
  const targetImdbId = target.imdbId ?? null;
  const targetSeason = target.seasonNumber;
  const targetEpisode = target.episodeNumber;
  const targetEpisodeTitle = target.episodeTitle;
  const targetTitle = target.title;
  const targetPoster = target.poster;
  const targetBackdrop = target.backdrop ?? null;
  const targetP2pSessionId = target.p2pSessionId ?? null;
  const targetLocalSessionId = target.localSessionId ?? null;
  const targetResumeMs = target.resumePositionMs;
  const targetEpisodesQueue = target.episodesQueue;
  const targetPreferredHint = target.preferredStreamHint ?? null;

  const resolvedEpisode = resolveEpisodeIdentity({
    imdbId: targetImdbId,
    contentId: targetContentId,
    videoId: targetVideoId,
    seasonNumber: targetSeason,
    episodeNumber: targetEpisode,
  });
  const effectiveImdbId = resolvedEpisode.imdbId;
  const effectiveSeason = resolvedEpisode.season;
  const effectiveEpisode = resolvedEpisode.episode;

  useEffect(() => {
    setStreamUrl(targetUrl || SAMPLE_HLS_URL);
    setSnapshot(INITIAL_SNAPSHOT);
    snapshotRef.current = INITIAL_SNAPSHOT;
    loadingNewStreamRef.current = true;
    setPlayerError(null);
    setAddonSubtitles([]);
    setSelectedAddonSubUrl("");
    setNextEpCountdown(null);
    setNextEpStarting(false);
    setCancelledNextEpVideoId(null);
    setDismissedSkipKeys({});
    setSkipSegments([]);
    setHoverPreview(null);
    if (audioOnlyRef.current) {
      audioOnlyRef.current = false;
      void invoke("player_command", { command: { type: "set_video_disabled", disabled: false } }).catch(() => {});
    }
    setAudioOnlyMode(false);
    autoPlayTriggeredForRef.current = null;
    fallbackInFlightRef.current = false;
  }, [targetUrl, targetVideoId]);

  useEffect(() => {
    const reason = target.fallbackReason?.trim();
    if (!reason) {
      setFallbackReasonPill(null);
      return;
    }
    setFallbackReasonPill(reason);
    const timer = window.setTimeout(() => setFallbackReasonPill(null), 9000);
    return () => window.clearTimeout(timer);
  }, [target.fallbackReason, targetUrl]);

  // Lazily fetch series episode list when launched without episodesQueue (e.g. from Home CW)
  useEffect(() => {
    if (
      (targetEpisodesQueue && targetEpisodesQueue.length > 0) ||
      !["series", "tv", "anime"].includes(targetContentType.toLowerCase()) ||
      !targetContentId
    ) {
      return;
    }
    let active = true;
    invoke<MetaResponse>("meta_fetch", {
      mediaType: targetContentType,
      id: targetContentId,
    })
      .then((res) => {
        if (!active || !res?.meta?.videos?.length) return;
        setFallbackEpisodesQueue(
          buildOrderedEpisodesQueue(res.meta.videos, res.meta.background ?? targetBackdrop)
        );
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, [targetBackdrop, targetContentId, targetContentType, targetEpisodesQueue]);

  useEffect(() => {
    setSourceGroups(null);
    setSourcesError(null);
    setSwitchingSourceKey(null);
  }, [targetVideoId]);

  useEffect(() => {
    activePopoverRef.current = activePopover;
  }, [activePopover]);

  useEffect(() => {
    showShortcutsRef.current = showShortcuts;
  }, [showShortcuts]);

  const showToast = useCallback((msg: string) => {
    setToastMessage(msg);
    if (toastTimerRef.current !== null) {
      window.clearTimeout(toastTimerRef.current);
    }
    toastTimerRef.current = window.setTimeout(() => {
      setToastMessage(null);
    }, 2200);
  }, []);

  useEffect(() => {
    return () => {
      if (toastTimerRef.current !== null) {
        window.clearTimeout(toastTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    snapshotRef.current = snapshot;
  }, [snapshot]);

  const sendTraktScrobble = useCallback(
    async (action: TraktScrobbleAction, snap: PlayerSnapshot) => {
      if (!traktConnected || !effectiveImdbId) return;
      try {
        await invoke("trakt_scrobble", {
          action,
          mediaType: targetContentType,
          imdbId: effectiveImdbId,
          season: effectiveSeason,
          episode: effectiveEpisode,
          progress: computeProgressPercent(snap),
        });
      } catch {
        // Best-effort scrobble
      }
    },
    [effectiveEpisode, effectiveImdbId, effectiveSeason, targetContentType, traktConnected]
  );

  const saveTrackPreference = useCallback(
    async (patch: Partial<TrackPreference>, snap: PlayerSnapshot, addonUrl: string) => {
      if (!targetContentId) return;
      const audioId =
        patch.audio_track_id !== undefined ? patch.audio_track_id : snap.active_audio_id;
      const audioTrack = snap.audio_tracks.find((t) => t.id === audioId);
      const subMode: SubtitleMode =
        patch.subtitle_mode ??
        (addonUrl
          ? "addon"
          : (patch.subtitle_track_id !== undefined
                ? patch.subtitle_track_id
                : snap.active_sub_id) !== null
            ? "internal"
            : "disabled");
      const subId =
        patch.subtitle_track_id !== undefined ? patch.subtitle_track_id : snap.active_sub_id;
      const subTrack = snap.subtitle_tracks.find((t) => t.id === subId);

      const pref: TrackPreference = {
        content_id: targetContentId,
        audio_track_id: audioId ?? null,
        audio_lang: patch.audio_lang ?? audioTrack?.language ?? null,
        subtitle_mode: subMode,
        subtitle_track_id: subMode === "internal" ? (subId ?? null) : null,
        subtitle_lang:
          patch.subtitle_lang ??
          (subMode === "internal" ? (subTrack?.language ?? null) : null),
        addon_subtitle_url:
          patch.addon_subtitle_url !== undefined
            ? patch.addon_subtitle_url
            : subMode === "addon" && addonUrl
              ? addonUrl
              : null,
        subtitle_delay_sec:
          patch.subtitle_delay_sec !== undefined
            ? patch.subtitle_delay_sec
            : snap.subtitle_delay_sec,
      };
      savedTrackPrefRef.current = pref;
      setSavedTrackPref(pref);
      try {
        await invoke("track_pref_save", { pref });
      } catch {
        // Best-effort track memory persistence
      }
    },
    [targetContentId]
  );

  const persistContentTrackPref = useCallback(
    async (patch: {
      audio_lang?: string | null;
      sub_lang?: string | null;
      sub_disabled?: boolean;
    }) => {
      if (!targetContentId) return;
      const existing = savedContentTrackPrefRef.current;
      const payload: UpsertContentTrackPref = {
        content_id: targetContentId,
        audio_lang:
          patch.audio_lang !== undefined ? patch.audio_lang : (existing?.audio_lang ?? null),
        sub_lang:
          patch.sub_lang !== undefined ? patch.sub_lang : (existing?.sub_lang ?? null),
        sub_disabled:
          patch.sub_disabled !== undefined
            ? patch.sub_disabled
            : (existing?.sub_disabled ?? false),
      };
      try {
        const saved = await invoke<ContentTrackPref>("content_track_pref_set", {
          pref: payload,
        });
        savedContentTrackPrefRef.current = saved;
        setSavedContentTrackPref(saved);
      } catch {
        // Best-effort per-show track memory
      }
    },
    [targetContentId]
  );

  const persistProgress = useCallback(
    async (snap: PlayerSnapshot, ended = false) => {
      if (!targetContentId || !activeUrlRef.current) return;
      const positionMs = Math.round(Math.max(0, snap.position_sec) * 1000);
      const durationMs = Math.round(Math.max(0, snap.duration_sec) * 1000);
      if (!ended && positionMs < 1000) return;

      const payload: UpsertWatchProgress = {
        content_id: targetContentId,
        content_type: targetContentType,
        video_id: targetVideoId,
        title: targetTitle,
        poster: targetPoster,
        backdrop: targetBackdrop,
        season_number: targetSeason,
        episode_number: targetEpisode,
        episode_title: targetEpisodeTitle,
        position_ms: positionMs,
        duration_ms: durationMs,
        is_ended: ended,
        last_updated_epoch_ms: null,
      };
      try {
        await invoke("watch_progress_upsert", { entry: payload });
      } catch {
        // Best-effort background persistence
      }
    },
    [
      targetBackdrop,
      targetContentId,
      targetContentType,
      targetEpisode,
      targetEpisodeTitle,
      targetPoster,
      targetSeason,
      targetTitle,
      targetVideoId,
    ]
  );

  const resetIdleTimer = useCallback(() => {
    setHudVisible(true);
    if (idleTimerRef.current !== null) {
      window.clearTimeout(idleTimerRef.current);
    }
    idleTimerRef.current = window.setTimeout(() => {
      if (activePopoverRef.current === null && !showShortcutsRef.current) {
        setHudVisible(false);
      }
    }, HUD_IDLE_HIDE_MS);
  }, []);

  useEffect(() => {
    resetIdleTimer();
    return () => {
      if (idleTimerRef.current !== null) {
        window.clearTimeout(idleTimerRef.current);
      }
    };
  }, [resetIdleTimer]);

  const sendCommand = useCallback(async (command: PlayerCommand) => {
    try {
      if (command.type === "load_url") {
        loadingNewStreamRef.current = true;
      }
      const next = await invoke<PlayerSnapshot>("player_command", { command });
      if (!loadingNewStreamRef.current || next.duration_sec === 0) {
        setSnapshot(next);
      }
      setPlayerError(null);
      if (command.type === "load_url") {
        activeUrlRef.current = command.url;
      }
      return next;
    } catch (err) {
      if (command.type === "load_url") {
        loadingNewStreamRef.current = false;
      }
      setPlayerError(normalizeError(err));
      return null;
    }
  }, []);

  useEffect(() => {
    return () => {
      if (audioOnlyRef.current) {
        audioOnlyRef.current = false;
        void sendCommand({ type: "set_video_disabled", disabled: false }).catch(() => {});
      }
    };
  }, [sendCommand]);

  const handleToggleAudioOnly = useCallback(() => {
    setAudioOnlyMode((prev) => {
      const next = !prev;
      void sendCommand({ type: "set_video_disabled", disabled: next }).catch(() => {});
      showToast(
        next ? "Audio-Only Mode ON (video decoding paused)" : "Audio-Only Mode OFF"
      );
      return next;
    });
  }, [sendCommand, showToast]);

  const attemptFallbackStream = useCallback(
    async (errPayload: PlayerErrorPayload, manual = false) => {
      if (
        fallbackInFlightRef.current ||
        !onReplaceTarget ||
        (!manual && snapshotRef.current.duration_sec > 0)
      ) {
        setPlayerError(errPayload);
        return;
      }
      fallbackInFlightRef.current = true;

      if (targetLinkCacheKey) {
        void invoke("stream_link_cache_invalidate", { cacheKey: targetLinkCacheKey }).catch(
          () => {}
        );
      }

      try {
        let candidates = [...(targetFallbackStreams ?? [])].filter(
          (s) =>
            (isHttpPlayableStream(s) && s.url?.trim() !== targetUrl) ||
            (settings.p2p_enabled && isP2pPlayableStream(s))
        );

        if (
          candidates.length === 0 &&
          targetVideoId &&
          fallbackFetchedForRef.current !== targetVideoId
        ) {
          fallbackFetchedForRef.current = targetVideoId;
          const groups = await invoke<AddonStreamGroup[]>("streams_fetch", {
            mediaType: targetContentType,
            videoId: targetVideoId,
          }).catch(() => [] as AddonStreamGroup[]);
          candidates = groups
            .flatMap((g) => g.streams)
            .filter(
              (s) =>
                (isHttpPlayableStream(s) && s.url?.trim() !== targetUrl) ||
                (settings.p2p_enabled && isP2pPlayableStream(s))
            )
            .sort((a, b) => (b.score?.score ?? 0) - (a.score?.score ?? 0));
        }

        const nextStream = candidates[0];
        if (!nextStream) {
          setPlayerError(errPayload);
          return;
        }

        const remaining = candidates.slice(1, 6);
        const nextRes = nextStream.score?.resolution || "";
        const nextKind = isHttpPlayableStream(nextStream)
          ? nextStream.score?.is_cached
            ? "Cached"
            : "Direct"
          : "P2P";
        const shortErr = (errPayload.message || "")
          .replace(/^MPV_[A-Z_]+:\s*/i, "")
          .trim()
          .toLowerCase();
        const cause = shortErr.includes("timeout") || shortErr.includes("timed out")
          ? "timed out"
          : shortErr.includes("404") || shortErr.includes("not found")
            ? "source unavailable"
            : shortErr.includes("403") || shortErr.includes("forbidden")
              ? "access denied"
              : "primary stream failed";
        const nextLabel = [nextRes, nextKind].filter(Boolean).join(" ") || "alternate source";
        const fallbackReason = `Switched to ${nextLabel} (${cause})`;
        showToast(fallbackReason);

        let nextUrl = "";
        let nextHeaders: Record<string, string> | null = null;
        let nextP2pSessionId: string | null = null;
        let nextLocalSessionId: string | null = null;
        let nextVideoSizeBytes: number | null = null;
        const isHttp = isHttpPlayableStream(nextStream);

        if (isHttp) {
          const rawUrl = nextStream.url!.trim();
          const rawHeaders = nextStream.behaviorHints?.proxyHeaders?.request ?? null;
          const rawSize =
            nextStream.behaviorHints?.videoSize ?? nextStream.score?.size_bytes ?? null;
          const prepared = await prepareHttpStreamForPlayback(rawUrl, rawHeaders, rawSize);
          nextUrl = prepared.url;
          nextHeaders = prepared.headers;
          nextLocalSessionId = prepared.localSessionId;
          nextVideoSizeBytes = prepared.videoSizeBytes;
          if (targetP2pSessionId) {
            await invoke("engine_stop_session", { sessionId: targetP2pSessionId }).catch(
              () => {}
            );
          }
        } else {
          const magnetUri =
            nextStream.url && nextStream.url.toLowerCase().startsWith("magnet:")
              ? nextStream.url
              : null;
          const p2p = await invoke<P2pStartResponse>("engine_start_p2p", {
            infoHash: nextStream.infoHash,
            fileIdx: nextStream.fileIdx,
            magnetUri,
            sources: nextStream.sources ?? [],
            fileMustInclude:
              nextStream.fileMustInclude ?? nextStream.behaviorHints?.filename ?? null,
          });
          nextUrl = p2p.stream_url;
          nextP2pSessionId = p2p.session_id;
        }

        if (!mountedRef.current || closedExplicitlyRef.current) {
          if (nextP2pSessionId) {
            void invoke("engine_stop_session", { sessionId: nextP2pSessionId }).catch(() => {});
          }
          if (nextLocalSessionId) {
            void invoke("local_media_unregister", { sessionId: nextLocalSessionId }).catch(() => {});
          }
          return;
        }
        if (targetLocalSessionId) {
          void invoke("local_media_unregister", { sessionId: targetLocalSessionId }).catch(() => {});
        }
        onReplaceTarget({
          ...target,
          url: nextUrl,
          headers: nextHeaders,
          fallbackStreams: remaining,
          fallbackReason,
          p2pSessionId: nextP2pSessionId,
          localSessionId: nextLocalSessionId,
          videoSizeBytes: nextVideoSizeBytes,
          preferredStreamHint: {
            preferP2p: !isHttp,
            resolution: nextStream.score?.resolution ?? targetPreferredHint?.resolution ?? null,
            bingeGroup:
              nextStream.behaviorHints?.bingeGroup ?? targetPreferredHint?.bingeGroup ?? null,
          },
        });
      } catch {
        setPlayerError(errPayload);
      } finally {
        fallbackInFlightRef.current = false;
      }
    },
    [
      onReplaceTarget,
      settings.p2p_enabled,
      showToast,
      target,
      targetContentType,
      targetFallbackStreams,
      targetLinkCacheKey,
      targetLocalSessionId,
      targetP2pSessionId,
      targetPreferredHint?.bingeGroup,
      targetPreferredHint?.resolution,
      targetUrl,
      targetVideoId,
    ]
  );

  // Initialize mpv, load target URL, listen to throttled snapshots, and fetch addon subtitles
  useEffect(() => {
    let mounted = true;
    mountedRef.current = true;
    if (unmountCleanupTimerRef.current !== null) {
      window.clearTimeout(unmountCleanupTimerRef.current);
      unmountCleanupTimerRef.current = null;
    }
    let unlistenSnapshot: (() => void) | undefined;
    let unlistenMpvEvent: (() => void) | undefined;
    resumeSoughtRef.current = false;
    initialPrefsAppliedRef.current = false;
    addonSubRestoredRef.current = false;
    savedTrackPrefRef.current = null;
    savedContentTrackPrefRef.current = null;
    setSavedTrackPref(null);
    setSavedContentTrackPref(null);
    setTrackPrefsLoaded(!targetContentId);
    autoSkippedKeysRef.current = new Set();
    traktStartedRef.current = false;
    closedExplicitlyRef.current = false;
    loadingNewStreamRef.current = true;

    if (targetContentId) {
      Promise.all([
        invoke<TrackPreference | null>("track_pref_get", { contentId: targetContentId })
          .then((pref) => {
            if (mounted) {
              savedTrackPrefRef.current = pref;
              setSavedTrackPref(pref);
            }
          })
          .catch(() => {}),
        invoke<ContentTrackPref | null>("content_track_pref_get", {
          contentId: targetContentId,
        })
          .then((pref) => {
            if (mounted) {
              savedContentTrackPrefRef.current = pref;
              setSavedContentTrackPref(pref);
            }
          })
          .catch(() => {}),
      ]).finally(() => {
        if (mounted) {
          setTrackPrefsLoaded(true);
        }
      });
    }

    (async () => {
      try {
        try {
          const fn = await listen<{ event?: string; reason?: string; error?: string }>(
            "mpv-event-main",
            (event) => {
              if (!mounted) return;
              const payload = event.payload;
              if (!payload) return;
              if (payload.event === "file-loaded") {
                loadingNewStreamRef.current = false;
                void invoke<PlayerSnapshot>("player_snapshot")
                  .then((fresh) => {
                    if (mounted && !loadingNewStreamRef.current) {
                      setSnapshot(fresh);
                    }
                  })
                  .catch(() => {});
              } else if (
                payload.event === "end-file" &&
                (payload.reason === "error" || Boolean(payload.error))
              ) {
                loadingNewStreamRef.current = false;
                void attemptFallbackStream({
                  code: "MPV_LOAD_FAILED",
                  message: payload.error || "Stream failed to load in player",
                  detail: activeUrlRef.current,
                  dll_search_paths: [],
                });
              }
            }
          );
          if (!mounted) {
            fn();
            return;
          }
          unlistenMpvEvent = fn;
        } catch {
          // Ignore listener errors outside Tauri
        }

        try {
          const fn = await listen<PlayerSnapshot>("player://snapshot", (event) => {
            if (!mounted) return;
            if (loadingNewStreamRef.current) {
              if (
                event.payload.duration_sec === 0 ||
                (event.payload.duration_sec > 0 && event.payload.position_sec > 0)
              ) {
                if (event.payload.duration_sec > 0 && event.payload.position_sec > 0) {
                  loadingNewStreamRef.current = false;
                }
                setSnapshot(event.payload);
              }
              return;
            }
            setSnapshot(event.payload);
            if (event.payload.error) {
              void attemptFallbackStream({
                code: "MPV_RUNTIME_ERROR",
                message: event.payload.error,
                detail: "",
                dll_search_paths: [],
              });
            }
          });
          if (!mounted) {
            fn();
            return;
          }
          unlistenSnapshot = fn;
        } catch {
          // Ignore listener errors outside Tauri
        }

        await invoke<PlayerInitStatus>("player_init", {
          config: {
            graphics_profile: settings.graphics_profile,
            hwdec_mode: settings.hwdec_mode,
            low_memory_mode: settings.graphics_profile !== "high_quality",
            hwdec: settings.hwdec_mode === "software" ? "no" : "auto-safe",
            map_dv7_to_hevc: settings.map_dv7_to_hevc,
            nvidia_rtx_super_resolution_enabled: settings.nvidia_rtx_super_resolution_enabled,
            nvidia_rtx_hdr_enabled: settings.nvidia_rtx_hdr_enabled,
          },
        });
        if (!mounted) return;
        void invoke("player_set_media_metadata", {
          title: targetTitle,
          subtitle: targetEpisodeTitle ?? target.subtitle ?? null,
          coverUrl: targetPoster ?? targetBackdrop ?? null,
          durationSec: null,
        }).catch(() => {});
        if (targetUrl) {
          const loaded = await sendCommand({
            type: "load_url",
            url: targetUrl,
            headers: targetHeadersRef.current,
            video_size_bytes: target.videoSizeBytes ?? null,
          });
          if (!loaded && mounted) {
            loadingNewStreamRef.current = false;
            void attemptFallbackStream({
              code: "MPV_LOAD_FAILED",
              message: "Stream failed to initialize",
              detail: targetUrl,
              dll_search_paths: [],
            });
          }
        } else {
          loadingNewStreamRef.current = false;
        }
      } catch (err) {
        loadingNewStreamRef.current = false;
        if (mounted) setPlayerError(normalizeError(err));
      }
    })();

    if (targetVideoId) {
      invoke<AddonSubtitleGroup[]>("subtitles_fetch", {
        mediaType: targetContentType,
        videoId: targetVideoId,
        videoHash: null,
        videoSize: null,
        filename: null,
      })
        .then((groups) => {
          if (!mounted) return;
          const flattened: AddonSubOption[] = [];
          for (const g of groups) {
            for (const sub of g.subtitles) {
              flattened.push({ addonName: g.addon_name, sub });
            }
          }
          setAddonSubtitles(flattened);
        })
        .catch(() => {});
    }

    return () => {
      mounted = false;
      mountedRef.current = false;
      unlistenSnapshot?.();
      unlistenMpvEvent?.();
      if (!closedExplicitlyRef.current) {
        unmountCleanupTimerRef.current = window.setTimeout(() => {
          unmountCleanupTimerRef.current = null;
          if (!mountedRef.current && !closedExplicitlyRef.current) {
            void invoke("player_destroy").catch(() => {});
            if (targetP2pSessionId) {
              void invoke("engine_stop_session", { sessionId: targetP2pSessionId }).catch(() => {});
            }
            if (targetLocalSessionId) {
              void invoke("local_media_unregister", { sessionId: targetLocalSessionId }).catch(
                () => {}
              );
            }
            void invoke("discord_update_presence", { activity: null }).catch(() => {});
            if (watchPartyConnectedRef.current) {
              void invoke("watch_party_leave").catch(() => {});
            }
          }
        }, 50);
      }
    };
  }, [
    attemptFallbackStream,
    sendCommand,
    settings.graphics_profile,
    settings.hwdec_mode,
    settings.map_dv7_to_hevc,
    settings.nvidia_rtx_hdr_enabled,
    settings.nvidia_rtx_super_resolution_enabled,
    target.subtitle,
    targetBackdrop,
    targetContentId,
    targetContentType,
    targetEpisodeTitle,
    targetHeadersKey,
    targetLocalSessionId,
    targetP2pSessionId,
    targetPoster,
    targetTitle,
    targetUrl,
    targetVideoId,
  ]);

  // Update SMTC duration metadata once duration resolves
  useEffect(() => {
    if (!hasDuration) return;
    void invoke("player_set_media_metadata", {
      title: targetTitle,
      subtitle: targetEpisodeTitle ?? target.subtitle ?? null,
      coverUrl: targetPoster ?? targetBackdrop ?? null,
      durationSec: snapshot.duration_sec,
    }).catch(() => {});
  }, [
    hasDuration,
    snapshot.duration_sec,
    target.subtitle,
    targetBackdrop,
    targetEpisodeTitle,
    targetPoster,
    targetTitle,
  ]);

  // Update Discord Rich Presence when media loads or play/pause state changes
  useEffect(() => {
    if (!settings.discord_rpc_enabled || !hasDuration) return;
    const nowSec = Math.floor(Date.now() / 1000);
    const snap = snapshotRef.current;
    const remainingSec = Math.max(0, Math.round(snap.duration_sec - snap.position_sec));
    const stateLabel = target.subtitle
      ? `${isPaused ? "Paused · " : ""}${target.subtitle}`
      : isPaused
        ? `Paused · ${formatTime(snap.position_sec)}`
        : `Watching · ${formatTime(snap.duration_sec)}`;

    void invoke("discord_update_presence", {
      activity: {
        details: targetTitle,
        state: stateLabel,
        large_image: targetPoster ?? targetBackdrop ?? null,
        large_text: targetTitle,
        start_epoch_sec: isPaused ? null : nowSec,
        end_epoch_sec: isPaused ? null : nowSec + remainingSec,
      },
    }).catch(() => {});
  }, [
    hasDuration,
    isPaused,
    settings.discord_rpc_enabled,
    target.subtitle,
    targetBackdrop,
    targetPoster,
    targetTitle,
    targetUrl,
  ]);

  // Fetch IntroDB + keyless AniSkip segments whenever videoId/episode changes
  useEffect(() => {
    let active = true;
    setSkipSegments([]);
    const isMovie = targetContentType.toLowerCase() === "movie";
    const hasAnimeId =
      /^(mal|kitsu|anilist):/i.test(targetContentId.trim()) ||
      /^(mal|kitsu|anilist):/i.test(targetVideoId.trim());
    const hasLookupId = Boolean(effectiveImdbId) || hasAnimeId;
    const canFetch =
      hasLookupId &&
      settings.skip_intro_enabled &&
      (isMovie || (effectiveSeason !== null && effectiveEpisode !== null));

    if (canFetch) {
      invoke<SkipSegment[]>("introdb_segments", {
        imdbId: effectiveImdbId ?? "",
        contentId: targetContentId || null,
        videoId: targetVideoId || null,
        season: effectiveSeason,
        episode: effectiveEpisode,
        isMovie,
      })
        .then((segs) => {
          if (active) setSkipSegments(segs);
        })
        .catch(() => {});
    }
    return () => {
      active = false;
    };
  }, [
    effectiveEpisode,
    effectiveImdbId,
    effectiveSeason,
    settings.skip_intro_enabled,
    targetContentId,
    targetContentType,
    targetVideoId,
  ]);

  // Poll P2P stats while playing a torrent session
  useEffect(() => {
    if (!targetP2pSessionId) {
      setP2pStats(null);
      return;
    }

    let cancelled = false;
    const poll = () => {
      invoke<TorrentStats | null>("engine_session_stats", { sessionId: targetP2pSessionId })
        .then((stats) => {
          if (!cancelled) setP2pStats(stats);
        })
        .catch(() => {});
    };
    poll();
    const timer = window.setInterval(poll, 1000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [targetP2pSessionId]);

  // Seek to saved resume position and apply profile style/track preferences once duration & prefs resolve
  useEffect(() => {
    if (!hasDuration) return;

    if (!resumeSoughtRef.current && targetResumeMs > 1000) {
      resumeSoughtRef.current = true;
      void sendCommand({
        type: "seek_absolute",
        position_sec: targetResumeMs / 1000,
      });
    }

    if (!trackPrefsLoaded || initialPrefsAppliedRef.current) return;
    const contentPref = savedContentTrackPref;
    const pref = savedTrackPref;
    const snap = snapshotRef.current;
    const tracksPopulated =
      snap.audio_tracks.length > 0 || snap.subtitle_tracks.length > 0;
    if (!tracksPopulated) {
      // Apply non-track style/aspect/delay immediately without locking out track selection.
      void (async () => {
        await sendCommand({ type: "apply_subtitle_style", style: settings.subtitle_style });
        await sendCommand({ type: "set_aspect_mode", mode: settings.default_aspect_mode });
        if (pref && Math.abs(pref.subtitle_delay_sec) > 0.001) {
          await sendCommand({
            type: "set_subtitle_delay",
            delay_sec: pref.subtitle_delay_sec,
          });
        }
      })();
      return;
    }
    initialPrefsAppliedRef.current = true;

    void (async () => {
      await sendCommand({ type: "apply_subtitle_style", style: settings.subtitle_style });
      await sendCommand({ type: "set_aspect_mode", mode: settings.default_aspect_mode });

      if (pref && Math.abs(pref.subtitle_delay_sec) > 0.001) {
        await sendCommand({
          type: "set_subtitle_delay",
          delay_sec: pref.subtitle_delay_sec,
        });
      }

      const desiredAudio =
        (contentPref?.audio_lang
          ? snap.audio_tracks.find((t) =>
              matchesTrackLangOrTitle(t, contentPref.audio_lang)
            )
          : undefined) ??
        (pref?.audio_track_id != null
          ? snap.audio_tracks.find((t) => t.id === pref.audio_track_id)
          : undefined) ??
        (pref?.audio_lang
          ? snap.audio_tracks.find((t) => matchesTrackLangOrTitle(t, pref.audio_lang))
          : undefined) ??
        (settings.preferred_audio_lang
          ? snap.audio_tracks.find((t) =>
              matchesTrackLangOrTitle(t, settings.preferred_audio_lang)
            )
          : undefined);

      if (desiredAudio && desiredAudio.id !== snap.active_audio_id) {
        await sendCommand({ type: "select_audio_track", track_id: desiredAudio.id });
      }

      if (contentPref?.sub_disabled || pref?.subtitle_mode === "disabled") {
        setSelectedAddonSubUrl("");
        await sendCommand({ type: "select_subtitle_track", track_id: null });
      } else if (pref?.subtitle_mode === "addon" && pref.addon_subtitle_url) {
        // Wait for addon subtitle restoration effect below instead of overriding with an internal track
      } else if (contentPref?.sub_lang) {
        const desiredSub = snap.subtitle_tracks.find((t) =>
          matchesTrackLangOrTitle(t, contentPref.sub_lang)
        );
        if (desiredSub && desiredSub.id !== snap.active_sub_id) {
          setSelectedAddonSubUrl("");
          await sendCommand({ type: "select_subtitle_track", track_id: desiredSub.id });
        }
      } else {
        const desiredSub =
          (pref?.subtitle_track_id != null
            ? snap.subtitle_tracks.find((t) => t.id === pref.subtitle_track_id)
            : undefined) ??
          (pref?.subtitle_lang
            ? snap.subtitle_tracks.find((t) =>
                matchesTrackLangOrTitle(t, pref.subtitle_lang)
              )
            : undefined) ??
          (settings.preferred_subtitle_lang
            ? snap.subtitle_tracks.find((t) =>
                matchesTrackLangOrTitle(t, settings.preferred_subtitle_lang)
              )
            : undefined);
        if (desiredSub && desiredSub.id !== snap.active_sub_id) {
          setSelectedAddonSubUrl("");
          await sendCommand({ type: "select_subtitle_track", track_id: desiredSub.id });
        }
      }
    })();
  }, [
    hasDuration,
    savedContentTrackPref,
    savedTrackPref,
    sendCommand,
    settings.default_aspect_mode,
    settings.preferred_audio_lang,
    settings.preferred_subtitle_lang,
    settings.subtitle_style,
    snapshot.audio_tracks.length,
    snapshot.subtitle_tracks.length,
    targetResumeMs,
    trackPrefsLoaded,
  ]);

  // Restore saved addon subtitle once addon subtitles & saved prefs finish fetching
  useEffect(() => {
    if (addonSubRestoredRef.current || !hasDuration || !trackPrefsLoaded) return;
    if (savedContentTrackPref?.sub_disabled) return;
    if (savedTrackPref?.subtitle_mode === "addon" && savedTrackPref.addon_subtitle_url) {
      const matched = addonSubtitles.find((a) => a.sub.url === savedTrackPref.addon_subtitle_url);
      if (matched) {
        addonSubRestoredRef.current = true;
        setSelectedAddonSubUrl(matched.sub.url);
        void sendCommand({
          type: "add_external_subtitle",
          url: matched.sub.url,
          title: matched.sub.label ?? matched.addonName,
          language: matched.sub.lang,
        });
      }
    }
  }, [
    addonSubtitles,
    hasDuration,
    savedContentTrackPref,
    savedTrackPref,
    sendCommand,
    trackPrefsLoaded,
  ]);

  // Send initial Trakt "start" scrobble once playback becomes active
  useEffect(() => {
    if (!traktStartedRef.current && hasDuration && !isPaused) {
      traktStartedRef.current = true;
      void sendTraktScrobble("start", snapshotRef.current);
    }
  }, [hasDuration, isPaused, sendTraktScrobble]);

  // Auto-save watch progress every 15s while playing
  useEffect(() => {
    if (isPaused || !hasDuration) return;
    const timer = window.setInterval(() => {
      void persistProgress(snapshotRef.current, false);
    }, PROGRESS_SAVE_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [hasDuration, isPaused, persistProgress]);

  const handleClose = useCallback(async () => {
    closedExplicitlyRef.current = true;
    const finalSnapshot = snapshotRef.current;
    if (unmountCleanupTimerRef.current !== null) {
      window.clearTimeout(unmountCleanupTimerRef.current);
      unmountCleanupTimerRef.current = null;
    }
    try {
      await invoke("player_command", { command: { type: "stop" } satisfies PlayerCommand });
    } catch {
      // Ignore if not initialized
    }
    try {
      await invoke("player_destroy");
    } catch {
      // Ignore
    }
    if (targetP2pSessionId) {
      try {
        await invoke("engine_stop_session", { sessionId: targetP2pSessionId });
      } catch {
        // Ignore
      }
    }
    if (targetLocalSessionId) {
      try {
        await invoke("local_media_unregister", { sessionId: targetLocalSessionId });
      } catch {
        // Ignore
      }
    }
    void invoke("discord_update_presence", { activity: null }).catch(() => {});
    if (watchPartyConnectedRef.current) {
      void invoke("watch_party_leave").catch(() => {});
    }
    try {
      const win = getCurrentWindow();
      if (await win.isFullscreen()) {
        await win.setFullscreen(false);
      }
    } catch {
      // Ignore outside Tauri
    }
    await persistProgress(finalSnapshot, false);
    void sendTraktScrobble("stop", finalSnapshot);
    onClose();
  }, [onClose, persistProgress, sendTraktScrobble, targetLocalSessionId, targetP2pSessionId]);

  const broadcastWatchPartySync = useCallback(
    (snap: PlayerSnapshot, overridePaused?: boolean, overridePosSec?: number) => {
      if (!watchPartyConnectedRef.current) return;
      if (Date.now() < suppressWpBroadcastUntilRef.current) return;
      const payload: WatchPartySyncPayload = {
        playing: !(overridePaused ?? snap.paused),
        position_sec: overridePosSec ?? snap.position_sec,
        speed: snap.speed,
        video_id: targetVideoId || null,
        title: targetTitle || null,
        sent_at_ms: Date.now(),
      };
      void invoke("watch_party_sync", { payload }).catch(() => {});
    },
    [targetTitle, targetVideoId]
  );

  // Sync Watch Party events (status updates, remote play/pause/seek, and chat)
  useEffect(() => {
    watchPartyConnectedRef.current = watchPartyStatus.connected;
  }, [watchPartyStatus.connected]);

  useEffect(() => {
    let active = true;
    invoke<WatchPartyStatus>("watch_party_status")
      .then((status) => {
        if (!active) return;
        setWatchPartyStatus(status);
        watchPartyConnectedRef.current = status.connected;
      })
      .catch(() => {});

    const unlistenPromise = listen<WatchPartyUiEvent>("nuvio://watch-party", (event) => {
      if (!active) return;
      const payload = event.payload;
      if (payload.event === "status_changed") {
        setWatchPartyStatus(payload.status);
        watchPartyConnectedRef.current = payload.status.connected;
      } else if (payload.event === "notice") {
        showToast(payload.message);
      } else if (payload.event === "chat_message") {
        setWpChatMessages((prev) => [
          ...prev.slice(-39),
          { sender: payload.sender_name, text: payload.text, ts_ms: payload.ts_ms },
        ]);
        if (activePopoverRef.current !== "watch_party") {
          showToast(`${payload.sender_name}: ${payload.text}`);
        }
      } else if (payload.event === "remote_sync") {
        const remote = payload.state;
        const current = snapshotRef.current;
        suppressWpBroadcastUntilRef.current = Date.now() + 900;
        const targetPaused = !remote.playing;
        if (current.paused !== targetPaused) {
          void sendCommand({ type: "toggle_pause" });
        }
        if (Math.abs(current.position_sec - remote.position_sec) > 1.5) {
          void sendCommand({
            type: "seek_absolute",
            position_sec: Math.max(0, remote.position_sec),
          });
        }
        if (remote.speed > 0 && Math.abs(current.speed - remote.speed) > 0.05) {
          void sendCommand({ type: "set_speed", speed: remote.speed });
        }
        showToast(
          `${payload.sender_name} synced ${remote.playing ? "Playing" : "Paused"} @ ${formatTime(remote.position_sec)}`
        );
      }
    });

    return () => {
      active = false;
      void unlistenPromise.then((fn) => fn());
    };
  }, [sendCommand, showToast]);

  const handleWatchPartyHost = useCallback(async () => {
    setWpBusy(true);
    setWpError(null);
    try {
      const status = await invoke<WatchPartyStatus>("watch_party_host", {
        roomCode: wpRoomInput.trim() || null,
        nickname: wpNicknameInput.trim() || "Host",
        port: null,
      });
      setWatchPartyStatus(status);
      watchPartyConnectedRef.current = status.connected;
      if (status.room_code) setWpRoomInput(status.room_code);
      if (status.share_url) setWpServerInput(status.share_url);
      broadcastWatchPartySync(snapshotRef.current);
      showToast(`Hosting Watch Party · Room ${status.room_code ?? ""}`);
    } catch (err) {
      setWpError(typeof err === "string" ? err : "Failed to start Watch Party host");
    } finally {
      setWpBusy(false);
    }
  }, [broadcastWatchPartySync, showToast, wpNicknameInput, wpRoomInput]);

  const handleWatchPartyJoin = useCallback(async () => {
    setWpBusy(true);
    setWpError(null);
    try {
      const status = await invoke<WatchPartyStatus>("watch_party_join", {
        serverUrl: wpServerInput.trim(),
        roomCode: wpRoomInput.trim(),
        nickname: wpNicknameInput.trim() || "Guest",
      });
      setWatchPartyStatus(status);
      watchPartyConnectedRef.current = status.connected;
      showToast(`Joined Watch Party · Room ${status.room_code ?? ""}`);
    } catch (err) {
      setWpError(typeof err === "string" ? err : "Failed to join Watch Party");
    } finally {
      setWpBusy(false);
    }
  }, [showToast, wpNicknameInput, wpRoomInput, wpServerInput]);

  const handleWatchPartyLeave = useCallback(async () => {
    setWpBusy(true);
    setWpError(null);
    try {
      await invoke("watch_party_leave");
      setWatchPartyStatus((prev) => ({
        ...prev,
        connected: false,
        is_host: false,
        peer_count: 0,
      }));
      watchPartyConnectedRef.current = false;
      showToast("Left Watch Party");
    } finally {
      setWpBusy(false);
    }
  }, [showToast]);

  const handleWatchPartySendChat = useCallback(async () => {
    const text = wpChatInput.trim();
    if (!text) return;
    setWpChatInput("");
    try {
      await invoke("watch_party_chat", { text });
    } catch (err) {
      setWpError(typeof err === "string" ? err : "Failed to send chat");
    }
  }, [wpChatInput]);

  const handleTogglePause = useCallback(async () => {
    const next = await sendCommand({ type: "toggle_pause" });
    if (next) {
      broadcastWatchPartySync(next, next.paused, next.position_sec);
      if (next.paused) {
        void persistProgress(next, false);
        void sendTraktScrobble("pause", next);
      } else {
        void sendTraktScrobble("start", next);
      }
    }
  }, [broadcastWatchPartySync, persistProgress, sendCommand, sendTraktScrobble]);

  const handleToggleFullscreen = useCallback(async () => {
    try {
      const win = getCurrentWindow();
      const current = await win.isFullscreen();
      await win.setFullscreen(!current);
      setIsFullscreen(!current);
    } catch {
      // Ignore outside Tauri runtime
    }
  }, []);

  const episodesQueue =
    targetEpisodesQueue && targetEpisodesQueue.length > 0
      ? targetEpisodesQueue
      : fallbackEpisodesQueue;
  const drawerSeasons = Array.from(
    new Set(episodesQueue.map((ep) => ep.seasonNumber ?? 1))
  ).sort((a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b));
  const activeDrawerSeason =
    drawerSeason !== null && drawerSeasons.includes(drawerSeason)
      ? drawerSeason
      : effectiveSeason !== null && drawerSeasons.includes(effectiveSeason)
        ? effectiveSeason
        : drawerSeasons[0] ?? 1;
  const drawerEpisodes = episodesQueue.filter(
    (ep) => (ep.seasonNumber ?? 1) === activeDrawerSeason
  );
  const nextEpisode = findNextEpisode(
    episodesQueue,
    targetVideoId,
    effectiveSeason,
    effectiveEpisode
  );

  const inOutroSegment = skipSegments.some(
    (seg) => seg.kind === "outro" && snapshot.position_sec >= seg.start_sec
  );
  const progressPctForNext = computeProgressPercent(snapshot);
  const shouldPromptNextEpisode =
    Boolean(onReplaceTarget) &&
    nextEpisode !== null &&
    hasDuration &&
    sleepMode !== "end_of_episode" &&
    !sleepTriggeredRef.current &&
    cancelledNextEpVideoId !== targetVideoId &&
    (snapshot.eof_reached || progressPctForNext >= 93 || inOutroSegment);

  const autoSkipCandidate = settings.skip_intro_enabled
    ? skipSegments.find((seg) => {
        const effectiveEnd =
          snapshot.duration_sec > 0
            ? Math.min(seg.end_sec, snapshot.duration_sec)
            : seg.end_sec;
        return (
          settings.auto_skip_types.includes(seg.kind) &&
          snapshot.position_sec >= seg.start_sec &&
          snapshot.position_sec < effectiveEnd &&
          !dismissedSkipKeys[skipKey(seg)] &&
          !autoSkippedKeysRef.current.has(skipKey(seg))
        );
      })
    : undefined;

  const activeSkipSegment = settings.skip_intro_enabled
    ? skipSegments.find((seg) => {
        const effectiveEnd =
          snapshot.duration_sec > 0
            ? Math.min(seg.end_sec, snapshot.duration_sec)
            : seg.end_sec;
        // Avoid showing a competing Skip Outro pill when Next Episode countdown is already shown
        if (seg.kind === "outro" && shouldPromptNextEpisode) return false;
        return (
          snapshot.position_sec >= seg.start_sec &&
          snapshot.position_sec < effectiveEnd &&
          !dismissedSkipKeys[skipKey(seg)]
        );
      })
    : undefined;
  const activeSkipKey = activeSkipSegment ? skipKey(activeSkipSegment) : null;

  const seekPastSegment = useCallback(
    (seg: SkipSegment) => {
      const targetPos =
        snapshotRef.current.duration_sec > 0
          ? Math.min(seg.end_sec, Math.max(0, snapshotRef.current.duration_sec - 0.5))
          : seg.end_sec;
      void sendCommand({
        type: "seek_absolute",
        position_sec: targetPos,
      });
    },
    [sendCommand]
  );

  useEffect(() => {
    if (!autoSkipCandidate || !settings.skip_intro_enabled) return;
    const key = skipKey(autoSkipCandidate);
    if (autoSkippedKeysRef.current.has(key)) return;
    autoSkippedKeysRef.current.add(key);
    setDismissedSkipKeys((prev) => ({ ...prev, [key]: true }));
    seekPastSegment(autoSkipCandidate);
    showToast(`Auto-skipped ${autoSkipCandidate.kind.replace("_", " ")}`);
  }, [
    autoSkipCandidate,
    seekPastSegment,
    settings.skip_intro_enabled,
    showToast,
  ]);

  useEffect(() => {
    if (hudVisible) {
      setSkipAutoHidden(false);
      return;
    }
    if (!activeSkipKey) {
      setSkipAutoHidden(false);
      return;
    }
    const timer = window.setTimeout(() => {
      setSkipAutoHidden(true);
    }, SKIP_AUTO_HIDE_MS);
    return () => window.clearTimeout(timer);
  }, [activeSkipKey, hudVisible]);

  const handleSkipSegment = useCallback(() => {
    if (!activeSkipSegment) return;
    const k = skipKey(activeSkipSegment);
    setDismissedSkipKeys((prev) => ({ ...prev, [k]: true }));
    seekPastSegment(activeSkipSegment);
  }, [activeSkipSegment, seekPastSegment]);

  const handleAdjustSubtitleDelay = useCallback(
    async (delta: number) => {
      const nextDelay = Math.max(
        -60,
        Math.min(60, Math.round((snapshotRef.current.subtitle_delay_sec + delta) * 10) / 10)
      );
      const next = await sendCommand({
        type: "set_subtitle_delay",
        delay_sec: nextDelay,
      });
      const appliedDelay = next?.subtitle_delay_sec ?? nextDelay;
      showToast(
        `Subtitle delay: ${appliedDelay >= 0 ? "+" : ""}${appliedDelay.toFixed(1)}s`
      );
      if (next) {
        void saveTrackPreference(
          { subtitle_delay_sec: appliedDelay },
          next,
          selectedAddonSubUrl
        );
      }
    },
    [saveTrackPreference, selectedAddonSubUrl, sendCommand, showToast]
  );

  const handleToggleMiniMode = useCallback(async () => {
    try {
      const next = await invoke<boolean>("player_set_mini_mode", {
        enabled: !miniMode,
      });
      setMiniMode(next);
      setAlwaysOnTop(next);
      if (next) {
        setIsFullscreen(false);
        setActivePopover(null);
      }
      showToast(next ? "Mini-Player active (P to expand)" : "Restored full window");
    } catch {
      // Ignore outside Tauri runtime
    }
  }, [miniMode, showToast]);

  const handleToggleAlwaysOnTop = useCallback(async () => {
    try {
      const next = await invoke<boolean>("player_set_always_on_top", {
        alwaysOnTop: !alwaysOnTop,
      });
      setAlwaysOnTop(next);
      showToast(next ? "Pinned Always on Top" : "Unpinned window");
    } catch {
      // Ignore outside Tauri runtime
    }
  }, [alwaysOnTop, showToast]);

  const handleToggleStats = useCallback(async () => {
    const next = !statsEnabled;
    setStatsEnabled(next);
    try {
      await invoke("player_set_stats_enabled", { enabled: next });
      const fresh = await invoke<PlayerSnapshot>("player_snapshot");
      setSnapshot(fresh);
    } catch {
      // Ignore if player not initialized
    }
  }, [statsEnabled]);

  const handleTakeScreenshot = useCallback(async () => {
    try {
      const savedPath = await invoke<string>("player_take_screenshot");
      const filename = savedPath.split(/[/\\]/).pop() ?? savedPath;
      showToast(`Screenshot saved: ${filename}`);
    } catch (err) {
      showToast(normalizeError(err).message);
    }
  }, [showToast]);

  const handleAdjustAudioDelay = useCallback(
    async (delta: number) => {
      const cur = snapshotRef.current.audio_delay_sec ?? 0;
      const nextDelay = Math.max(-60, Math.min(60, Math.round((cur + delta) * 10) / 10));
      const next = await sendCommand({
        type: "set_audio_delay",
        delay_sec: nextDelay,
      });
      const applied = next?.audio_delay_sec ?? nextDelay;
      showToast(`Audio delay: ${applied >= 0 ? "+" : ""}${applied.toFixed(1)}s`);
    },
    [sendCommand, showToast]
  );

  const handleToggleAudioEnhancement = useCallback(
    async (which: "night" | "dialogue") => {
      const curNight = Boolean(snapshotRef.current.night_mode);
      const curDialogue = Boolean(snapshotRef.current.dialogue_boost);
      const nextNight = which === "night" ? !curNight : curNight;
      const nextDialogue = which === "dialogue" ? !curDialogue : curDialogue;
      await sendCommand({
        type: "set_audio_enhancement",
        night_mode: nextNight,
        dialogue_boost: nextDialogue,
      });
      showToast(
        which === "night"
          ? `Night Mode ${nextNight ? "enabled" : "off"}`
          : `Dialogue Boost ${nextDialogue ? "enabled" : "off"}`
      );
    },
    [sendCommand, showToast]
  );

  const handleUpdateVideoAdjustments = useCallback(
    (patch: Partial<VideoAdjustments>) => {
      const current = snapshotRef.current.video_adjustments ?? DEFAULT_VIDEO_ADJUSTMENTS;
      const nextAdj: VideoAdjustments = {
        ...current,
        ...patch,
      };
      setSnapshot((prev) => ({ ...prev, video_adjustments: nextAdj }));
      void sendCommand({ type: "set_video_adjustments", adjustments: nextAdj });
    },
    [sendCommand]
  );

  const [smartRewindSubBadge, setSmartRewindSubBadge] = useState(false);
  const smartRewindTimerRef = useRef<number | null>(null);
  const [trickPlayRate, setTrickPlayRate] = useState<number | null>(null);
  const trickPlayTimerRef = useRef<number | null>(null);
  const trickPlayActiveRef = useRef(false);
  const trickPlayBaseSpeedRef = useRef<number>(1.0);

  const cancelSmartRewindSubtitles = useCallback(() => {
    if (smartRewindTimerRef.current) {
      window.clearTimeout(smartRewindTimerRef.current);
      smartRewindTimerRef.current = null;
    }
    setSmartRewindSubBadge(false);
  }, []);

  const triggerSmartRewindSubtitles = useCallback(() => {
    if (!settings.smart_rewind_subtitles) return;
    const snap = snapshotRef.current;
    // If Smart Rewind is already active, simply extend the 15s window
    if (smartRewindTimerRef.current !== null) {
      window.clearTimeout(smartRewindTimerRef.current);
      smartRewindTimerRef.current = window.setTimeout(() => {
        smartRewindTimerRef.current = null;
        setSmartRewindSubBadge(false);
        void sendCommand({ type: "select_subtitle_track", track_id: null });
      }, 15_000);
      return;
    }
    if (snap.active_sub_id !== null || snap.subtitle_tracks.length === 0) return;
    const prefLang = settings.preferred_subtitle_lang?.toLowerCase();
    const chosen =
      (prefLang
        ? snap.subtitle_tracks.find(
            (t) =>
              t.language?.toLowerCase().includes(prefLang) ||
              t.title?.toLowerCase().includes(prefLang)
          )
        : null) ?? snap.subtitle_tracks[0];
    if (!chosen) return;

    void sendCommand({ type: "select_subtitle_track", track_id: chosen.id });
    setSmartRewindSubBadge(true);
    smartRewindTimerRef.current = window.setTimeout(() => {
      smartRewindTimerRef.current = null;
      setSmartRewindSubBadge(false);
      void sendCommand({ type: "select_subtitle_track", track_id: null });
    }, 15_000);
  }, [sendCommand, settings.preferred_subtitle_lang, settings.smart_rewind_subtitles]);

  const stopTrickPlayCycle = useCallback(() => {
    if (trickPlayTimerRef.current) {
      window.clearInterval(trickPlayTimerRef.current);
      trickPlayTimerRef.current = null;
    }
    if (trickPlayActiveRef.current) {
      trickPlayActiveRef.current = false;
      setTrickPlayRate(null);
      void sendCommand({ type: "set_speed", speed: trickPlayBaseSpeedRef.current });
    }
  }, [sendCommand]);

  const startTrickPlayCycle = useCallback(() => {
    if (trickPlayActiveRef.current || holdTriggeredRef.current) return;
    trickPlayActiveRef.current = true;
    trickPlayBaseSpeedRef.current = snapshotRef.current.speed || 1.0;
    const rates = [2, 3, 4];
    let step = 0;
    setTrickPlayRate(rates[0]);
    void sendCommand({ type: "set_speed", speed: rates[0] });
    trickPlayTimerRef.current = window.setInterval(() => {
      step += 1;
      if (step >= rates.length) {
        if (trickPlayTimerRef.current) {
          window.clearInterval(trickPlayTimerRef.current);
          trickPlayTimerRef.current = null;
        }
        return;
      }
      setTrickPlayRate(rates[step]);
      void sendCommand({ type: "set_speed", speed: rates[step] });
    }, 900);
  }, [sendCommand]);

  const togglePopover = useCallback(
    (which: ActivePopover) => {
      resetIdleTimer();
      setActivePopover((prev) => (prev === which ? null : which));
    },
    [resetIdleTimer]
  );

  // Lazy-fetch available streams when opening the Sources (Q) popover
  useEffect(() => {
    if (activePopover !== "sources" || !targetVideoId || sourceGroups !== null) return;
    let active = true;
    setSourcesLoading(true);
    setSourcesError(null);
    invoke<AddonStreamGroup[]>("streams_fetch", {
      mediaType: targetContentType,
      videoId: targetVideoId,
    })
      .then((groups) => {
        if (active) setSourceGroups(groups);
      })
      .catch((err) => {
        if (active) {
          setSourcesError(typeof err === "string" ? err : "Failed to fetch sources");
        }
      })
      .finally(() => {
        if (active) setSourcesLoading(false);
      });
    return () => {
      active = false;
    };
  }, [activePopover, sourceGroups, targetContentType, targetVideoId]);

  const handleSwitchSource = useCallback(
    async (opt: FlattenedSourceOption) => {
      if (!onReplaceTarget || switchingSourceKey) return;
      const isHttp = isHttpPlayableStream(opt.stream);
      if (isHttp && opt.stream.url?.trim() === targetUrl) {
        setActivePopover(null);
        return;
      }

      setSwitchingSourceKey(opt.key);
      const resumePositionMs = Math.max(0, Math.floor(snapshotRef.current.position_sec) * 1000);

      try {
        let nextUrl = "";
        let nextHeaders: Record<string, string> | null = null;
        let nextP2pSessionId: string | null = null;
        let nextLocalSessionId: string | null = null;
        let nextVideoSizeBytes: number | null = null;
        let rawCacheUrl = "";
        let rawCacheHeaders: Record<string, string> | null = null;
        if (isHttp) {
          rawCacheUrl = opt.stream.url!.trim();
          rawCacheHeaders = opt.stream.behaviorHints?.proxyHeaders?.request ?? null;
          const rawSize =
            opt.stream.behaviorHints?.videoSize ?? opt.stream.score?.size_bytes ?? null;
          const prepared = await prepareHttpStreamForPlayback(
            rawCacheUrl,
            rawCacheHeaders,
            rawSize
          );
          nextUrl = prepared.url;
          nextHeaders = prepared.headers;
          nextLocalSessionId = prepared.localSessionId;
          nextVideoSizeBytes = prepared.videoSizeBytes;
          if (targetP2pSessionId) {
            await invoke("engine_stop_session", { sessionId: targetP2pSessionId }).catch(() => {});
          }
        } else {
          const magnetUri =
            opt.stream.url && opt.stream.url.toLowerCase().startsWith("magnet:")
              ? opt.stream.url
              : null;
          // Start/reuse P2P first so season packs reuse the active torrent handle seamlessly.
          const p2p = await invoke<P2pStartResponse>("engine_start_p2p", {
            infoHash: opt.stream.infoHash,
            fileIdx: opt.stream.fileIdx,
            magnetUri,
            sources: opt.stream.sources ?? [],
            fileMustInclude:
              opt.stream.fileMustInclude ?? opt.stream.behaviorHints?.filename ?? null,
          });
          nextUrl = p2p.stream_url;
          nextP2pSessionId = p2p.session_id;
        }

        if (targetLinkCacheKey) {
          if (isHttp) {
            if (!isEphemeralLoopbackProxyUrl(rawCacheUrl)) {
              void invoke("stream_link_cache_set", {
                entry: {
                  cache_key: targetLinkCacheKey,
                  url: rawCacheUrl,
                  headers: rawCacheHeaders ?? {},
                  resolution: opt.stream.score?.resolution ?? null,
                },
              }).catch(() => {});
            }
          } else {
            void invoke("stream_link_cache_invalidate", {
              cacheKey: targetLinkCacheKey,
            }).catch(() => {});
          }
        }

        if (!mountedRef.current || closedExplicitlyRef.current) {
          if (nextP2pSessionId) {
            void invoke("engine_stop_session", { sessionId: nextP2pSessionId }).catch(() => {});
          }
          if (nextLocalSessionId) {
            void invoke("local_media_unregister", { sessionId: nextLocalSessionId }).catch(() => {});
          }
          return;
        }
        if (targetLocalSessionId) {
          void invoke("local_media_unregister", { sessionId: targetLocalSessionId }).catch(() => {});
        }
        setActivePopover(null);
        showToast("Switched stream source");
        onReplaceTarget({
          ...target,
          url: nextUrl,
          headers: nextHeaders,
          p2pSessionId: nextP2pSessionId,
          localSessionId: nextLocalSessionId,
          videoSizeBytes: nextVideoSizeBytes,
          resumePositionMs,
          preferredStreamHint: {
            preferP2p: !isHttp,
            resolution: opt.stream.score?.resolution ?? targetPreferredHint?.resolution ?? null,
            bingeGroup:
              opt.stream.behaviorHints?.bingeGroup ?? targetPreferredHint?.bingeGroup ?? null,
          },
        });
      } catch (err) {
        showToast(typeof err === "string" ? err : "Failed to switch source");
      } finally {
        setSwitchingSourceKey(null);
      }
    },
    [
      onReplaceTarget,
      showToast,
      switchingSourceKey,
      target,
      targetLinkCacheKey,
      targetLocalSessionId,
      targetP2pSessionId,
      targetPreferredHint?.bingeGroup,
      targetPreferredHint?.resolution,
      targetUrl,
    ]
  );

  const handleSelectSleepMode = useCallback(
    (mode: SleepTimerMode) => {
      sleepTriggeredRef.current = false;
      setSleepMode(mode);
      if (mode === "15" || mode === "30" || mode === "60") {
        setSleepRemainingSec(Number(mode) * 60);
        showToast(`Sleep timer set for ${mode} min`);
      } else if (mode === "end_of_episode") {
        setSleepRemainingSec(null);
        setNextEpCountdown(null);
        showToast("Sleep timer: End of Episode");
      } else {
        setSleepRemainingSec(null);
        showToast("Sleep timer off");
      }
      setActivePopover(null);
    },
    [showToast]
  );

  const handleSleepTrigger = useCallback(async () => {
    if (sleepTriggeredRef.current) return;
    sleepTriggeredRef.current = true;
    setCancelledNextEpVideoId(targetVideoId);
    setNextEpCountdown(null);
    setSleepMode("off");
    setSleepRemainingSec(null);
    try {
      if (!snapshotRef.current.paused) {
        await sendCommand({ type: "toggle_pause" });
      }
    } catch {
      // Best-effort pause before closing
    }
    await handleClose();
  }, [handleClose, sendCommand, targetVideoId]);

  useEffect(() => {
    if (sleepMode !== "15" && sleepMode !== "30" && sleepMode !== "60") return;
    const timer = window.setInterval(() => {
      setSleepRemainingSec((prev) => {
        if (prev === null) return null;
        return Math.max(0, prev - 1);
      });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [sleepMode]);

  useEffect(() => {
    if (
      (sleepMode === "15" || sleepMode === "30" || sleepMode === "60") &&
      sleepRemainingSec === 0
    ) {
      void handleSleepTrigger();
    }
  }, [handleSleepTrigger, sleepMode, sleepRemainingSec]);

  useEffect(() => {
    if (sleepMode === "end_of_episode" && hasDuration && snapshot.eof_reached) {
      void handleSleepTrigger();
    }
  }, [handleSleepTrigger, hasDuration, sleepMode, snapshot.eof_reached]);

  // Pre-fetch next episode streams silently at >= 80% progress so Play Now / countdown starts instantly
  useEffect(() => {
    if (!nextEpisode || !hasDuration || progressPctForNext < 80) return;
    const vid = nextEpisode.videoId;
    if (prefetchedStreamsRef.current.has(vid) || prefetchingVideoIdRef.current === vid) return;
    prefetchingVideoIdRef.current = vid;

    let active = true;
    invoke<AddonStreamGroup[]>("streams_fetch", {
      mediaType: targetContentType,
      videoId: vid,
    })
      .then((groups) => {
        if (active) {
          prefetchedStreamsRef.current.set(vid, groups);
        }
      })
      .catch(() => {})
      .finally(() => {
        if (prefetchingVideoIdRef.current === vid) {
          prefetchingVideoIdRef.current = null;
        }
      });

    return () => {
      active = false;
    };
  }, [hasDuration, nextEpisode, progressPctForNext, targetContentType]);

  const jumpToEpisodeInQueue = useCallback(
    async (ep: NextEpisodeTargetInfo, markCurrentWatched: boolean) => {
      if (!onReplaceTarget) return;
      if (markCurrentWatched && autoPlayTriggeredForRef.current === targetVideoId) return;
      if (markCurrentWatched) {
        autoPlayTriggeredForRef.current = targetVideoId;
        setNextEpStarting(true);
      } else {
        setEpisodeSwitchId(ep.videoId);
      }

      try {
        if (markCurrentWatched && targetContentId) {
          const markPayload: MarkWatchedInput = {
            content_id: targetContentId,
            content_type: targetContentType,
            video_id: targetVideoId,
            title: targetTitle,
            poster: targetPoster,
            backdrop: targetBackdrop,
            season_number: effectiveSeason,
            episode_number: effectiveEpisode,
            episode_title: targetEpisodeTitle,
            duration_ms:
              snapshotRef.current.duration_sec > 0
                ? Math.round(snapshotRef.current.duration_sec * 1000)
                : null,
          };
          await invoke("watch_progress_mark_watched", { entry: markPayload }).catch(() =>
            persistProgress(snapshotRef.current, true)
          );
        } else {
          await persistProgress(snapshotRef.current, false);
        }
        await sendTraktScrobble("stop", snapshotRef.current);

        const cachedGroups = prefetchedStreamsRef.current.get(ep.videoId);
        const groups =
          cachedGroups ??
          (await invoke<AddonStreamGroup[]>("streams_fetch", {
            mediaType: targetContentType,
            videoId: ep.videoId,
          }));
        const chosen = pickBestNextEpisodeStream(
          groups,
          targetPreferredHint,
          settings.p2p_enabled
        );
        if (!chosen) {
          if (markCurrentWatched) {
            autoPlayTriggeredForRef.current = null;
            setNextEpStarting(false);
            setCancelledNextEpVideoId(targetVideoId);
          }
          showToast(
            `No playable streams found for S${ep.seasonNumber ?? 0}E${ep.episodeNumber ?? 0}`
          );
          return;
        }

        let nextUrl = "";
        let nextHeaders: Record<string, string> | null = null;
        let nextP2pSessionId: string | null = null;
        let nextLocalSessionId: string | null = null;
        let nextVideoSizeBytes: number | null = null;
        const isHttp = isHttpPlayableStream(chosen);
        if (isHttp) {
          const rawUrl = chosen.url!.trim();
          const rawHeaders = chosen.behaviorHints?.proxyHeaders?.request ?? null;
          const rawSize =
            chosen.behaviorHints?.videoSize ?? chosen.score?.size_bytes ?? null;
          const prepared = await prepareHttpStreamForPlayback(rawUrl, rawHeaders, rawSize);
          nextUrl = prepared.url;
          nextHeaders = prepared.headers;
          nextLocalSessionId = prepared.localSessionId;
          nextVideoSizeBytes = prepared.videoSizeBytes;
          if (targetP2pSessionId) {
            await invoke("engine_stop_session", { sessionId: targetP2pSessionId }).catch(
              () => {}
            );
          }
        } else {
          const magnetUri =
            chosen.url && chosen.url.toLowerCase().startsWith("magnet:")
              ? chosen.url
              : null;
          // Start/reuse P2P first so season packs reuse the live torrent handle in <1s.
          const p2p = await invoke<P2pStartResponse>("engine_start_p2p", {
            infoHash: chosen.infoHash,
            fileIdx: chosen.fileIdx,
            magnetUri,
            sources: chosen.sources ?? [],
            fileMustInclude:
              chosen.fileMustInclude ?? chosen.behaviorHints?.filename ?? null,
          });
          nextUrl = p2p.stream_url;
          nextP2pSessionId = p2p.session_id;
        }

        const nextIdentity = resolveEpisodeIdentity({
          imdbId: effectiveImdbId,
          contentId: targetContentId,
          videoId: ep.videoId,
          seasonNumber: ep.seasonNumber,
          episodeNumber: ep.episodeNumber,
        });
        const fallbackStreams = groups
          .flatMap((g) => g.streams)
          .filter(
            (s) =>
              s !== chosen &&
              (isHttpPlayableStream(s) || (settings.p2p_enabled && isP2pPlayableStream(s)))
          )
          .slice(0, 5);

        if (!mountedRef.current || closedExplicitlyRef.current) {
          if (nextP2pSessionId) {
            void invoke("engine_stop_session", { sessionId: nextP2pSessionId }).catch(() => {});
          }
          if (nextLocalSessionId) {
            void invoke("local_media_unregister", { sessionId: nextLocalSessionId }).catch(() => {});
          }
          return;
        }
        if (targetLocalSessionId) {
          void invoke("local_media_unregister", { sessionId: targetLocalSessionId }).catch(() => {});
        }
        setActivePopover(null);
        onReplaceTarget({
          ...target,
          url: nextUrl,
          headers: nextHeaders,
          fallbackStreams,
          linkCacheKey:
            targetContentId && nextIdentity.season != null && nextIdentity.episode != null
              ? `${targetContentId}_s${nextIdentity.season}e${nextIdentity.episode}`
              : null,
          subtitle: `S${nextIdentity.season ?? 0}E${nextIdentity.episode ?? 0} · ${ep.title}`,
          videoId: ep.videoId,
          imdbId: nextIdentity.imdbId,
          p2pSessionId: nextP2pSessionId,
          localSessionId: nextLocalSessionId,
          videoSizeBytes: nextVideoSizeBytes,
          backdrop: ep.backdrop ?? target.backdrop ?? null,
          seasonNumber: nextIdentity.season,
          episodeNumber: nextIdentity.episode,
          episodeTitle: ep.title,
          resumePositionMs: 0,
          episodesQueue,
          preferredStreamHint: {
            preferP2p: !isHttp,
            resolution: chosen.score?.resolution ?? targetPreferredHint?.resolution ?? null,
            bingeGroup:
              chosen.behaviorHints?.bingeGroup ?? targetPreferredHint?.bingeGroup ?? null,
          },
        });
      } catch (err) {
        if (markCurrentWatched) {
          autoPlayTriggeredForRef.current = null;
          setNextEpStarting(false);
          setCancelledNextEpVideoId(targetVideoId);
        }
        showToast(typeof err === "string" ? err : "Failed to load episode");
      } finally {
        setEpisodeSwitchId(null);
      }
    },
    [
      effectiveEpisode,
      effectiveImdbId,
      effectiveSeason,
      episodesQueue,
      onReplaceTarget,
      persistProgress,
      sendTraktScrobble,
      settings.p2p_enabled,
      showToast,
      target,
      targetBackdrop,
      targetContentId,
      targetContentType,
      targetEpisodeTitle,
      targetLocalSessionId,
      targetP2pSessionId,
      targetPoster,
      targetPreferredHint,
      targetTitle,
      targetVideoId,
    ]
  );

  useEffect(() => {
    setLiveSubFontSize(settings.subtitle_style.font_size);
  }, [settings.subtitle_style.font_size]);

  useEffect(() => {
    if (!hasDuration || volumeRestoredRef.current) return;
    volumeRestoredRef.current = true;
    try {
      const raw = window.localStorage.getItem(volumeStorageKey);
      if (raw !== null) {
        const parsed = Number(raw);
        if (Number.isFinite(parsed) && parsed >= 0 && parsed <= 200 && Math.abs(parsed - 100) > 0.5) {
          void sendCommand({ type: "set_volume", volume: parsed });
        }
      }
    } catch {
      // Ignore storage failures
    }
  }, [hasDuration, sendCommand, volumeStorageKey]);

  useEffect(() => {
    if (!hasDuration || !Number.isFinite(snapshot.volume)) return;
    try {
      window.localStorage.setItem(volumeStorageKey, String(Math.round(snapshot.volume)));
    } catch {
      // Ignore storage failures
    }
  }, [hasDuration, snapshot.volume, volumeStorageKey]);

  const handleAdjustSubtitleSize = useCallback(
    async (nextSize: number) => {
      const clamped = Math.max(6, Math.min(40, Math.round(nextSize)));
      setLiveSubFontSize(clamped);
      const nextStyle = { ...settings.subtitle_style, font_size: clamped };
      await sendCommand({ type: "apply_subtitle_style", style: nextStyle });
      try {
        const saved = await invoke<PlayerSettings>("settings_save", {
          settings: { ...settings, subtitle_style: nextStyle },
        });
        onSettingsChanged?.(saved);
      } catch {
        // Keep live mpv change even if background save fails
      }
    },
    [onSettingsChanged, sendCommand, settings]
  );

  const handlePlayNextEpisode = useCallback(async () => {
    if (!nextEpisode) return;
    await jumpToEpisodeInQueue(nextEpisode, true);
  }, [jumpToEpisodeInQueue, nextEpisode]);

  useEffect(() => {
    if (!shouldPromptNextEpisode) {
      if (!nextEpStarting) {
        setNextEpCountdown(null);
      }
      return;
    }
    setNextEpCountdown((prev) => (prev === null ? NEXT_EPISODE_COUNTDOWN_SEC : prev));
  }, [nextEpStarting, shouldPromptNextEpisode]);

  useEffect(() => {
    if (nextEpCountdown === null || nextEpStarting || !shouldPromptNextEpisode) return;
    if (nextEpCountdown <= 0) {
      void handlePlayNextEpisode();
      return;
    }
    const timer = window.setTimeout(() => {
      setNextEpCountdown((prev) => (prev !== null ? Math.max(0, prev - 1) : null));
    }, 1000);
    return () => window.clearTimeout(timer);
  }, [handlePlayNextEpisode, nextEpCountdown, nextEpStarting, shouldPromptNextEpisode]);

  // Listen for Windows SMTC Next / Stop hardware controls
  useEffect(() => {
    let active = true;
    let unlistenNext: (() => void) | undefined;
    let unlistenStop: (() => void) | undefined;

    listen("player://media-next", () => {
      if (active) {
        void handlePlayNextEpisode();
      }
    })
      .then((fn) => {
        if (!active) fn();
        else unlistenNext = fn;
      })
      .catch(() => {});

    listen("player://media-stop", () => {
      if (active) {
        void handleClose();
      }
    })
      .then((fn) => {
        if (!active) fn();
        else unlistenStop = fn;
      })
      .catch(() => {});

    return () => {
      active = false;
      unlistenNext?.();
      unlistenStop?.();
    };
  }, [handleClose, handlePlayNextEpisode]);

  const beginHoldToSpeed = useCallback(() => {
    if (holdTimerRef.current !== null || holdTriggeredRef.current) return;
    holdTimerRef.current = window.setTimeout(() => {
      holdTimerRef.current = null;
      holdTriggeredRef.current = true;
      holdRestoreSpeedRef.current = snapshotRef.current.speed || 1;
      setHoldSpeedActive(true);
      void sendCommand({ type: "set_speed", speed: HOLD_TO_SPEED_RATE });
    }, HOLD_TO_SPEED_MS);
  }, [sendCommand]);

  const endHoldToSpeed = useCallback((): boolean => {
    if (holdTimerRef.current !== null) {
      window.clearTimeout(holdTimerRef.current);
      holdTimerRef.current = null;
    }
    if (holdTriggeredRef.current) {
      holdTriggeredRef.current = false;
      setHoldSpeedActive(false);
      void sendCommand({ type: "set_speed", speed: holdRestoreSpeedRef.current || 1 });
      return true;
    }
    return false;
  }, [sendCommand]);

  const keyStateRef = useRef({
    chapters: snapshot.chapters ?? [],
    activeSkipSegment,
    skipAutoHidden,
    shouldPromptNextEpisode,
    nextEpisode,
    nextEpStarting,
    episodesQueueLength: episodesQueue.length,
    effectiveSeason,
    firstDrawerSeason: drawerSeasons[0] ?? 1,
  });
  keyStateRef.current = {
    chapters: snapshot.chapters ?? [],
    activeSkipSegment,
    skipAutoHidden,
    shouldPromptNextEpisode,
    nextEpisode,
    nextEpStarting,
    episodesQueueLength: episodesQueue.length,
    effectiveSeason,
    firstDrawerSeason: drawerSeasons[0] ?? 1,
  };

  useEffect(() => {
    const isTextEditable = (targetEl: HTMLElement | null): boolean => {
      if (!targetEl) return false;
      if (targetEl.isContentEditable) return true;
      if (targetEl.tagName === "TEXTAREA" || targetEl.tagName === "SELECT") return true;
      if (targetEl.tagName === "INPUT") {
        const inputType = (targetEl as HTMLInputElement).type?.toLowerCase();
        return inputType !== "range" && inputType !== "checkbox" && inputType !== "button";
      }
      return false;
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey || event.metaKey || event.altKey) return;
      const el = event.target as HTMLElement | null;
      const typing = isTextEditable(el);
      const ks = keyStateRef.current;
      if (event.code === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        if (typing && el) {
          el.blur();
          return;
        }
        if (showShortcutsRef.current) {
          setShowShortcuts(false);
        } else if (activePopoverRef.current !== null) {
          setActivePopover(null);
        } else {
          void handleClose();
        }
        return;
      }
      if (typing) return;
      if (event.key === "?" || (event.shiftKey && event.code === "Slash")) {
        event.preventDefault();
        resetIdleTimer();
        setActivePopover(null);
        setShowShortcuts((prev) => !prev);
        return;
      }
      if (showShortcutsRef.current) return;
      if (
        event.shiftKey &&
        (event.key === "n" || event.key === "N") &&
        ks.nextEpisode &&
        onReplaceTarget &&
        !ks.nextEpStarting
      ) {
        event.preventDefault();
        resetIdleTimer();
        void handlePlayNextEpisode();
      } else if (
        !event.shiftKey &&
        (event.key === "n" || event.key === "N") &&
        ks.shouldPromptNextEpisode &&
        !ks.nextEpStarting
      ) {
        event.preventDefault();
        void handlePlayNextEpisode();
      } else if (
        event.code === "Enter" &&
        activePopoverRef.current === null &&
        ks.activeSkipSegment &&
        !ks.skipAutoHidden
      ) {
        event.preventDefault();
        handleSkipSegment();
      } else if (event.code === "Space") {
        event.preventDefault();
        if (!event.repeat && activePopoverRef.current === null) {
          resetIdleTimer();
          beginHoldToSpeed();
        }
      } else if (event.code === "ArrowLeft" && activePopoverRef.current === null) {
        event.preventDefault();
        resetIdleTimer();
        triggerSmartRewindSubtitles();
        void sendCommand({ type: "seek_relative", delta_sec: -10 }).then((next) => {
          if (next) broadcastWatchPartySync(next, next.paused, next.position_sec);
        });
      } else if (event.code === "ArrowRight" && activePopoverRef.current === null) {
        event.preventDefault();
        resetIdleTimer();
        if (event.repeat) {
          startTrickPlayCycle();
        } else {
          void sendCommand({ type: "seek_relative", delta_sec: 10 }).then((next) => {
            if (next) broadcastWatchPartySync(next, next.paused, next.position_sec);
          });
        }
      } else if (event.code === "ArrowUp" && activePopoverRef.current === null) {
        event.preventDefault();
        resetIdleTimer();
        const nextVol = Math.min(100, Math.max(0, Math.round(snapshotRef.current.volume + 5)));
        void sendCommand({ type: "set_volume", volume: nextVol });
        showToast(`Volume ${nextVol}%`);
      } else if (event.code === "ArrowDown" && activePopoverRef.current === null) {
        event.preventDefault();
        resetIdleTimer();
        const nextVol = Math.min(100, Math.max(0, Math.round(snapshotRef.current.volume - 5)));
        void sendCommand({ type: "set_volume", volume: nextVol });
        showToast(`Volume ${nextVol}%`);
      } else if (event.key === "m" || event.key === "M") {
        event.preventDefault();
        resetIdleTimer();
        void sendCommand({ type: "toggle_mute" });
      } else if (event.key === "f" || event.key === "F") {
        event.preventDefault();
        resetIdleTimer();
        void handleToggleFullscreen();
      } else if (event.key === "p" || event.key === "P") {
        event.preventDefault();
        resetIdleTimer();
        void handleToggleMiniMode();
      } else if (event.key === "i" || event.key === "I") {
        event.preventDefault();
        resetIdleTimer();
        void handleToggleStats();
      } else if (event.key === "v" || event.key === "V") {
        event.preventDefault();
        togglePopover("video");
      } else if (event.key === "F12") {
        event.preventDefault();
        resetIdleTimer();
        void handleTakeScreenshot();
      } else if (event.key === "a" || event.key === "A") {
        event.preventDefault();
        togglePopover("audio");
      } else if (event.key === "s" || event.key === "S") {
        event.preventDefault();
        togglePopover("subtitles");
      } else if (event.key === "e" || event.key === "E") {
        if (ks.episodesQueueLength > 0 && onReplaceTarget) {
          event.preventDefault();
          setDrawerSeason(ks.effectiveSeason ?? ks.firstDrawerSeason);
          togglePopover("episodes");
        }
      } else if (event.key === "c" || event.key === "C") {
        if (ks.chapters.length > 0) {
          event.preventDefault();
          togglePopover("chapters");
        }
      } else if (event.key === "q" || event.key === "Q") {
        if (onReplaceTarget && targetVideoId) {
          event.preventDefault();
          togglePopover("sources");
        }
      } else if (event.key === "w" || event.key === "W") {
        event.preventDefault();
        togglePopover("watch_party");
      } else if (event.key === "g" || event.key === "G") {
        event.preventDefault();
        resetIdleTimer();
        void handleAdjustSubtitleDelay(-0.1);
      } else if (event.key === "h" || event.key === "H") {
        event.preventDefault();
        resetIdleTimer();
        void handleAdjustSubtitleDelay(0.1);
      }
    };

    const onKeyUp = (event: KeyboardEvent) => {
      const el = event.target as HTMLElement | null;
      if (isTextEditable(el) || showShortcutsRef.current) {
        return;
      }
      if (event.code === "ArrowRight") {
        stopTrickPlayCycle();
      }
      if (event.code === "Space") {
        event.preventDefault();
        const wasHoldSpeed = endHoldToSpeed();
        if (!wasHoldSpeed) {
          if (activePopoverRef.current !== null) {
            setActivePopover(null);
          } else {
            void handleTogglePause();
          }
        }
      }
    };

    const onGlobalPointerEnd = () => {
      stopTrickPlayCycle();
      if (endHoldToSpeed()) {
        suppressNextCenterClickRef.current = true;
      }
    };

    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("keyup", onKeyUp);
    window.addEventListener("pointerup", onGlobalPointerEnd);
    window.addEventListener("pointercancel", onGlobalPointerEnd);
    window.addEventListener("blur", onGlobalPointerEnd);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("keyup", onKeyUp);
      window.removeEventListener("pointerup", onGlobalPointerEnd);
      window.removeEventListener("pointercancel", onGlobalPointerEnd);
      window.removeEventListener("blur", onGlobalPointerEnd);
      endHoldToSpeed();
      stopTrickPlayCycle();
      if (smartRewindTimerRef.current) {
        window.clearTimeout(smartRewindTimerRef.current);
      }
    };
  }, [
    beginHoldToSpeed,
    endHoldToSpeed,
    handleAdjustSubtitleDelay,
    handleClose,
    handlePlayNextEpisode,
    handleSkipSegment,
    handleTakeScreenshot,
    handleToggleFullscreen,
    handleToggleMiniMode,
    handleTogglePause,
    handleToggleStats,
    onReplaceTarget,
    resetIdleTimer,
    sendCommand,
    startTrickPlayCycle,
    stopTrickPlayCycle,
    targetVideoId,
    togglePopover,
    triggerSmartRewindSubtitles,
  ]);

  const flattenedSources: FlattenedSourceOption[] = [];
  if (sourceGroups) {
    sourceGroups.forEach((group, gIdx) => {
      group.streams.forEach((stream, sIdx) => {
        const direct = isHttpPlayableStream(stream);
        const p2p = !direct && isP2pPlayableStream(stream);
        if (!direct && (!p2p || !settings.p2p_enabled)) return;
        flattenedSources.push({
          key: `${group.addon_id}:${gIdx}:${sIdx}`,
          addonName: group.addon_name,
          stream,
          isDirect: direct,
          peersLabel: p2p ? extractPeersLabel(stream) : null,
        });
      });
    });
  }
  const directSources = flattenedSources.filter((s) => s.isDirect);
  const p2pSources = flattenedSources.filter((s) => !s.isDirect);

  const sleepBadgeLabel =
    sleepMode === "end_of_episode"
      ? "End"
      : sleepRemainingSec !== null
        ? formatTime(sleepRemainingSec)
        : null;

  const effectivePosition = scrubSec ?? snapshot.position_sec;
  const maxDuration = snapshot.duration_sec > 0 ? snapshot.duration_sec : 1;
  const bufferedPct = Math.min(100, Math.max(0, (snapshot.buffered_sec / maxDuration) * 100));
  const playedPct = Math.min(100, Math.max(0, (effectivePosition / maxDuration) * 100));
  const sortedChapters = [...(snapshot.chapters ?? [])]
    .filter((ch) => Number.isFinite(ch.time_sec) && ch.time_sec >= 0 && ch.time_sec < maxDuration)
    .sort((a, b) => a.time_sec - b.time_sec);
  const visibleSkipMarkers = hasDuration
    ? skipSegments
        .map((seg) => {
          const start = Math.max(0, Math.min(seg.start_sec, snapshot.duration_sec));
          const end = Math.max(start, Math.min(seg.end_sec, snapshot.duration_sec));
          return { seg, start, end };
        })
        .filter(({ start, end }) => Number.isFinite(start) && Number.isFinite(end) && end > start)
    : [];
  const hoveredSkipSegment =
    hoverPreview && hasDuration
      ? visibleSkipMarkers.find(
          ({ start, end }) => hoverPreview.sec >= start && hoverPreview.sec < end
        )?.seg ?? null
      : null;
  const hoveredChapter =
    hoverPreview && hasDuration && sortedChapters.length > 0
      ? (() => {
          let active: (typeof sortedChapters)[number] | null = null;
          for (const ch of sortedChapters) {
            if (ch.time_sec <= hoverPreview.sec) {
              active = ch;
            } else {
              break;
            }
          }
          return active;
        })()
      : null;
  const hoverTooltipLeftPct = hoverPreview ? Math.max(6, Math.min(94, hoverPreview.pct)) : 0;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Video Player"
      onMouseMove={resetIdleTimer}
      onMouseDown={resetIdleTimer}
      className={`fixed inset-0 z-50 flex h-screen w-screen flex-col justify-between overflow-hidden ${
        audioOnlyMode || playerError || !(hasDuration && (snapshot.position_sec > 0 || !snapshot.paused))
          ? "bg-[#08090C]"
          : "bg-transparent"
      } ${!hudVisible ? "cursor-none" : "cursor-default"}`}
    >
      {/* Audio-Only Background Mode Screen */}
      {audioOnlyMode && !playerError && (
        <div className="absolute inset-0 z-10 flex flex-col items-center justify-center bg-[#08090C]">
          {(targetBackdrop || targetPoster) && (
            <img
              src={targetBackdrop ?? targetPoster ?? undefined}
              alt=""
              className="pointer-events-none absolute inset-0 h-full w-full object-cover opacity-15"
            />
          )}
          <div className="pointer-events-none absolute inset-0 bg-[radial-gradient(circle_at_center,rgba(8,9,12,0.55)_0%,rgba(8,9,12,0.92)_75%,#08090C_100%)]" />
          <div className="relative z-10 flex max-w-md flex-col items-center gap-4 px-6 text-center">
            <div className="flex h-16 w-16 items-center justify-center rounded-full bg-white/10 text-2xl ring-1 ring-white/20">
              🎧
            </div>
            <div>
              <p className="text-[11px] font-semibold uppercase tracking-widest text-[#8CC8FF]">
                Audio-Only Mode · Video Decoding Paused
              </p>
              <p className="mt-1 text-xl font-bold text-white">{targetTitle}</p>
              {target.subtitle && (
                <p className="mt-0.5 text-xs text-white/60">{target.subtitle}</p>
              )}
              {sleepBadgeLabel && (
                <p className="mt-2 font-mono text-xs text-amber-300">
                  Sleep timer: {sleepBadgeLabel}
                </p>
              )}
            </div>
            <button
              type="button"
              onClick={handleToggleAudioOnly}
              className="rounded-full bg-white px-5 py-2 text-xs font-semibold text-[#08090C] shadow-lg transition hover:bg-white/90"
            >
              Return to Video
            </button>
          </div>
        </div>
      )}
      {/* Opaque cinema loading curtain — prevents desktop wallpaper from bleeding through before frame 1 */}
      {!playerError && !(hasDuration && (snapshot.position_sec > 0 || !snapshot.paused)) && (
        <div className="pointer-events-none absolute inset-0 z-0 flex flex-col items-center justify-center bg-[#08090C]">
          {(targetBackdrop || targetPoster) && (
            <img
              src={targetBackdrop ?? targetPoster ?? undefined}
              alt=""
              className="absolute inset-0 h-full w-full object-cover opacity-20"
            />
          )}
          <div className="absolute inset-0 bg-[radial-gradient(circle_at_center,rgba(8,9,12,0.5)_0%,rgba(8,9,12,0.92)_72%,#08090C_100%)]" />
          <div className="relative z-10 flex flex-col items-center gap-4 px-6 text-center">
            <div className="h-9 w-9 animate-spin rounded-full border-2 border-white/20 border-t-white" />
            <div>
              <p className="text-lg font-semibold text-white">{targetTitle}</p>
              <p className="mt-1 text-xs text-white/60">Connecting to stream…</p>
            </div>
          </div>
        </div>
      )}
      {/* Top Vignette Bar */}
      <header
        data-tauri-drag-region={miniMode ? true : undefined}
        className={`z-20 flex flex-wrap items-center gap-3 bg-gradient-to-b from-black/80 via-black/40 to-transparent ${
          miniMode ? "px-3 py-2.5" : "px-6 py-5"
        } transition-opacity duration-300 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <button
          type="button"
          onClick={() => void handleClose()}
          className="apple-glass flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-xs font-medium text-white transition hover:bg-white/20"
        >
          <IconArrowLeft size={14} />
          {!miniMode && <span>Back</span>}
        </button>

        <div className="min-w-0 flex-1" data-tauri-drag-region={miniMode ? true : undefined}>
          {target.logo && !miniMode ? (
            <img
              src={target.logo}
              alt={target.title}
              className="max-h-9 max-w-[220px] object-contain object-left drop-shadow-lg"
            />
          ) : (
            <p className="truncate text-sm font-semibold tracking-tight text-white drop-shadow">
              {target.title}
            </p>
          )}
          {target.subtitle && !miniMode && (
            <p className="truncate text-xs text-white/70">{target.subtitle}</p>
          )}
        </div>

        {fallbackReasonPill && !miniMode && (
          <div className="apple-glass flex items-center gap-2 rounded-full border border-amber-400/35 bg-amber-950/50 px-3.5 py-1 text-[11px] font-medium text-amber-200">
            <span>⇄ {fallbackReasonPill}</span>
            <button
              type="button"
              onClick={() => setFallbackReasonPill(null)}
              aria-label="Dismiss source switch notice"
              className="text-amber-200/70 hover:text-white"
            >
              ×
            </button>
          </div>
        )}

        {smartRewindSubBadge && !miniMode && (
          <div className="apple-glass rounded-full border border-white/25 px-3.5 py-1 text-[11px] font-semibold text-white">
            CC Smart Rewind (15s)
          </div>
        )}

        {trickPlayRate !== null && !miniMode && (
          <div className="flex items-center gap-1.5 rounded-full bg-white px-4 py-1 text-xs font-bold text-[#08090C] shadow-xl">
            <IconFastForward size={13} />
            <span>{trickPlayRate}x</span>
          </div>
        )}

        {p2pStats && !miniMode && (
          <div className="apple-glass rounded-full px-3.5 py-1.5 font-mono text-[11px] text-[#8CC8FF]">
            {p2pStats.peers} peers · {formatSpeed(p2pStats.download_speed_bps)} ·{" "}
            {Math.round(p2pStats.progress_percent)}%
          </div>
        )}

        <div className="flex items-center gap-1.5">
          {!miniMode && (
            <>
              <button
                type="button"
                onClick={() => void handleTakeScreenshot()}
                className="apple-glass flex h-8 w-8 items-center justify-center rounded-full text-white/90 transition hover:bg-white/20"
                title="Take Screenshot (F12)"
                aria-label="Take Screenshot"
              >
                <IconCamera size={14} />
              </button>
              <button
                type="button"
                onClick={() => void handleToggleStats()}
                className={`flex h-8 w-8 items-center justify-center rounded-full transition ${
                  statsEnabled
                    ? "bg-white text-[#08090C]"
                    : "apple-glass text-white/90 hover:bg-white/20"
                }`}
                title="Stats for Nerds (I)"
                aria-label="Stats for Nerds"
              >
                <IconStats size={14} />
              </button>
              <button
                type="button"
                onClick={() => void handleToggleAlwaysOnTop()}
                className={`flex h-8 items-center gap-1.5 rounded-full px-3 text-[11px] font-medium transition ${
                  alwaysOnTop
                    ? "bg-[#0A84FF] text-white"
                    : "apple-glass text-white/90 hover:bg-white/20"
                }`}
                title="Always on Top"
                aria-label="Always on Top"
              >
                <IconPin size={13} />
                <span>{alwaysOnTop ? "Pinned" : "Pin"}</span>
              </button>
            </>
          )}
          <button
            type="button"
            onClick={() => void handleToggleMiniMode()}
            className={`flex h-8 items-center gap-1.5 rounded-full px-3 text-[11px] font-medium transition ${
              miniMode
                ? "bg-white text-[#08090C]"
                : "apple-glass text-white/90 hover:bg-white/20"
            }`}
            title={miniMode ? "Expand Window (P)" : "Mini-Player / PiP (P)"}
            aria-label={miniMode ? "Expand Window" : "Mini-Player PiP"}
          >
            <IconPiP size={14} />
            <span>{miniMode ? "Expand" : "PiP"}</span>
          </button>
        </div>

        {target.showTestBar && !miniMode && (
          <div className="apple-glass flex flex-wrap items-center gap-2 rounded-full p-1.5 pl-4">
            <input
              type="text"
              value={streamUrl}
              onChange={(e) => setStreamUrl(e.target.value)}
              placeholder="HTTP / HLS URL..."
              className="w-64 bg-transparent text-xs text-white placeholder-white/40 outline-none"
            />
            <button
              type="button"
              onClick={() => {
                setStreamUrl(SAMPLE_HLS_URL);
                void sendCommand({ type: "load_url", url: SAMPLE_HLS_URL });
              }}
              className="rounded-full bg-white/10 px-3 py-1 text-xs font-medium text-white/85 hover:bg-white/20"
            >
              Sample
            </button>
            <button
              type="button"
              onClick={() => {
                const u = streamUrl.trim();
                if (u) void sendCommand({ type: "load_url", url: u });
              }}
              className="apple-pill-cta rounded-full px-3.5 py-1 text-xs font-semibold"
            >
              Play
            </button>
          </div>
        )}
      </header>

      {/* Center Hold-to-2x / Click-to-Close / Tap-to-Pause Area + Error Banner */}
      <div
        onPointerDown={(e) => {
          if (e.pointerType === "mouse" && e.button !== 0) return;
          if (activePopover !== null) return;
          try {
            e.currentTarget.setPointerCapture(e.pointerId);
          } catch {
            // Ignore synthetic pointer capture failures
          }
          resetIdleTimer();
          beginHoldToSpeed();
        }}
        onPointerUp={() => {
          if (endHoldToSpeed()) {
            suppressNextCenterClickRef.current = true;
          }
        }}
        onPointerCancel={() => {
          if (endHoldToSpeed()) {
            suppressNextCenterClickRef.current = true;
          }
        }}
        onClick={() => {
          if (suppressNextCenterClickRef.current) {
            suppressNextCenterClickRef.current = false;
            return;
          }
          if (activePopover !== null) {
            setActivePopover(null);
          } else {
            void handleTogglePause();
          }
        }}
        className="z-10 flex flex-1 flex-col items-center justify-center px-6"
      >
        {playerError && (
          <div
            role="alert"
            onPointerDown={(e) => e.stopPropagation()}
            onClick={(e) => e.stopPropagation()}
            className="apple-glass max-w-2xl rounded-2xl border-red-500/40 p-5 text-sm text-red-100 shadow-2xl"
          >
            <div className="flex items-start justify-between gap-4">
              <div>
                <p className="font-semibold text-red-300">
                  {playerError.code}: {playerError.message}
                </p>
                {playerError.detail && (
                  <p className="mt-1 font-mono text-xs text-red-200/80">
                    {playerError.detail}
                  </p>
                )}
                {playerError.dll_search_paths.length > 0 && (
                  <div className="mt-2 text-xs text-white/70">
                    <span className="font-medium text-white/90">Runtime DLL paths: </span>
                    <span className="font-mono">
                      {playerError.dll_search_paths.join(" | ")}
                    </span>
                  </div>
                )}
              </div>
              <div className="flex shrink-0 flex-col gap-1.5">
                <button
                  type="button"
                  onClick={() => {
                    const err = playerError;
                    setPlayerError(null);
                    void attemptFallbackStream(err, true);
                  }}
                  className="rounded-full bg-white px-3.5 py-1.5 text-xs font-semibold text-[#08090C] transition hover:bg-white/90"
                >
                  Try Next Source
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setPlayerError(null);
                    setActivePopover("sources");
                  }}
                  className="rounded-full bg-white/10 px-3 py-1 text-xs text-white/80 hover:bg-white/20"
                >
                  Choose Source
                </button>
                <button
                  type="button"
                  onClick={() => setPlayerError(null)}
                  className="rounded-full bg-white/5 px-3 py-1 text-xs text-white/60 hover:bg-white/15"
                >
                  Dismiss
                </button>
              </div>
            </div>
          </div>
        )}
      </div>

      {/* Hold-to-2x Speed Pill */}
      {holdSpeedActive && (
        <div className="apple-glass pointer-events-none fixed top-10 left-1/2 z-30 flex -translate-x-1/2 items-center gap-1.5 rounded-full px-4 py-1.5 text-xs font-semibold tracking-wide text-white shadow-2xl">
          <span>2x Speed</span>
          <IconFastForward size={13} />
        </div>
      )}

      {/* Stats for Nerds Overlay (I) */}
      {statsEnabled && !miniMode && (
        <div
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => e.stopPropagation()}
          className="apple-glass fixed top-20 left-6 z-30 w-80 rounded-2xl p-3.5 font-mono text-[11px] text-white/90 shadow-2xl"
        >
          <div className="mb-2 flex items-center justify-between border-b border-white/10 pb-1.5 font-sans">
            <span className="text-xs font-semibold text-white">Stats for Nerds (I)</span>
            <button
              type="button"
              onClick={() => void handleToggleStats()}
              className="rounded-full p-1 text-white/55 transition hover:bg-white/10 hover:text-white"
              aria-label="Close stats"
            >
              <IconClose size={13} />
            </button>
          </div>
          {snapshot.stats ? (
            <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
              <dt className="text-white/50">Video</dt>
              <dd className="truncate">
                {snapshot.stats.video_codec ?? "—"} · {snapshot.stats.width}×{snapshot.stats.height}
                {snapshot.stats.fps > 0 ? ` @ ${snapshot.stats.fps.toFixed(2)}fps` : ""}
              </dd>
              <dt className="text-white/50">Bitrate</dt>
              <dd>
                {snapshot.stats.video_bitrate_kbps
                  ? `${Math.round(snapshot.stats.video_bitrate_kbps)} kbps`
                  : "—"}
              </dd>
              <dt className="text-white/50">Decoder</dt>
              <dd className="truncate">
                {snapshot.stats.vo ?? "gpu"} · hwdec:{snapshot.stats.hwdec ?? "none"}
              </dd>
              <dt className="text-white/50">Dropped</dt>
              <dd>{snapshot.stats.dropped_frames} frames</dd>
              <dt className="text-white/50">Audio</dt>
              <dd className="truncate">
                {snapshot.stats.audio_codec ?? "—"}
                {snapshot.stats.audio_channels
                  ? ` (${snapshot.stats.audio_channels}${/^\d+$/.test(snapshot.stats.audio_channels) ? "ch" : ""})`
                  : ""}
              </dd>
              <dt className="text-white/50">Cache</dt>
              <dd>
                {snapshot.stats.cache_duration_sec.toFixed(1)}s ·{" "}
                {snapshot.stats.cache_total_mib.toFixed(1)} MiB
              </dd>
              {p2pStats && (
                <>
                  <dt className="text-[#8CC8FF]/80">P2P</dt>
                  <dd className="text-[#8CC8FF]">
                    {p2pStats.peers} peers · {formatSpeed(p2pStats.download_speed_bps)}
                  </dd>
                </>
              )}
            </dl>
          ) : (
            <p className="text-white/55">Sampling metrics...</p>
          )}
        </div>
      )}

      {/* Compact Floating Toast */}
      {toastMessage && (
        <div className="apple-glass pointer-events-none fixed top-20 left-1/2 z-30 -translate-x-1/2 rounded-full px-4 py-1.5 text-xs font-medium text-white shadow-xl">
          {toastMessage}
        </div>
      )}

      {/* P2P Buffering Pill when HUD hidden */}
      {!hudVisible && p2pStats && !hasDuration && (
        <div className="apple-glass pointer-events-none fixed top-5 right-5 z-20 rounded-full px-3.5 py-1.5 font-mono text-xs text-[#8CC8FF]">
          Buffering P2P: {p2pStats.peers} peers · {formatSpeed(p2pStats.download_speed_bps)}
        </div>
      )}

      {/* IntroDB Skip Pill */}
      {activeSkipSegment && !skipAutoHidden && (
        <div
          className={`fixed right-8 z-30 transition-all duration-200 ${
            shouldPromptNextEpisode
              ? hudVisible
                ? "bottom-64"
                : "bottom-40"
              : hudVisible
                ? "bottom-32"
                : "bottom-8"
          }`}
        >
          <button
            id="skipPrompt"
            type="button"
            onClick={handleSkipSegment}
            className="apple-pill-cta flex items-center gap-1.5 rounded-full px-5 py-2 text-xs font-semibold shadow-2xl"
          >
            <span>{skipLabel(activeSkipSegment.kind)}</span>
            <IconSkip size={13} />
          </button>
        </div>
      )}

      {/* Auto-Play Next Episode Countdown Pill */}
      {(shouldPromptNextEpisode || nextEpStarting) && nextEpisode && (
        <div
          className={`apple-glass fixed right-8 z-30 w-80 max-w-[90vw] rounded-2xl p-4 shadow-2xl transition-all duration-200 ${
            hudVisible ? "bottom-32" : "bottom-8"
          }`}
        >
          <p className="text-[10px] font-semibold uppercase tracking-wider text-white/55">
            {nextEpStarting
              ? `Loading S${nextEpisode.seasonNumber ?? 0}E${nextEpisode.episodeNumber ?? 0}...`
              : `Next Episode in ${nextEpCountdown ?? NEXT_EPISODE_COUNTDOWN_SEC}s`}
          </p>
          <p className="mt-1 truncate text-sm font-semibold text-white">
            S{nextEpisode.seasonNumber ?? 0}E{nextEpisode.episodeNumber ?? 0} · {nextEpisode.title}
          </p>
          <div className="mt-3 flex items-center gap-2">
            <button
              type="button"
              disabled={nextEpStarting}
              onClick={() => void handlePlayNextEpisode()}
              className="apple-pill-cta flex-1 rounded-full px-4 py-1.5 text-xs font-semibold disabled:opacity-50"
            >
              {nextEpStarting
                ? `Loading S${nextEpisode.seasonNumber ?? 0}E${nextEpisode.episodeNumber ?? 0}...`
                : "Play Now (N)"}
            </button>
            <button
              type="button"
              disabled={nextEpStarting}
              onClick={() => {
                setCancelledNextEpVideoId(targetVideoId);
                setNextEpCountdown(null);
              }}
              className="rounded-full bg-white/[0.1] px-3.5 py-1.5 text-xs font-medium text-white/80 transition hover:bg-white/[0.2] hover:text-white disabled:opacity-50"
            >
              Cancel
            </button>
          </div>
        </div>
      )}

      {/* Floating Frosted-Glass Popover Drawers */}
      {hudVisible && activePopover && (
        <div
          className={`fixed right-8 bottom-32 z-30 max-w-[90vw] ${
            activePopover === "sources" ||
            activePopover === "episodes" ||
            activePopover === "watch_party"
              ? "w-[26rem]"
              : "w-80"
          }`}
        >
          {activePopover === "audio" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <span className="text-xs font-semibold text-white">Audio (A)</span>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>

              {/* Night Mode, Dialogue Boost & Audio Delay */}
              <div className="mb-2.5 space-y-2 rounded-xl bg-white/[0.06] p-2.5 text-xs">
                <div className="flex flex-wrap gap-1.5">
                  <button
                    type="button"
                    onClick={() => void handleToggleAudioEnhancement("night")}
                    className={`flex-1 rounded-lg px-2.5 py-1.5 text-[11px] font-medium transition ${
                      snapshot.night_mode
                        ? "bg-white text-[#08090C] font-semibold"
                        : "bg-white/[0.08] text-white/80 hover:bg-white/[0.16]"
                    }`}
                  >
                    {snapshot.night_mode ? "✓ Night Mode" : "Night Mode"}
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleToggleAudioEnhancement("dialogue")}
                    className={`flex-1 rounded-lg px-2.5 py-1.5 text-[11px] font-medium transition ${
                      snapshot.dialogue_boost
                        ? "bg-white text-[#08090C] font-semibold"
                        : "bg-white/[0.08] text-white/80 hover:bg-white/[0.16]"
                    }`}
                  >
                    {snapshot.dialogue_boost ? "✓ Voice Boost" : "Voice Boost"}
                  </button>
                </div>
                <div className="flex items-center justify-between pt-0.5">
                  <span className="text-white/70">Audio Sync Delay</span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void handleAdjustAudioDelay(-0.1)}
                      className="rounded-full bg-white/10 px-2 py-0.5 text-[11px] text-white hover:bg-white/20"
                    >
                      -0.1s
                    </button>
                    <span className="w-12 text-center font-mono text-[11px] text-white">
                      {(snapshot.audio_delay_sec ?? 0) >= 0 ? "+" : ""}
                      {(snapshot.audio_delay_sec ?? 0).toFixed(1)}s
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleAdjustAudioDelay(0.1)}
                      className="rounded-full bg-white/10 px-2 py-0.5 text-[11px] text-white hover:bg-white/20"
                    >
                      +0.1s
                    </button>
                  </div>
                </div>
              </div>

              <div className="max-h-52 space-y-1 overflow-y-auto">
                <button
                  type="button"
                  onClick={() => {
                    void sendCommand({ type: "select_audio_track", track_id: null }).then(
                      (next) => {
                        if (next) {
                          void saveTrackPreference(
                            { audio_track_id: null, audio_lang: null },
                            next,
                            selectedAddonSubUrl
                          );
                          void persistContentTrackPref({ audio_lang: null });
                        }
                      }
                    );
                    setActivePopover(null);
                  }}
                  className={`flex w-full items-center justify-between rounded-xl px-3 py-2 text-left text-xs transition ${
                    snapshot.active_audio_id === null
                      ? "bg-white text-[#08090C] font-semibold"
                      : "text-white/80 hover:bg-white/10"
                  }`}
                >
                  <span>Off</span>
                </button>
                {snapshot.audio_tracks.map((t) => {
                  const selected = snapshot.active_audio_id === t.id;
                  return (
                    <button
                      key={t.id}
                      type="button"
                      onClick={() => {
                        void sendCommand({ type: "select_audio_track", track_id: t.id }).then(
                          (next) => {
                            if (next) {
                              void saveTrackPreference(
                                { audio_track_id: t.id, audio_lang: t.language ?? null },
                                next,
                                selectedAddonSubUrl
                              );
                              void persistContentTrackPref({
                                audio_lang: t.language ?? t.title ?? null,
                              });
                            }
                          }
                        );
                        setActivePopover(null);
                      }}
                      className={`flex w-full items-center justify-between rounded-xl px-3 py-2 text-left text-xs transition ${
                        selected
                          ? "bg-white text-[#08090C] font-semibold"
                          : "text-white/80 hover:bg-white/10"
                      }`}
                    >
                      <span className="truncate">
                        {t.title ?? t.language ?? `Audio #${t.id}`}
                      </span>
                      {t.title && t.language && (
                        <span className="ml-2 shrink-0 text-[10px] uppercase opacity-65">
                          {t.language}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {activePopover === "subtitles" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <span className="text-xs font-semibold text-white">Subtitles (S)</span>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>

              {/* Inline Subtitle Size Controls (saved live to profile) */}
              <div className="mb-2 rounded-xl bg-white/[0.06] px-3 py-2 text-xs">
                <div className="mb-1.5 flex items-center justify-between">
                  <span className="text-white/70">Text Size</span>
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      onClick={() => void handleAdjustSubtitleSize(liveSubFontSize - 2)}
                      className="rounded-full bg-white/10 px-2 py-0.5 text-[11px] text-white hover:bg-white/20"
                    >
                      −
                    </button>
                    <span className="w-9 text-center font-mono text-[11px] text-white">
                      {liveSubFontSize}
                    </span>
                    <button
                      type="button"
                      onClick={() => void handleAdjustSubtitleSize(liveSubFontSize + 2)}
                      className="rounded-full bg-white/10 px-2 py-0.5 text-[11px] text-white hover:bg-white/20"
                    >
                      +
                    </button>
                  </div>
                </div>
                <div className="flex gap-1">
                  {(
                    [
                      [16, "S"],
                      [22, "M"],
                      [28, "L"],
                      [34, "XL"],
                    ] as const
                  ).map(([sz, label]) => (
                    <button
                      key={label}
                      type="button"
                      onClick={() => void handleAdjustSubtitleSize(sz)}
                      className={`flex-1 rounded-lg py-1 text-[11px] font-medium transition ${
                        Math.abs(liveSubFontSize - sz) <= 2
                          ? "bg-white text-[#08090C]"
                          : "bg-white/[0.08] text-white/75 hover:bg-white/[0.16]"
                      }`}
                    >
                      {label}
                    </button>
                  ))}
                </div>
              </div>

              {/* Inline Delay Controls */}
              <div className="mb-2.5 flex items-center justify-between rounded-xl bg-white/[0.06] px-3 py-2 text-xs">
                <span className="text-white/70">Sync Delay (G / H)</span>
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => void handleAdjustSubtitleDelay(-0.1)}
                    className="rounded-full bg-white/10 px-2 py-0.5 text-[11px] text-white hover:bg-white/20"
                  >
                    -0.1s
                  </button>
                  <span className="w-12 text-center font-mono text-[11px] text-white">
                    {snapshot.subtitle_delay_sec >= 0 ? "+" : ""}
                    {snapshot.subtitle_delay_sec.toFixed(1)}s
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleAdjustSubtitleDelay(0.1)}
                    className="rounded-full bg-white/10 px-2 py-0.5 text-[11px] text-white hover:bg-white/20"
                  >
                    +0.1s
                  </button>
                </div>
              </div>

              <div className="max-h-60 space-y-1 overflow-y-auto">
                <button
                  type="button"
                  onClick={() => {
                    cancelSmartRewindSubtitles();
                    void sendCommand({ type: "select_subtitle_track", track_id: null }).then(
                      (next) => {
                        if (next) {
                          setSelectedAddonSubUrl("");
                          void saveTrackPreference(
                            {
                              subtitle_mode: "disabled",
                              subtitle_track_id: null,
                              subtitle_lang: null,
                              addon_subtitle_url: null,
                            },
                            next,
                            ""
                          );
                          void persistContentTrackPref({
                            sub_lang: null,
                            sub_disabled: true,
                          });
                        }
                      }
                    );
                    setActivePopover(null);
                  }}
                  className={`flex w-full items-center justify-between rounded-xl px-3 py-2 text-left text-xs transition ${
                    !selectedAddonSubUrl && snapshot.active_sub_id === null
                      ? "bg-white text-[#08090C] font-semibold"
                      : "text-white/80 hover:bg-white/10"
                  }`}
                >
                  <span>Off</span>
                </button>

                {snapshot.subtitle_tracks.map((t) => {
                  const selected = !selectedAddonSubUrl && snapshot.active_sub_id === t.id;
                  return (
                    <button
                      key={`track-${t.id}`}
                      type="button"
                      onClick={() => {
                        cancelSmartRewindSubtitles();
                        void sendCommand({ type: "select_subtitle_track", track_id: t.id }).then(
                          (next) => {
                            if (next) {
                              setSelectedAddonSubUrl("");
                              void saveTrackPreference(
                                {
                                  subtitle_mode: "internal",
                                  subtitle_track_id: t.id,
                                  subtitle_lang: t.language ?? null,
                                  addon_subtitle_url: null,
                                },
                                next,
                                ""
                              );
                              void persistContentTrackPref({
                                sub_lang: t.language ?? t.title ?? null,
                                sub_disabled: false,
                              });
                            }
                          }
                        );
                        setActivePopover(null);
                      }}
                      className={`flex w-full items-center justify-between rounded-xl px-3 py-2 text-left text-xs transition ${
                        selected
                          ? "bg-white text-[#08090C] font-semibold"
                          : "text-white/80 hover:bg-white/10"
                      }`}
                    >
                      <span className="truncate">
                        {t.title ?? t.language ?? `Track #${t.id}`}
                      </span>
                      <span className="ml-2 shrink-0 text-[10px] uppercase opacity-60">
                        Internal
                      </span>
                    </button>
                  );
                })}

                {addonSubtitles.length > 0 && (
                  <>
                    <p className="px-2 pt-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-white/45">
                      Addon Subtitles
                    </p>
                    {addonSubtitles.map((entry, idx) => {
                      const selected = selectedAddonSubUrl === entry.sub.url;
                      return (
                        <button
                          key={`addon-${idx}`}
                          type="button"
                          onClick={() => {
                            cancelSmartRewindSubtitles();
                            void sendCommand({
                              type: "add_external_subtitle",
                              url: entry.sub.url,
                              title: entry.sub.label ?? entry.addonName,
                              language: entry.sub.lang,
                            }).then((next) => {
                              if (next) {
                                setSelectedAddonSubUrl(entry.sub.url);
                                void saveTrackPreference(
                                  {
                                    subtitle_mode: "addon",
                                    subtitle_track_id: null,
                                    subtitle_lang: entry.sub.lang,
                                    addon_subtitle_url: entry.sub.url,
                                  },
                                  next,
                                  entry.sub.url
                                );
                                void persistContentTrackPref({
                                  sub_lang: entry.sub.lang || entry.sub.label || null,
                                  sub_disabled: false,
                                });
                              }
                            });
                            setActivePopover(null);
                          }}
                          className={`flex w-full items-center justify-between rounded-xl px-3 py-2 text-left text-xs transition ${
                            selected
                              ? "bg-white text-[#08090C] font-semibold"
                              : "text-white/80 hover:bg-white/10"
                          }`}
                        >
                          <span className="truncate">
                            [{entry.sub.lang}] {entry.sub.label ?? entry.addonName}
                          </span>
                        </button>
                      );
                    })}
                  </>
                )}

                {snapshot.subtitle_tracks.length > 0 && (
                  <>
                    <p className="px-2 pt-2.5 pb-1 text-[10px] font-semibold uppercase tracking-wider text-[#8CC8FF]/80">
                      Dual Subtitle (Top Secondary)
                    </p>
                    <button
                      type="button"
                      onClick={() =>
                        void sendCommand({
                          type: "select_secondary_subtitle_track",
                          track_id: null,
                        })
                      }
                      className={`flex w-full items-center justify-between rounded-xl px-3 py-1.5 text-left text-xs transition ${
                        (snapshot.active_secondary_sub_id ?? null) === null
                          ? "bg-white/20 text-white font-semibold"
                          : "text-white/75 hover:bg-white/10"
                      }`}
                    >
                      <span>Off (Single Subtitle Only)</span>
                    </button>
                    {snapshot.subtitle_tracks.map((t) => {
                      const secSelected = snapshot.active_secondary_sub_id === t.id;
                      return (
                        <button
                          key={`sec-${t.id}`}
                          type="button"
                          onClick={() =>
                            void sendCommand({
                              type: "select_secondary_subtitle_track",
                              track_id: t.id,
                            })
                          }
                          className={`flex w-full items-center justify-between rounded-xl px-3 py-1.5 text-left text-xs transition ${
                            secSelected
                              ? "bg-[#0A84FF] text-white font-semibold"
                              : "text-white/75 hover:bg-white/10"
                          }`}
                        >
                          <span className="truncate">
                            {t.title ?? t.language ?? `Track #${t.id}`}
                          </span>
                          {t.language && (
                            <span className="ml-2 shrink-0 text-[10px] uppercase opacity-70">
                              {t.language}
                            </span>
                          )}
                        </button>
                      );
                    })}
                  </>
                )}
              </div>
            </div>
          )}

          {activePopover === "video" && (
            <div className="apple-glass rounded-2xl p-3.5 shadow-2xl">
              <div className="mb-2.5 flex items-center justify-between px-1">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setActivePopover("more")}
                    className="rounded-full p-1 text-white/55 transition hover:bg-white/10 hover:text-white"
                    aria-label="Back to More"
                  >
                    <IconChevronLeft size={14} />
                  </button>
                  <span className="text-xs font-semibold text-white">Picture Adjustments (V)</span>
                </div>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => handleUpdateVideoAdjustments(DEFAULT_VIDEO_ADJUSTMENTS)}
                    className="rounded-full bg-white/10 px-2.5 py-0.5 text-[10px] text-white/80 hover:bg-white/20"
                  >
                    Reset
                  </button>
                  <button
                    type="button"
                    onClick={() => setActivePopover(null)}
                    className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                    aria-label="Close"
                  >
                    <IconClose size={13} />
                  </button>
                </div>
              </div>
              <div className="space-y-2.5 text-xs">
                {(
                  [
                    { key: "brightness", label: "Brightness" },
                    { key: "contrast", label: "Contrast" },
                    { key: "saturation", label: "Saturation" },
                    { key: "gamma", label: "Gamma" },
                  ] as const
                ).map((slider) => {
                  const val =
                    (snapshot.video_adjustments ?? DEFAULT_VIDEO_ADJUSTMENTS)[slider.key];
                  return (
                    <label key={slider.key} className="block space-y-1">
                      <div className="flex justify-between text-[11px]">
                        <span className="text-white/75">{slider.label}</span>
                        <span className="font-mono text-white/60">
                          {val > 0 ? `+${val}` : val}
                        </span>
                      </div>
                      <input
                        type="range"
                        min={-100}
                        max={100}
                        step={2}
                        value={val}
                        onChange={(e) =>
                          handleUpdateVideoAdjustments({
                            [slider.key]: Number(e.target.value),
                          })
                        }
                        className="h-1 w-full cursor-pointer accent-[#0A84FF]"
                      />
                    </label>
                  );
                })}
                <label className="flex cursor-pointer items-center justify-between pt-1 text-[11px] text-white/85">
                  <span>Deinterlace</span>
                  <input
                    type="checkbox"
                    checked={(snapshot.video_adjustments ?? DEFAULT_VIDEO_ADJUSTMENTS).deinterlace}
                    onChange={(e) =>
                      handleUpdateVideoAdjustments({ deinterlace: e.target.checked })
                    }
                    className="h-3.5 w-3.5 accent-[#0A84FF]"
                  />
                </label>
              </div>
            </div>
          )}

          {activePopover === "sources" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <span className="text-xs font-semibold text-white">Switch Source (Q)</span>
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setSourceGroups(null)}
                    disabled={sourcesLoading}
                    className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/75 transition hover:bg-white/20 hover:text-white disabled:opacity-40"
                  >
                    Refresh
                  </button>
                  <button
                    type="button"
                    onClick={() => setActivePopover(null)}
                    className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                    aria-label="Close"
                  >
                    <IconClose size={13} />
                  </button>
                </div>
              </div>

              {sourcesLoading && (
                <div className="px-3 py-6 text-center text-xs text-white/60">
                  Fetching available streams...
                </div>
              )}

              {sourcesError && !sourcesLoading && (
                <div className="rounded-xl bg-red-500/15 px-3 py-2 text-xs text-red-200">
                  {sourcesError}
                </div>
              )}

              {!sourcesLoading && !sourcesError && flattenedSources.length === 0 && (
                <div className="px-3 py-6 text-center text-xs text-white/55">
                  No alternative streams found for this video.
                </div>
              )}

              {!sourcesLoading && flattenedSources.length > 0 && (
                <div className="max-h-72 space-y-2 overflow-y-auto pr-1">
                  {directSources.length > 0 && (
                    <div>
                      <p className="px-2 pb-1 text-[10px] font-semibold uppercase tracking-wider text-white/45">
                        Direct / Cached ({directSources.length})
                      </p>
                      <div className="space-y-1">
                        {directSources.map((opt) => {
                          const isCurrent =
                            Boolean(opt.stream.url) && opt.stream.url?.trim() === targetUrl;
                          const isSwitching = switchingSourceKey === opt.key;
                          const badges = opt.stream.score?.badges ?? [];
                          return (
                            <button
                              key={opt.key}
                              type="button"
                              disabled={Boolean(switchingSourceKey)}
                              onClick={() => void handleSwitchSource(opt)}
                              className={`flex w-full flex-col gap-1 rounded-xl px-3 py-2 text-left transition disabled:opacity-50 ${
                                isCurrent
                                  ? "bg-white text-[#08090C]"
                                  : "bg-white/[0.05] text-white/85 hover:bg-white/[0.14]"
                              }`}
                            >
                              <div className="flex items-center justify-between gap-2">
                                <span className="truncate text-xs font-semibold">
                                  {opt.stream.name ?? opt.addonName}
                                </span>
                                <span className="shrink-0 text-[10px] font-medium opacity-70">
                                  {isSwitching ? "Switching..." : isCurrent ? "Playing" : opt.addonName}
                                </span>
                              </div>
                              {(opt.stream.title || opt.stream.description) && (
                                <p className="line-clamp-2 text-[11px] opacity-75">
                                  {opt.stream.title ?? opt.stream.description}
                                </p>
                              )}
                              {badges.length > 0 && (
                                <div className="flex flex-wrap gap-1 pt-0.5">
                                  {badges.slice(0, 5).map((b) => (
                                    <span
                                      key={b}
                                      className={`rounded-full px-1.5 py-0.5 text-[9px] font-semibold uppercase ${
                                        isCurrent
                                          ? "bg-black/10 text-[#08090C]"
                                          : "bg-white/10 text-white/80"
                                      }`}
                                    >
                                      {b}
                                    </span>
                                  ))}
                                </div>
                              )}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  )}

                  {p2pSources.length > 0 && (
                    <div>
                      <p className="px-2 pt-1 pb-1 text-[10px] font-semibold uppercase tracking-wider text-[#8CC8FF]/80">
                        P2P Torrent ({p2pSources.length})
                      </p>
                      <div className="space-y-1">
                        {p2pSources.map((opt) => {
                          const isSwitching = switchingSourceKey === opt.key;
                          const badges = opt.stream.score?.badges ?? [];
                          return (
                            <button
                              key={opt.key}
                              type="button"
                              disabled={Boolean(switchingSourceKey)}
                              onClick={() => void handleSwitchSource(opt)}
                              className="flex w-full flex-col gap-1 rounded-xl bg-white/[0.05] px-3 py-2 text-left text-white/85 transition hover:bg-white/[0.14] disabled:opacity-50"
                            >
                              <div className="flex items-center justify-between gap-2">
                                <span className="truncate text-xs font-semibold">
                                  {opt.stream.name ?? opt.addonName}
                                </span>
                                <span className="shrink-0 text-[10px] font-medium text-[#8CC8FF]">
                                  {isSwitching ? "Starting P2P..." : opt.peersLabel ?? "P2P"}
                                </span>
                              </div>
                              {(opt.stream.title || opt.stream.description) && (
                                <p className="line-clamp-2 text-[11px] opacity-75">
                                  {opt.stream.title ?? opt.stream.description}
                                </p>
                              )}
                              {badges.length > 0 && (
                                <div className="flex flex-wrap gap-1 pt-0.5">
                                  {badges.slice(0, 5).map((b) => (
                                    <span
                                      key={b}
                                      className="rounded-full bg-white/10 px-1.5 py-0.5 text-[9px] font-semibold uppercase text-white/80"
                                    >
                                      {b}
                                    </span>
                                  ))}
                                </div>
                              )}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  )}
                </div>
              )}
            </div>
          )}

          {activePopover === "episodes" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <span className="text-xs font-semibold text-white">Episodes (E)</span>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>
              {drawerSeasons.length > 1 && (
                <div className="mb-2 flex flex-wrap gap-1 px-1">
                  {drawerSeasons.map((seasonNum) => {
                    const selected = seasonNum === activeDrawerSeason;
                    return (
                      <button
                        key={seasonNum}
                        type="button"
                        onClick={() => setDrawerSeason(seasonNum)}
                        className={`rounded-full px-2.5 py-1 text-[11px] font-medium transition ${
                          selected
                            ? "bg-white text-[#08090C] font-semibold"
                            : "bg-white/[0.08] text-white/75 hover:bg-white/[0.16] hover:text-white"
                        }`}
                      >
                        S{seasonNum}
                      </button>
                    );
                  })}
                </div>
              )}
              <div className="max-h-72 space-y-1 overflow-y-auto pr-1">
                {drawerEpisodes.length === 0 ? (
                  <div className="px-3 py-6 text-center text-xs text-white/55">
                    No episodes found for Season {activeDrawerSeason}.
                  </div>
                ) : (
                  drawerEpisodes.map((ep) => {
                    const isCurrent = ep.videoId === targetVideoId;
                    const isSwitching = episodeSwitchId === ep.videoId;
                    return (
                      <button
                        key={ep.videoId}
                        type="button"
                        disabled={Boolean(episodeSwitchId)}
                        onClick={() => {
                          if (isCurrent) {
                            setActivePopover(null);
                            return;
                          }
                          setEpisodeSwitchId(ep.videoId);
                          void jumpToEpisodeInQueue(ep, false).finally(() => {
                            setEpisodeSwitchId(null);
                            setActivePopover(null);
                          });
                        }}
                        className={`flex w-full items-center justify-between gap-2 rounded-xl px-3 py-2 text-left transition disabled:opacity-50 ${
                          isCurrent
                            ? "bg-white text-[#08090C]"
                            : "bg-white/[0.05] text-white/85 hover:bg-white/[0.14]"
                        }`}
                      >
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2">
                            <span className="shrink-0 font-mono text-[11px] font-semibold opacity-75">
                              S{ep.seasonNumber ?? activeDrawerSeason}E{ep.episodeNumber ?? 0}
                            </span>
                            <span className="truncate text-xs font-semibold">{ep.title}</span>
                          </div>
                        </div>
                        <span className="shrink-0 text-[10px] font-medium opacity-70">
                          {isSwitching ? "Loading..." : isCurrent ? "Playing" : "Play"}
                        </span>
                      </button>
                    );
                  })
                )}
              </div>
            </div>
          )}

          {activePopover === "chapters" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setActivePopover("more")}
                    className="rounded-full p-1 text-white/55 transition hover:bg-white/10 hover:text-white"
                    aria-label="Back to More"
                  >
                    <IconChevronLeft size={14} />
                  </button>
                  <span className="text-xs font-semibold text-white">Chapters (C)</span>
                </div>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>
              <div className="max-h-64 space-y-1 overflow-y-auto pr-1">
                {(snapshot.chapters ?? []).map((ch, idx) => {
                  const chapters = snapshot.chapters ?? [];
                  const nextTime = chapters[idx + 1]?.time_sec ?? Number.POSITIVE_INFINITY;
                  const isCurrent =
                    snapshot.position_sec >= ch.time_sec && snapshot.position_sec < nextTime;
                  return (
                    <button
                      key={`${ch.time_sec}-${idx}`}
                      type="button"
                      onClick={() => {
                        void sendCommand({ type: "seek_absolute", position_sec: ch.time_sec });
                        broadcastWatchPartySync(snapshotRef.current, snapshotRef.current.paused, ch.time_sec);
                        setActivePopover(null);
                      }}
                      className={`flex w-full items-center justify-between gap-2 rounded-xl px-3 py-2 text-left text-xs transition ${
                        isCurrent
                          ? "bg-white text-[#08090C] font-semibold"
                          : "text-white/85 hover:bg-white/10"
                      }`}
                    >
                      <span className="truncate">{ch.title || `Chapter ${idx + 1}`}</span>
                      <span className="shrink-0 font-mono text-[10px] opacity-70">
                        {formatTime(ch.time_sec)}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {activePopover === "sleep" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setActivePopover("more")}
                    className="rounded-full p-1 text-white/55 transition hover:bg-white/10 hover:text-white"
                    aria-label="Back to More"
                  >
                    <IconChevronLeft size={14} />
                  </button>
                  <span className="text-xs font-semibold text-white">Sleep Timer</span>
                </div>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>
              <div className="space-y-1">
                {SLEEP_TIMER_OPTIONS.map((opt) => {
                  const selected = sleepMode === opt.mode;
                  return (
                    <button
                      key={opt.mode}
                      type="button"
                      onClick={() => handleSelectSleepMode(opt.mode)}
                      className={`flex w-full flex-col rounded-xl px-3 py-2 text-left transition ${
                        selected
                          ? "bg-white text-[#08090C]"
                          : "text-white/80 hover:bg-white/10"
                      }`}
                    >
                      <span className="text-xs font-semibold">{opt.label}</span>
                      <span className="text-[10px] opacity-65">{opt.desc}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {activePopover === "speed" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setActivePopover("more")}
                    className="rounded-full p-1 text-white/55 transition hover:bg-white/10 hover:text-white"
                    aria-label="Back to More"
                  >
                    <IconChevronLeft size={14} />
                  </button>
                  <span className="text-xs font-semibold text-white">Playback Speed</span>
                </div>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>
              <div className="grid grid-cols-3 gap-1.5">
                {SPEED_PRESETS.map((rate) => {
                  const selected = Math.abs(snapshot.speed - rate) < 0.01;
                  return (
                    <button
                      key={rate}
                      type="button"
                      onClick={() => {
                        void sendCommand({ type: "set_speed", speed: rate });
                        broadcastWatchPartySync({ ...snapshotRef.current, speed: rate });
                        setActivePopover(null);
                      }}
                      className={`rounded-xl py-2 text-xs font-medium transition ${
                        selected
                          ? "bg-white text-[#08090C] font-semibold"
                          : "bg-white/[0.06] text-white/80 hover:bg-white/[0.14]"
                      }`}
                    >
                      {rate}x
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {activePopover === "aspect" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <div className="flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => setActivePopover("more")}
                    className="rounded-full p-1 text-white/55 transition hover:bg-white/10 hover:text-white"
                    aria-label="Back to More"
                  >
                    <IconChevronLeft size={14} />
                  </button>
                  <span className="text-xs font-semibold text-white">Aspect Ratio</span>
                </div>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>
              <div className="space-y-1">
                {ASPECT_OPTIONS.map((opt) => {
                  const selected = snapshot.aspect_mode === opt.mode;
                  return (
                    <button
                      key={opt.mode}
                      type="button"
                      onClick={() => {
                        void sendCommand({ type: "set_aspect_mode", mode: opt.mode });
                        setActivePopover(null);
                      }}
                      className={`flex w-full flex-col rounded-xl px-3 py-2 text-left transition ${
                        selected
                          ? "bg-white text-[#08090C]"
                          : "text-white/80 hover:bg-white/10"
                      }`}
                    >
                      <span className="text-xs font-semibold">{opt.label}</span>
                      <span className="text-[10px] opacity-65">{opt.desc}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {activePopover === "more" && (
            <div className="apple-glass rounded-2xl p-2.5 shadow-2xl">
              <div className="mb-1.5 flex items-center justify-between px-2 pt-0.5">
                <span className="text-xs font-semibold text-white">More Controls</span>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>
              <div className="space-y-0.5 text-xs">
                {nextEpisode && onReplaceTarget && (
                  <button
                    type="button"
                    disabled={nextEpStarting}
                    onClick={() => {
                      setActivePopover(null);
                      void handlePlayNextEpisode();
                    }}
                    className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12 disabled:opacity-50"
                  >
                    <span className="flex items-center gap-2.5 font-medium">
                      <IconNext size={14} className="text-white/75" />
                      <span>
                        {nextEpStarting
                          ? `Loading S${nextEpisode.seasonNumber ?? 0}E${nextEpisode.episodeNumber ?? 0}...`
                          : "Next Episode"}
                      </span>
                    </span>
                    <span className="font-mono text-[10px] text-white/50">
                      S{nextEpisode.seasonNumber ?? 0}E{nextEpisode.episodeNumber ?? 0}
                    </span>
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => setActivePopover("video")}
                  className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconPicture size={14} className="text-white/75" />
                    <span>Picture</span>
                  </span>
                  <span className="font-mono text-[10px] text-white/50">V</span>
                </button>

                <button
                  type="button"
                  onClick={() => setActivePopover("speed")}
                  className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconSpeed size={14} className="text-white/75" />
                    <span>Speed</span>
                  </span>
                  <span className="font-mono text-[10px] text-white/65">{snapshot.speed}x</span>
                </button>

                <button
                  type="button"
                  onClick={() => setActivePopover("aspect")}
                  className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconAspect size={14} className="text-white/75" />
                    <span>Aspect</span>
                  </span>
                  <span className="text-[10px] text-white/65">
                    {formatAspectLabel(snapshot.aspect_mode)}
                  </span>
                </button>

                <button
                  type="button"
                  onClick={() => {
                    handleToggleAudioOnly();
                    setActivePopover(null);
                  }}
                  className={`flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left transition ${
                    audioOnlyMode
                      ? "bg-[#0A84FF]/20 text-[#8CC8FF] hover:bg-[#0A84FF]/30"
                      : "text-white/90 hover:bg-white/12"
                  }`}
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <span className="text-sm leading-none">🎧</span>
                    <span>Audio-Only Mode</span>
                  </span>
                  <span className="font-mono text-[10px] opacity-75">
                    {audioOnlyMode ? "ON" : "Off"}
                  </span>
                </button>

                <button
                  type="button"
                  onClick={() => setActivePopover("sleep")}
                  className={`flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left transition ${
                    sleepBadgeLabel
                      ? "bg-[#0A84FF]/20 text-[#8CC8FF] hover:bg-[#0A84FF]/30"
                      : "text-white/90 hover:bg-white/12"
                  }`}
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconSleep size={14} className={sleepBadgeLabel ? "text-[#8CC8FF]" : "text-white/75"} />
                    <span>Sleep Timer</span>
                  </span>
                  <span className="font-mono text-[10px] opacity-75">
                    {sleepBadgeLabel ?? "Off"}
                  </span>
                </button>

                <button
                  type="button"
                  onClick={() => setActivePopover("watch_party")}
                  className={`flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left transition ${
                    watchPartyStatus.connected
                      ? "bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/30"
                      : "text-white/90 hover:bg-white/12"
                  }`}
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconParty size={14} className={watchPartyStatus.connected ? "text-emerald-300" : "text-white/75"} />
                    <span>Watch Party</span>
                  </span>
                  <span className="font-mono text-[10px] opacity-75">
                    {watchPartyStatus.connected ? `${watchPartyStatus.peer_count} online` : "W"}
                  </span>
                </button>

                {(snapshot.chapters?.length ?? 0) > 0 && (
                  <button
                    type="button"
                    onClick={() => setActivePopover("chapters")}
                    className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                  >
                    <span className="flex items-center gap-2.5 font-medium">
                      <IconChapters size={14} className="text-white/75" />
                      <span>Chapters</span>
                    </span>
                    <span className="font-mono text-[10px] text-white/50">
                      {snapshot.chapters?.length} · C
                    </span>
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => setActivePopover("insight")}
                  className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconInfo size={14} className="text-white/75" />
                    <span>InSight</span>
                  </span>
                  <span className="text-[10px] text-white/50">Cast &amp; Info</span>
                </button>

                <div className="my-1 border-t border-white/10" />

                <button
                  type="button"
                  onClick={() => {
                    setActivePopover(null);
                    void handleToggleStats();
                  }}
                  className={`flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left transition ${
                    statsEnabled
                      ? "bg-white/15 text-white"
                      : "text-white/90 hover:bg-white/12"
                  }`}
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconStats size={14} className="text-white/75" />
                    <span>Stats for Nerds</span>
                  </span>
                  <span className="font-mono text-[10px] text-white/55">
                    {statsEnabled ? "On" : "I"}
                  </span>
                </button>

                <button
                  type="button"
                  onClick={() => {
                    setActivePopover(null);
                    void handleToggleMiniMode();
                  }}
                  className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconPiP size={14} className="text-white/75" />
                    <span>Mini-Player PiP</span>
                  </span>
                  <span className="font-mono text-[10px] text-white/50">P</span>
                </button>

                <button
                  type="button"
                  onClick={() => {
                    setActivePopover(null);
                    void handleTakeScreenshot();
                  }}
                  className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconCamera size={14} className="text-white/75" />
                    <span>Screenshot</span>
                  </span>
                  <span className="font-mono text-[10px] text-white/50">F12</span>
                </button>

                <button
                  type="button"
                  onClick={() => {
                    setActivePopover(null);
                    setShowShortcuts(true);
                  }}
                  className="flex w-full items-center justify-between gap-3 rounded-xl px-2.5 py-2 text-left text-white/90 transition hover:bg-white/12"
                >
                  <span className="flex items-center gap-2.5 font-medium">
                    <IconKeyboard size={14} className="text-white/75" />
                    <span>Shortcuts</span>
                  </span>
                  <span className="font-mono text-[10px] text-white/50">?</span>
                </button>
              </div>
            </div>
          )}

          {activePopover === "watch_party" && (
            <div className="apple-glass rounded-2xl p-3.5 shadow-2xl">
              <div className="mb-2.5 flex items-center justify-between px-1">
                <div className="flex items-start gap-1.5">
                  <button
                    type="button"
                    onClick={() => setActivePopover("more")}
                    className="mt-0.5 rounded-full p-1 text-white/55 transition hover:bg-white/10 hover:text-white"
                    aria-label="Back to More"
                  >
                    <IconChevronLeft size={14} />
                  </button>
                  <div>
                    <span className="text-xs font-semibold text-white">Watch Party (W)</span>
                    <p className="text-[10px] text-white/50">
                      {watchPartyStatus.connected
                        ? `${watchPartyStatus.is_host ? "Hosting" : "Joined"} · Room ${watchPartyStatus.room_code ?? ""} · ${watchPartyStatus.peer_count} online`
                        : "Sync play, pause & seeks with friends over LAN or WebSocket relay"}
                    </p>
                  </div>
                </div>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="rounded-full p-1 text-white/50 transition hover:bg-white/10 hover:text-white"
                  aria-label="Close"
                >
                  <IconClose size={13} />
                </button>
              </div>

              {wpError && (
                <div className="mb-2 rounded-xl bg-red-500/20 px-3 py-1.5 text-[11px] text-red-200">
                  {wpError}
                </div>
              )}

              {!watchPartyStatus.connected ? (
                <div className="space-y-2.5 text-xs">
                  <div className="grid grid-cols-2 gap-2">
                    <label className="space-y-1">
                      <span className="block text-[10px] text-white/60">Nickname</span>
                      <input
                        type="text"
                        value={wpNicknameInput}
                        onChange={(e) => setWpNicknameInput(e.target.value)}
                        placeholder="Your name"
                        className="w-full rounded-xl border border-white/[0.1] bg-[#08090C]/90 px-2.5 py-1.5 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                      />
                    </label>
                    <label className="space-y-1">
                      <span className="block text-[10px] text-white/60">Room Code</span>
                      <input
                        type="text"
                        value={wpRoomInput}
                        onChange={(e) => setWpRoomInput(e.target.value.toUpperCase())}
                        placeholder="Auto if hosting"
                        className="w-full rounded-xl border border-white/[0.1] bg-[#08090C]/90 px-2.5 py-1.5 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                      />
                    </label>
                  </div>

                  <label className="block space-y-1">
                    <span className="block text-[10px] text-white/60">
                      Server WebSocket URL (required to Join)
                    </span>
                    <input
                      type="text"
                      value={wpServerInput}
                      onChange={(e) => setWpServerInput(e.target.value)}
                      placeholder="ws://192.168.1.10:51234/ws or wss://..."
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C]/90 px-2.5 py-1.5 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>

                  <div className="flex gap-2 pt-1">
                    <button
                      type="button"
                      disabled={wpBusy}
                      onClick={() => void handleWatchPartyHost()}
                      className="apple-pill-cta flex-1 rounded-full py-1.5 text-xs font-semibold disabled:opacity-50"
                    >
                      {wpBusy ? "Starting..." : "Host Room"}
                    </button>
                    <button
                      type="button"
                      disabled={wpBusy || !wpServerInput.trim() || !wpRoomInput.trim()}
                      onClick={() => void handleWatchPartyJoin()}
                      className="flex-1 rounded-full bg-white/[0.12] py-1.5 text-xs font-medium text-white hover:bg-white/[0.2] disabled:opacity-45"
                    >
                      Join Room
                    </button>
                  </div>
                </div>
              ) : (
                <div className="space-y-2.5 text-xs">
                  <div className="rounded-xl bg-white/[0.06] px-3 py-2">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-mono text-[11px] text-white/85">
                        {watchPartyStatus.share_url ?? watchPartyStatus.server_url} ·{" "}
                        <span className="text-emerald-300">{watchPartyStatus.room_code}</span>
                      </span>
                      <button
                        type="button"
                        onClick={() => {
                          const shareText = `URL: ${watchPartyStatus.share_url ?? watchPartyStatus.server_url ?? ""}\nRoom: ${watchPartyStatus.room_code ?? ""}`;
                          void navigator.clipboard?.writeText(shareText).catch(() => {});
                          showToast("Copied Watch Party invite info");
                        }}
                        className="shrink-0 rounded-full bg-white/[0.1] px-2.5 py-1 text-[10px] font-medium text-white hover:bg-white/[0.2]"
                      >
                        Copy
                      </button>
                    </div>
                  </div>

                  <div className="flex gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        broadcastWatchPartySync(snapshotRef.current);
                        showToast("Synced timestamp to Watch Party");
                      }}
                      className="flex-1 rounded-full bg-[#0A84FF]/25 py-1.5 text-xs font-medium text-[#8CC8FF] hover:bg-[#0A84FF]/35"
                    >
                      Sync Now
                    </button>
                    <button
                      type="button"
                      disabled={wpBusy}
                      onClick={() => void handleWatchPartyLeave()}
                      className="rounded-full bg-red-500/20 px-4 py-1.5 text-xs font-medium text-red-200 hover:bg-red-500/35 disabled:opacity-50"
                    >
                      Leave
                    </button>
                  </div>

                  <div className="max-h-32 space-y-1 overflow-y-auto rounded-xl bg-black/25 p-2">
                    {wpChatMessages.length === 0 ? (
                      <p className="py-2 text-center text-[10px] text-white/40">
                        Room chat messages appear here
                      </p>
                    ) : (
                      wpChatMessages.map((msg, idx) => (
                        <p key={`${msg.ts_ms}-${idx}`} className="text-[11px] leading-snug text-white/85">
                          <span className="font-semibold text-[#8CC8FF]">{msg.sender}: </span>
                          <span>{msg.text}</span>
                        </p>
                      ))
                    )}
                  </div>

                  <form
                    onSubmit={(e) => {
                      e.preventDefault();
                      void handleWatchPartySendChat();
                    }}
                    className="flex gap-1.5"
                  >
                    <input
                      type="text"
                      value={wpChatInput}
                      onChange={(e) => setWpChatInput(e.target.value)}
                      placeholder="Send message to room..."
                      className="min-w-0 flex-1 rounded-xl border border-white/[0.1] bg-[#08090C]/90 px-2.5 py-1.5 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                    <button
                      type="submit"
                      disabled={!wpChatInput.trim()}
                      className="rounded-xl bg-white/[0.14] px-3 py-1.5 text-xs font-medium text-white hover:bg-white/[0.24] disabled:opacity-40"
                    >
                      Send
                    </button>
                  </form>
                </div>
              )}
            </div>
          )}
        </div>
      )}

      {/* Bottom Floating Frosted-Glass Capsule Dock */}
      <footer
        className={`z-20 px-6 pb-6 pt-4 transition-opacity duration-300 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <div className="apple-glass mx-auto max-w-5xl rounded-2xl px-5 py-3.5 shadow-2xl">
          {/* Custom Scrubber with Buffered Track Fill */}
          <div className="mb-3 flex items-center gap-3">
            <span className="w-12 text-right font-mono text-[11px] text-white/80">
              {formatTime(effectivePosition)}
            </span>
            <div
              className="relative flex flex-1 items-center"
              onMouseMove={(e) => {
                if (!hasDuration) return;
                const rect = e.currentTarget.getBoundingClientRect();
                if (rect.width <= 0) return;
                const pct = Math.max(0, Math.min(100, ((e.clientX - rect.left) / rect.width) * 100));
                const sec = (pct / 100) * snapshot.duration_sec;
                setHoverPreview({ sec, pct });
              }}
              onMouseLeave={() => setHoverPreview(null)}
            >
              {hoverPreview && hasDuration && (
                <div
                  role="tooltip"
                  className="pointer-events-none absolute bottom-full z-30 mb-3 -translate-x-1/2 rounded-xl border border-white/15 bg-[#0E1016]/95 px-2.5 py-1.5 text-center shadow-2xl"
                  style={{ left: `${hoverTooltipLeftPct}%` }}
                >
                  <div className="font-mono text-[11px] font-semibold text-white tabular-nums">
                    {formatTime(hoverPreview.sec)}
                  </div>
                  {hoveredSkipSegment && (
                    <div
                      className={`mt-0.5 flex items-center justify-center gap-1 whitespace-nowrap text-[10px] font-semibold ${skipSegmentTextClass(
                        hoveredSkipSegment.kind
                      )}`}
                    >
                      <span
                        aria-hidden="true"
                        className={`h-1.5 w-1.5 rounded-full ${skipSegmentDotClass(
                          hoveredSkipSegment.kind
                        )}`}
                      />
                      <span>{skipSegmentShortLabel(hoveredSkipSegment.kind)}</span>
                    </div>
                  )}
                  {hoveredChapter?.title && (
                    <div className="mt-0.5 max-w-[190px] truncate text-[10px] text-white/70">
                      {hoveredChapter.title}
                    </div>
                  )}
                </div>
              )}
              <div className="pointer-events-none h-1 w-full overflow-hidden rounded-full bg-white/20">
                <div
                  className="h-full bg-white/35 transition-all"
                  style={{ width: `${bufferedPct}%` }}
                />
              </div>
              <div
                className="pointer-events-none absolute left-0 h-1 rounded-full bg-white"
                style={{ width: `${playedPct}%` }}
              />
              {hasDuration &&
                visibleSkipMarkers.map(({ seg, start, end }, idx) => (
                  <span
                    key={`${skipKey(seg)}-${idx}`}
                    aria-hidden="true"
                    className={`pointer-events-none absolute top-1/2 z-[8] h-1.5 -translate-y-1/2 rounded-[2px] ${skipSegmentBarClass(
                      seg.kind
                    )}`}
                    style={{
                      left: `${(start / snapshot.duration_sec) * 100}%`,
                      width: `${((end - start) / snapshot.duration_sec) * 100}%`,
                    }}
                  />
                ))}
              {hasDuration &&
                sortedChapters
                  .filter((ch) => ch.time_sec > 0)
                  .map((ch, idx) => (
                    <span
                      key={`${ch.time_sec}-${idx}`}
                      aria-hidden="true"
                      className="pointer-events-none absolute top-1/2 z-10 h-2.5 w-0.5 -translate-x-1/2 -translate-y-1/2 rounded-full bg-white/85"
                      style={{ left: `${(ch.time_sec / snapshot.duration_sec) * 100}%` }}
                    />
                  ))}
              {hoverPreview && hasDuration && (
                <span
                  aria-hidden="true"
                  className="pointer-events-none absolute top-1/2 z-10 h-3 w-px -translate-x-1/2 -translate-y-1/2 bg-white/65"
                  style={{ left: `${hoverPreview.pct}%` }}
                />
              )}
              <input
                type="range"
                min={0}
                max={maxDuration}
                step={0.25}
                value={Math.min(effectivePosition, maxDuration)}
                onPointerDown={() => {
                  scrubCommittedRef.current = false;
                }}
                onChange={(e) => {
                  scrubCommittedRef.current = false;
                  setScrubSec(Number(e.target.value));
                }}
                onPointerUp={(e) => {
                  if (scrubCommittedRef.current) return;
                  scrubCommittedRef.current = true;
                  const pos = Number((e.target as HTMLInputElement).value);
                  setScrubSec(null);
                  void sendCommand({ type: "seek_absolute", position_sec: pos });
                  broadcastWatchPartySync(snapshotRef.current, snapshotRef.current.paused, pos);
                }}
                onPointerCancel={() => {
                  scrubCommittedRef.current = true;
                  setScrubSec(null);
                }}
                onMouseUp={(e) => {
                  if (scrubCommittedRef.current) return;
                  scrubCommittedRef.current = true;
                  const pos = Number((e.target as HTMLInputElement).value);
                  setScrubSec(null);
                  void sendCommand({ type: "seek_absolute", position_sec: pos });
                  broadcastWatchPartySync(snapshotRef.current, snapshotRef.current.paused, pos);
                }}
                onKeyUp={(e) => {
                  const pos = Number((e.target as HTMLInputElement).value);
                  setScrubSec(null);
                  void sendCommand({ type: "seek_absolute", position_sec: pos });
                  broadcastWatchPartySync(snapshotRef.current, snapshotRef.current.paused, pos);
                }}
                aria-label="Seek position"
                className="absolute inset-0 z-20 h-4 w-full cursor-pointer opacity-0"
              />
            </div>
            <span className="w-12 font-mono text-[11px] text-white/55">
              {formatTime(snapshot.duration_sec)}
            </span>
          </div>

          {/* Transport & Popover Pill Row */}
          <div className="flex items-center justify-between gap-2 whitespace-nowrap">
            <div className="flex shrink-0 items-center gap-1.5">
              <button
                type="button"
                onClick={() => void handleTogglePause()}
                className="apple-pill-cta flex items-center gap-1.5 rounded-full px-4 py-1.5 text-xs font-semibold"
                title="Play / Pause (Space)"
                aria-label={snapshot.paused ? "Play" : "Pause"}
              >
                {snapshot.paused ? <IconPlay size={13} /> : <IconPause size={13} />}
                <span>{snapshot.paused ? "Play" : "Pause"}</span>
              </button>

              <button
                type="button"
                onClick={() =>
                  void sendCommand({ type: "seek_relative", delta_sec: -10 }).then((next) => {
                    if (next) broadcastWatchPartySync(next, next.paused, next.position_sec);
                  })
                }
                className="flex items-center gap-1 rounded-full bg-white/[0.08] px-2.5 py-1.5 text-xs font-medium text-white/85 transition hover:bg-white/[0.16]"
                title="Seek -10s (ArrowLeft)"
                aria-label="Rewind 10 seconds"
              >
                <IconRewind size={13} />
                <span>10</span>
              </button>

              <button
                type="button"
                onClick={() =>
                  void sendCommand({ type: "seek_relative", delta_sec: 10 }).then((next) => {
                    if (next) broadcastWatchPartySync(next, next.paused, next.position_sec);
                  })
                }
                className="flex items-center gap-1 rounded-full bg-white/[0.08] px-2.5 py-1.5 text-xs font-medium text-white/85 transition hover:bg-white/[0.16]"
                title="Seek +10s (ArrowRight)"
                aria-label="Forward 10 seconds"
              >
                <span>10</span>
                <IconForward size={13} />
              </button>

              <div className="ml-0.5 flex items-center gap-2 rounded-full bg-white/[0.08] px-2.5 py-1.5">
                <button
                  type="button"
                  onClick={() => void sendCommand({ type: "toggle_mute" })}
                  className="flex items-center text-white/85 transition hover:text-white"
                  title="Mute (M)"
                  aria-label={snapshot.muted ? "Unmute" : "Mute"}
                >
                  {snapshot.muted || snapshot.volume <= 0 ? (
                    <IconMute size={14} />
                  ) : (
                    <IconVolume size={14} />
                  )}
                </button>
                {!miniMode && (
                  <>
                    <input
                      type="range"
                      min={0}
                      max={200}
                      step={5}
                      value={snapshot.muted ? 0 : Math.round(snapshot.volume)}
                      onChange={(e) =>
                        void sendCommand({ type: "set_volume", volume: Number(e.target.value) })
                      }
                      aria-label="Volume"
                      className="h-1 w-16 cursor-pointer accent-white sm:w-20"
                    />
                    <span className="w-8 text-right font-mono text-[10px] text-white/65">
                      {snapshot.muted ? "0%" : `${Math.round(snapshot.volume)}%`}
                    </span>
                  </>
                )}
              </div>
            </div>

            {!miniMode && (
              <div className="flex shrink-0 items-center justify-end gap-1.5">
                <button
                  type="button"
                  onClick={() => togglePopover("audio")}
                  className={`flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-medium transition ${
                    activePopover === "audio"
                      ? "bg-white text-[#08090C]"
                      : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                  }`}
                  title="Audio Tracks (A)"
                >
                  <IconAudio size={14} />
                  <span>Audio</span>
                </button>

                <button
                  type="button"
                  onClick={() => togglePopover("subtitles")}
                  className={`flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-medium transition ${
                    activePopover === "subtitles"
                      ? "bg-white text-[#08090C]"
                      : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                  }`}
                  title="Subtitles, Dual Sub & Delay (S)"
                >
                  <IconSubtitles size={14} />
                  <span>Subtitles</span>
                </button>

                {episodesQueue.length > 0 && onReplaceTarget && (
                  <button
                    type="button"
                    onClick={() => {
                      setDrawerSeason(effectiveSeason ?? drawerSeasons[0] ?? 1);
                      togglePopover("episodes");
                    }}
                    className={`flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-medium transition ${
                      activePopover === "episodes"
                        ? "bg-white text-[#08090C]"
                        : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                    }`}
                    title="Episodes Drawer (E)"
                  >
                    <IconEpisodes size={14} />
                    <span>Episodes</span>
                  </button>
                )}

                {onReplaceTarget && targetVideoId && (
                  <button
                    type="button"
                    onClick={() => togglePopover("sources")}
                    className={`flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-medium transition ${
                      activePopover === "sources"
                        ? "bg-white text-[#08090C]"
                        : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                    }`}
                    title="Switch Source (Q)"
                  >
                    <IconSources size={14} />
                    <span>Sources</span>
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => togglePopover("more")}
                  className={`relative flex items-center gap-1.5 rounded-full px-3 py-1.5 text-xs font-medium transition ${
                    activePopover === "more" || isSecondaryPopover(activePopover)
                      ? "bg-white text-[#08090C]"
                      : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                  }`}
                  title="More controls (Picture, Speed, Aspect, Sleep, Watch Party, Chapters, InSight, Stats, PiP, Screenshot, Shortcuts)"
                  aria-label="More controls"
                >
                  <IconMore size={15} />
                  <span>More</span>
                  {(watchPartyStatus.connected || sleepBadgeLabel) &&
                    activePopover !== "more" &&
                    !isSecondaryPopover(activePopover) && (
                      <span
                        aria-hidden="true"
                        className={`h-1.5 w-1.5 rounded-full ${
                          watchPartyStatus.connected ? "bg-emerald-400" : "bg-[#0A84FF]"
                        }`}
                      />
                    )}
                </button>

                <button
                  type="button"
                  onClick={() => void handleToggleFullscreen()}
                  className="flex h-8 w-8 items-center justify-center rounded-full bg-white/[0.08] text-white/85 transition hover:bg-white/[0.16] hover:text-white"
                  title={isFullscreen ? "Exit Fullscreen (F)" : "Fullscreen (F)"}
                  aria-label={isFullscreen ? "Exit Fullscreen" : "Fullscreen"}
                >
                  {isFullscreen ? <IconExitFullscreen size={15} /> : <IconFullscreen size={15} />}
                </button>
              </div>
            )}
          </div>
        </div>
      </footer>

      {/* Apple TV InSight / Cast Bottom Drawer */}
      {activePopover === "insight" && !miniMode && (
        <div className="apple-glass fixed inset-x-10 bottom-32 z-40 max-h-[46vh] overflow-y-auto rounded-2xl p-6 shadow-2xl">
          <div className="mb-3 flex items-center justify-between">
            <div>
              <p className="text-[11px] font-bold uppercase tracking-wider text-white/55">
                InSight · Cast &amp; Info
              </p>
              <h3 className="text-lg font-bold text-white">{target.title}</h3>
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => setActivePopover("more")}
                className="flex items-center gap-1 rounded-full bg-white/10 px-3 py-1 text-xs text-white/85 transition hover:bg-white/20"
              >
                <IconChevronLeft size={13} />
                <span>More</span>
              </button>
              <button
                type="button"
                onClick={() => setActivePopover(null)}
                className="rounded-full bg-white/10 px-3.5 py-1 text-xs text-white hover:bg-white hover:text-[#08090C]"
              >
                Close
              </button>
            </div>
          </div>
          {target.plot && (
            <p className="mb-4 max-w-3xl text-xs leading-relaxed text-white/75">{target.plot}</p>
          )}
          {target.cast && target.cast.length > 0 ? (
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-4 md:grid-cols-5">
              {target.cast.slice(0, 10).map((c) => (
                <div
                  key={`${c.name}-${c.role ?? ""}`}
                  className="flex items-center gap-2.5 rounded-2xl bg-white/[0.06] p-2"
                >
                  {c.photo ? (
                    <img
                      src={optimizeImageUrl(c.photo, "poster") ?? c.photo}
                      alt={c.name}
                      className="h-10 w-10 shrink-0 rounded-full object-cover"
                    />
                  ) : (
                    <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-white/15 text-xs font-bold text-white">
                      {c.name.slice(0, 2).toUpperCase()}
                    </div>
                  )}
                  <div className="min-w-0">
                    <p className="truncate text-xs font-semibold text-white">{c.name}</p>
                    {c.role && <p className="truncate text-[10px] text-white/55">{c.role}</p>}
                  </div>
                </div>
              ))}
            </div>
          ) : (
            <p className="text-xs text-white/55">No cast credits provided by metadata addon.</p>
          )}
        </div>
      )}
      {/* Keyboard Shortcuts Cheat-Sheet Modal */}
      {showShortcuts && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Keyboard Shortcuts"
          onClick={() => setShowShortcuts(false)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-6"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="apple-glass w-full max-w-2xl rounded-2xl p-6 shadow-2xl"
          >
            <div className="mb-4 flex items-center justify-between border-b border-white/10 pb-3">
              <div>
                <h2 className="text-sm font-semibold text-white">Keyboard Shortcuts</h2>
                <p className="mt-0.5 text-[11px] text-white/50">
                  Press <kbd className="rounded bg-white/10 px-1 py-0.5 font-mono text-[10px] text-white/80">?</kbd> or{" "}
                  <kbd className="rounded bg-white/10 px-1 py-0.5 font-mono text-[10px] text-white/80">Esc</kbd> to dismiss
                </p>
              </div>
              <button
                type="button"
                onClick={() => setShowShortcuts(false)}
                className="rounded-full p-1.5 text-white/60 transition hover:bg-white/10 hover:text-white"
                aria-label="Close shortcuts"
              >
                <IconClose size={15} />
              </button>
            </div>

            <div className="grid grid-cols-1 gap-x-8 gap-y-2 sm:grid-cols-2">
              {PLAYER_SHORTCUTS.map((item) => (
                <div
                  key={item.keys}
                  className="flex items-center justify-between gap-3 rounded-lg px-2 py-1.5 text-xs transition hover:bg-white/[0.05]"
                >
                  <span className="truncate text-white/75">{item.label}</span>
                  <kbd className="shrink-0 rounded-md border border-white/15 bg-white/[0.08] px-2 py-0.5 font-mono text-[10px] font-medium text-white/90">
                    {item.keys}
                  </kbd>
                </div>
              ))}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default PlayerOverlay;
