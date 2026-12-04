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
} from "../types/player";
import type {
  AddonStreamGroup,
  AddonSubtitleGroup,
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
  UpsertWatchProgress,
} from "../types/stremio";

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

type ActivePopover = "audio" | "subtitles" | "speed" | "aspect" | null;

function formatSpeed(bps: number): string {
  if (!Number.isFinite(bps) || bps <= 0) return "0 KB/s";
  const mb = bps / (1024 * 1024);
  if (mb >= 1) return `${mb.toFixed(1)} MB/s`;
  return `${Math.round(bps / 1024)} KB/s`;
}

function skipLabel(kind: SkipSegmentKind): string {
  switch (kind) {
    case "intro":
      return "Skip Intro";
    case "recap":
      return "Skip Recap";
    case "outro":
      return "Skip Outro";
    case "post_credits":
      return "Skip Post-Credits";
  }
}

function skipKey(seg: SkipSegment): string {
  return `${seg.kind}:${seg.start_sec}:${seg.end_sec}`;
}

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
  audio_tracks: [],
  subtitle_tracks: [],
  active_audio_id: null,
  active_sub_id: null,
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
    const matchesKind = hint ? (isP2p === hint.preferP2p ? 10_000 : 0) : 0;
    const matchesRes =
      hint?.resolution && s.score?.resolution === hint.resolution ? 2_500 : 0;
    return matchesKind + matchesRes + (s.score?.score ?? 0);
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
  traktConnected: boolean;
  onReplaceTarget?: (next: PlayerLaunchTarget) => void;
  onClose: () => void;
}

export function PlayerOverlay({
  target,
  settings,
  traktConnected,
  onReplaceTarget,
  onClose,
}: PlayerOverlayProps) {
  const [streamUrl, setStreamUrl] = useState<string>(target.url || SAMPLE_HLS_URL);
  const [snapshot, setSnapshot] = useState<PlayerSnapshot>(INITIAL_SNAPSHOT);
  const [isFullscreen, setIsFullscreen] = useState<boolean>(false);
  const [hudVisible, setHudVisible] = useState<boolean>(true);
  const [activePopover, setActivePopover] = useState<ActivePopover>(null);
  const [playerError, setPlayerError] = useState<PlayerErrorPayload | null>(null);
  const [scrubSec, setScrubSec] = useState<number | null>(null);
  const [addonSubtitles, setAddonSubtitles] = useState<AddonSubOption[]>([]);
  const [selectedAddonSubUrl, setSelectedAddonSubUrl] = useState<string>("");
  const [p2pStats, setP2pStats] = useState<TorrentStats | null>(null);
  const [skipSegments, setSkipSegments] = useState<SkipSegment[]>([]);
  const [dismissedSkipKeys, setDismissedSkipKeys] = useState<Record<string, boolean>>({});
  const [skipAutoHidden, setSkipAutoHidden] = useState<boolean>(false);
  const [toastMessage, setToastMessage] = useState<string | null>(null);
  const [nextEpCountdown, setNextEpCountdown] = useState<number | null>(null);
  const [nextEpStarting, setNextEpStarting] = useState<boolean>(false);
  const [cancelledNextEpVideoId, setCancelledNextEpVideoId] = useState<string | null>(null);

  const idleTimerRef = useRef<number | null>(null);
  const toastTimerRef = useRef<number | null>(null);
  const resumeSoughtRef = useRef<boolean>(false);
  const initialPrefsAppliedRef = useRef<boolean>(false);
  const addonSubRestoredRef = useRef<boolean>(false);
  const savedTrackPrefRef = useRef<TrackPreference | null>(null);
  const autoSkippedKeysRef = useRef<Set<string>>(new Set());
  const traktStartedRef = useRef<boolean>(false);
  const snapshotRef = useRef<PlayerSnapshot>(INITIAL_SNAPSHOT);
  const activeUrlRef = useRef<string>(target.url);
  const closedExplicitlyRef = useRef<boolean>(false);
  const mountedRef = useRef<boolean>(false);
  const unmountCleanupTimerRef = useRef<number | null>(null);
  const autoPlayTriggeredForRef = useRef<string | null>(null);
  const activePopoverRef = useRef<ActivePopover>(null);

  const hasDuration = snapshot.duration_sec > 0;
  const isPaused = snapshot.paused;
  const targetUrl = target.url;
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
  const targetResumeMs = target.resumePositionMs;
  const targetEpisodesQueue = target.episodesQueue;
  const targetPreferredHint = target.preferredStreamHint ?? null;

  useEffect(() => {
    setStreamUrl(targetUrl || SAMPLE_HLS_URL);
    setNextEpCountdown(null);
    setNextEpStarting(false);
    setCancelledNextEpVideoId(null);
    setDismissedSkipKeys({});
    autoPlayTriggeredForRef.current = null;
  }, [targetUrl, targetVideoId]);

  useEffect(() => {
    activePopoverRef.current = activePopover;
  }, [activePopover]);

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
      if (!traktConnected || !targetImdbId) return;
      try {
        await invoke("trakt_scrobble", {
          action,
          mediaType: targetContentType,
          imdbId: targetImdbId,
          season: targetSeason,
          episode: targetEpisode,
          progress: computeProgressPercent(snap),
        });
      } catch {
        // Best-effort scrobble
      }
    },
    [targetContentType, targetEpisode, targetImdbId, targetSeason, traktConnected]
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
      try {
        await invoke("track_pref_save", { pref });
      } catch {
        // Best-effort track memory persistence
      }
    },
    [targetContentId]
  );

  const persistProgress = useCallback(
    async (snap: PlayerSnapshot, ended = false) => {
      if (!targetContentId || !activeUrlRef.current) return;
      const positionMs = Math.round(Math.max(0, snap.position_sec) * 1000);
      const durationMs = Math.round(Math.max(0, snap.duration_sec) * 1000);
      if (positionMs < 1000) return;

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
      if (activePopoverRef.current === null) {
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
      const next = await invoke<PlayerSnapshot>("player_command", { command });
      setSnapshot(next);
      setPlayerError(null);
      if (command.type === "load_url") {
        activeUrlRef.current = command.url;
      }
      return next;
    } catch (err) {
      setPlayerError(normalizeError(err));
      return null;
    }
  }, []);

  // Initialize mpv, load target URL, listen to throttled snapshots, and fetch addon subtitles
  useEffect(() => {
    let mounted = true;
    mountedRef.current = true;
    if (unmountCleanupTimerRef.current !== null) {
      window.clearTimeout(unmountCleanupTimerRef.current);
      unmountCleanupTimerRef.current = null;
    }
    let unlisten: (() => void) | undefined;
    resumeSoughtRef.current = false;
    initialPrefsAppliedRef.current = false;
    addonSubRestoredRef.current = false;
    savedTrackPrefRef.current = null;
    autoSkippedKeysRef.current = new Set();
    traktStartedRef.current = false;
    closedExplicitlyRef.current = false;

    if (targetContentId) {
      invoke<TrackPreference | null>("track_pref_get", { contentId: targetContentId })
        .then((pref) => {
          if (mounted) savedTrackPrefRef.current = pref;
        })
        .catch(() => {});
    }

    listen<PlayerSnapshot>("player://snapshot", (event) => {
      if (!mounted) return;
      setSnapshot(event.payload);
      if (event.payload.error) {
        setPlayerError({
          code: "MPV_RUNTIME_ERROR",
          message: event.payload.error,
          detail: "",
          dll_search_paths: [],
        });
      }
    })
      .then((fn) => {
        if (!mounted) {
          fn();
          return;
        }
        unlisten = fn;
      })
      .catch(() => {});

    (async () => {
      try {
        await invoke<PlayerInitStatus>("player_init", {
          config: {
            graphics_profile: settings.graphics_profile,
            hwdec_mode: settings.hwdec_mode,
            low_memory_mode: settings.graphics_profile !== "high_quality",
            hwdec: settings.hwdec_mode === "software" ? "no" : "auto-safe",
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
          await sendCommand({ type: "load_url", url: targetUrl });
        }
      } catch (err) {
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
      unlisten?.();
      if (!closedExplicitlyRef.current) {
        unmountCleanupTimerRef.current = window.setTimeout(() => {
          unmountCleanupTimerRef.current = null;
          if (!mountedRef.current && !closedExplicitlyRef.current) {
            void invoke("player_destroy").catch(() => {});
            if (targetP2pSessionId) {
              void invoke("engine_stop_session", { sessionId: targetP2pSessionId }).catch(() => {});
            }
          }
        }, 50);
      }
    };
  }, [
    sendCommand,
    settings.graphics_profile,
    settings.hwdec_mode,
    target.subtitle,
    targetBackdrop,
    targetContentId,
    targetContentType,
    targetEpisodeTitle,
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

  // Fetch IntroDB skip segments independently so setting hydration never restarts player_init
  useEffect(() => {
    let active = true;
    if (targetImdbId && settings.skip_intro_enabled) {
      invoke<SkipSegment[]>("introdb_segments", {
        imdbId: targetImdbId,
        season: targetSeason,
        episode: targetEpisode,
        isMovie: targetContentType.toLowerCase() === "movie",
      })
        .then((segs) => {
          if (active) setSkipSegments(segs);
        })
        .catch(() => {});
    } else {
      setSkipSegments([]);
    }
    return () => {
      active = false;
    };
  }, [
    settings.skip_intro_enabled,
    targetContentType,
    targetEpisode,
    targetImdbId,
    targetSeason,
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

  // Seek to saved resume position and apply profile style/track preferences once duration resolves
  useEffect(() => {
    if (!hasDuration) return;

    if (!resumeSoughtRef.current && targetResumeMs > 1000) {
      resumeSoughtRef.current = true;
      void sendCommand({
        type: "seek_absolute",
        position_sec: targetResumeMs / 1000,
      });
    }

    if (!initialPrefsAppliedRef.current) {
      initialPrefsAppliedRef.current = true;
      const pref = savedTrackPrefRef.current;
      const snap = snapshotRef.current;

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
          (pref?.audio_track_id != null
            ? snap.audio_tracks.find((t) => t.id === pref.audio_track_id)
            : undefined) ??
          (pref?.audio_lang
            ? snap.audio_tracks.find((t) => matchesLanguage(t.language, pref.audio_lang))
            : undefined) ??
          (settings.preferred_audio_lang
            ? snap.audio_tracks.find((t) =>
                matchesLanguage(t.language, settings.preferred_audio_lang)
              )
            : undefined);

        if (desiredAudio && desiredAudio.id !== snap.active_audio_id) {
          await sendCommand({ type: "select_audio_track", track_id: desiredAudio.id });
        }

        if (pref?.subtitle_mode === "disabled") {
          setSelectedAddonSubUrl("");
          await sendCommand({ type: "select_subtitle_track", track_id: null });
        } else if (pref?.subtitle_mode !== "addon") {
          const desiredSub =
            (pref?.subtitle_track_id != null
              ? snap.subtitle_tracks.find((t) => t.id === pref.subtitle_track_id)
              : undefined) ??
            (pref?.subtitle_lang
              ? snap.subtitle_tracks.find((t) =>
                  matchesLanguage(t.language, pref.subtitle_lang)
                )
              : undefined) ??
            (settings.preferred_subtitle_lang
              ? snap.subtitle_tracks.find((t) =>
                  matchesLanguage(t.language, settings.preferred_subtitle_lang)
                )
              : undefined);
          if (desiredSub && desiredSub.id !== snap.active_sub_id) {
            setSelectedAddonSubUrl("");
            await sendCommand({ type: "select_subtitle_track", track_id: desiredSub.id });
          }
        }
      })();
    }
  }, [
    hasDuration,
    sendCommand,
    settings.default_aspect_mode,
    settings.preferred_audio_lang,
    settings.preferred_subtitle_lang,
    settings.subtitle_style,
    targetResumeMs,
  ]);

  // Restore saved addon subtitle once addon subtitles finish fetching
  useEffect(() => {
    if (addonSubRestoredRef.current || !hasDuration) return;
    const pref = savedTrackPrefRef.current;
    if (pref?.subtitle_mode === "addon" && pref.addon_subtitle_url) {
      const matched = addonSubtitles.find((a) => a.sub.url === pref.addon_subtitle_url);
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
  }, [addonSubtitles, hasDuration, sendCommand]);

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
    if (unmountCleanupTimerRef.current !== null) {
      window.clearTimeout(unmountCleanupTimerRef.current);
      unmountCleanupTimerRef.current = null;
    }
    await persistProgress(snapshotRef.current, false);
    await sendTraktScrobble("stop", snapshotRef.current);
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
    try {
      const win = getCurrentWindow();
      if (await win.isFullscreen()) {
        await win.setFullscreen(false);
      }
    } catch {
      // Ignore outside Tauri
    }
    onClose();
  }, [onClose, persistProgress, sendTraktScrobble, targetP2pSessionId]);

  const handleTogglePause = useCallback(async () => {
    const next = await sendCommand({ type: "toggle_pause" });
    if (next) {
      if (next.paused) {
        void persistProgress(next, false);
        void sendTraktScrobble("pause", next);
      } else {
        void sendTraktScrobble("start", next);
      }
    }
  }, [persistProgress, sendCommand, sendTraktScrobble]);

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

  const activeSkipSegment = settings.skip_intro_enabled
    ? skipSegments.find(
        (seg) =>
          snapshot.position_sec >= seg.start_sec &&
          snapshot.position_sec < seg.end_sec &&
          !dismissedSkipKeys[skipKey(seg)]
      )
    : undefined;
  const activeSkipKey = activeSkipSegment ? skipKey(activeSkipSegment) : null;

  useEffect(() => {
    if (!activeSkipSegment || !settings.skip_intro_enabled) return;
    if (!settings.auto_skip_types.includes(activeSkipSegment.kind)) return;
    const key = skipKey(activeSkipSegment);
    if (autoSkippedKeysRef.current.has(key)) return;
    autoSkippedKeysRef.current.add(key);
    setDismissedSkipKeys((prev) => ({ ...prev, [key]: true }));
    void sendCommand({
      type: "seek_absolute",
      position_sec: activeSkipSegment.end_sec,
    });
    showToast(`Auto-skipped ${activeSkipSegment.kind.replace("_", " ")}`);
  }, [
    activeSkipSegment,
    sendCommand,
    settings.auto_skip_types,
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
    void sendCommand({
      type: "seek_absolute",
      position_sec: activeSkipSegment.end_sec,
    });
  }, [activeSkipSegment, sendCommand]);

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

  const togglePopover = useCallback(
    (which: ActivePopover) => {
      resetIdleTimer();
      setActivePopover((prev) => (prev === which ? null : which));
    },
    [resetIdleTimer]
  );

  const episodesQueue = targetEpisodesQueue ?? [];
  const currentEpisodeIndex = episodesQueue.findIndex(
    (ep) =>
      ep.videoId === targetVideoId ||
      (targetSeason != null &&
        targetEpisode != null &&
        ep.seasonNumber === targetSeason &&
        ep.episodeNumber === targetEpisode)
  );
  const nextEpisode =
    currentEpisodeIndex >= 0 && currentEpisodeIndex + 1 < episodesQueue.length
      ? episodesQueue[currentEpisodeIndex + 1]
      : null;

  const inOutroSegment = skipSegments.some(
    (seg) => seg.kind === "outro" && snapshot.position_sec >= seg.start_sec
  );
  const progressPctForNext = computeProgressPercent(snapshot);
  const shouldPromptNextEpisode =
    Boolean(onReplaceTarget) &&
    nextEpisode !== null &&
    hasDuration &&
    cancelledNextEpVideoId !== targetVideoId &&
    (snapshot.eof_reached || progressPctForNext >= 93 || inOutroSegment);

  const handlePlayNextEpisode = useCallback(async () => {
    if (!nextEpisode || !onReplaceTarget) return;
    if (autoPlayTriggeredForRef.current === targetVideoId) return;
    autoPlayTriggeredForRef.current = targetVideoId;
    setNextEpStarting(true);

    try {
      await persistProgress(snapshotRef.current, true);
      await sendTraktScrobble("stop", snapshotRef.current);

      const groups = await invoke<AddonStreamGroup[]>("streams_fetch", {
        mediaType: targetContentType,
        videoId: nextEpisode.videoId,
      });
      const chosen = pickBestNextEpisodeStream(
        groups,
        targetPreferredHint,
        settings.p2p_enabled
      );
      if (!chosen) {
        autoPlayTriggeredForRef.current = null;
        setNextEpStarting(false);
        setCancelledNextEpVideoId(targetVideoId);
        showToast("No playable streams found for next episode");
        return;
      }

      let nextUrl = "";
      let nextP2pSessionId: string | null = null;
      const isHttp = isHttpPlayableStream(chosen);
      if (isHttp) {
        nextUrl = chosen.url!.trim();
      } else {
        const magnetUri =
          chosen.url && chosen.url.toLowerCase().startsWith("magnet:")
            ? chosen.url
            : null;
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

      if (targetP2pSessionId) {
        await invoke("engine_stop_session", { sessionId: targetP2pSessionId }).catch(
          () => {}
        );
      }

      onReplaceTarget({
        ...target,
        url: nextUrl,
        subtitle: `S${nextEpisode.seasonNumber ?? 0}E${nextEpisode.episodeNumber ?? 0} · ${nextEpisode.title}`,
        videoId: nextEpisode.videoId,
        p2pSessionId: nextP2pSessionId,
        backdrop: nextEpisode.backdrop ?? target.backdrop ?? null,
        seasonNumber: nextEpisode.seasonNumber,
        episodeNumber: nextEpisode.episodeNumber,
        episodeTitle: nextEpisode.title,
        resumePositionMs: 0,
        episodesQueue: targetEpisodesQueue,
        preferredStreamHint: {
          preferP2p: !isHttp,
          resolution: chosen.score?.resolution ?? targetPreferredHint?.resolution ?? null,
        },
      });
    } catch (err) {
      autoPlayTriggeredForRef.current = null;
      setNextEpStarting(false);
      setCancelledNextEpVideoId(targetVideoId);
      showToast(typeof err === "string" ? err : "Failed to load next episode");
    }
  }, [
    nextEpisode,
    onReplaceTarget,
    persistProgress,
    sendTraktScrobble,
    settings.p2p_enabled,
    showToast,
    target,
    targetContentType,
    targetEpisodesQueue,
    targetP2pSessionId,
    targetPreferredHint,
    targetVideoId,
  ]);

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

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const el = event.target as HTMLElement | null;
      if (
        el &&
        (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT")
      ) {
        return;
      }
      if (event.code === "Escape") {
        event.preventDefault();
        if (activePopoverRef.current !== null) {
          setActivePopover(null);
        } else {
          void handleClose();
        }
      } else if (
        (event.key === "n" || event.key === "N") &&
        shouldPromptNextEpisode &&
        !nextEpStarting
      ) {
        event.preventDefault();
        void handlePlayNextEpisode();
      } else if (event.code === "Enter" && activeSkipSegment && !skipAutoHidden) {
        event.preventDefault();
        handleSkipSegment();
      } else if (event.code === "Space") {
        event.preventDefault();
        resetIdleTimer();
        void handleTogglePause();
      } else if (event.code === "ArrowLeft") {
        event.preventDefault();
        resetIdleTimer();
        void sendCommand({ type: "seek_relative", delta_sec: -10 });
      } else if (event.code === "ArrowRight") {
        event.preventDefault();
        resetIdleTimer();
        void sendCommand({ type: "seek_relative", delta_sec: 10 });
      } else if (event.key === "m" || event.key === "M") {
        event.preventDefault();
        resetIdleTimer();
        void sendCommand({ type: "toggle_mute" });
      } else if (event.key === "f" || event.key === "F") {
        event.preventDefault();
        resetIdleTimer();
        void handleToggleFullscreen();
      } else if (event.key === "a" || event.key === "A") {
        event.preventDefault();
        togglePopover("audio");
      } else if (event.key === "s" || event.key === "S") {
        event.preventDefault();
        togglePopover("subtitles");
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

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    activeSkipSegment,
    handleAdjustSubtitleDelay,
    handleClose,
    handlePlayNextEpisode,
    handleSkipSegment,
    handleToggleFullscreen,
    handleTogglePause,
    nextEpStarting,
    resetIdleTimer,
    sendCommand,
    shouldPromptNextEpisode,
    skipAutoHidden,
    togglePopover,
  ]);

  const effectivePosition = scrubSec ?? snapshot.position_sec;
  const maxDuration = snapshot.duration_sec > 0 ? snapshot.duration_sec : 1;
  const bufferedPct = Math.min(100, Math.max(0, (snapshot.buffered_sec / maxDuration) * 100));
  const playedPct = Math.min(100, Math.max(0, (effectivePosition / maxDuration) * 100));

  return (
    <div
      onMouseMove={resetIdleTimer}
      onMouseDown={resetIdleTimer}
      className={`fixed inset-0 z-50 flex h-screen w-screen flex-col justify-between overflow-hidden bg-transparent ${
        !hudVisible ? "cursor-none" : "cursor-default"
      }`}
    >
      {/* Top Vignette Bar */}
      <header
        className={`z-20 flex flex-wrap items-center gap-4 bg-gradient-to-b from-black/80 via-black/40 to-transparent px-6 py-5 transition-opacity duration-300 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <button
          type="button"
          onClick={() => void handleClose()}
          className="apple-glass flex items-center gap-1.5 rounded-full px-4 py-1.5 text-xs font-medium text-white transition hover:bg-white/20"
        >
          <span aria-hidden="true">←</span>
          <span>Back</span>
        </button>

        <div className="min-w-0 flex-1">
          <p className="truncate text-base font-semibold tracking-tight text-white drop-shadow">
            {target.title}
          </p>
          {target.subtitle && (
            <p className="truncate text-xs text-white/70">{target.subtitle}</p>
          )}
        </div>

        {p2pStats && (
          <div className="apple-glass rounded-full px-3.5 py-1.5 font-mono text-[11px] text-[#8CC8FF]">
            {p2pStats.peers} peers · {formatSpeed(p2pStats.download_speed_bps)} ·{" "}
            {Math.round(p2pStats.progress_percent)}%
          </div>
        )}

        {target.showTestBar && (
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

      {/* Center Click-to-Close Popover Area + Error Banner */}
      <div
        onClick={() => {
          if (activePopover !== null) setActivePopover(null);
        }}
        className="z-10 flex flex-1 flex-col items-center justify-center px-6"
      >
        {playerError && (
          <div
            role="alert"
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
              <button
                type="button"
                onClick={() => setPlayerError(null)}
                className="rounded-full bg-white/10 px-3 py-1 text-xs text-white/80 hover:bg-white/20"
              >
                Dismiss
              </button>
            </div>
          </div>
        )}
      </div>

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
            className="apple-pill-cta rounded-full px-5 py-2 text-xs font-semibold shadow-2xl"
          >
            {skipLabel(activeSkipSegment.kind)} →
          </button>
        </div>
      )}

      {/* Auto-Play Next Episode Countdown Pill */}
      {shouldPromptNextEpisode && nextEpisode && (
        <div
          className={`apple-glass fixed right-8 z-30 w-80 max-w-[90vw] rounded-2xl p-4 shadow-2xl transition-all duration-200 ${
            hudVisible ? "bottom-32" : "bottom-8"
          }`}
        >
          <p className="text-[10px] font-semibold uppercase tracking-wider text-white/55">
            {nextEpStarting
              ? "Starting Next Episode..."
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
              {nextEpStarting ? "Loading..." : "Play Now (N)"}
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
        <div className="fixed right-8 bottom-32 z-30 w-80 max-w-[90vw]">
          {activePopover === "audio" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <span className="text-xs font-semibold text-white">Audio Tracks (A)</span>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="text-xs text-white/50 hover:text-white"
                >
                  ✕
                </button>
              </div>
              <div className="max-h-60 space-y-1 overflow-y-auto">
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
                  className="text-xs text-white/50 hover:text-white"
                >
                  ✕
                </button>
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
              </div>
            </div>
          )}

          {activePopover === "speed" && (
            <div className="apple-glass rounded-2xl p-3 shadow-2xl">
              <div className="mb-2 flex items-center justify-between px-2">
                <span className="text-xs font-semibold text-white">Playback Speed</span>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="text-xs text-white/50 hover:text-white"
                >
                  ✕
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
                <span className="text-xs font-semibold text-white">Aspect Ratio</span>
                <button
                  type="button"
                  onClick={() => setActivePopover(null)}
                  className="text-xs text-white/50 hover:text-white"
                >
                  ✕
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
            <div className="relative flex flex-1 items-center">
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
              <input
                type="range"
                min={0}
                max={maxDuration}
                step={0.25}
                value={Math.min(effectivePosition, maxDuration)}
                onChange={(e) => setScrubSec(Number(e.target.value))}
                onMouseUp={(e) => {
                  const pos = Number((e.target as HTMLInputElement).value);
                  setScrubSec(null);
                  void sendCommand({ type: "seek_absolute", position_sec: pos });
                }}
                onKeyUp={(e) => {
                  const pos = Number((e.target as HTMLInputElement).value);
                  setScrubSec(null);
                  void sendCommand({ type: "seek_absolute", position_sec: pos });
                }}
                aria-label="Seek position"
                className="absolute inset-0 h-4 w-full cursor-pointer opacity-0"
              />
            </div>
            <span className="w-12 font-mono text-[11px] text-white/55">
              {formatTime(snapshot.duration_sec)}
            </span>
          </div>

          {/* Transport & Popover Pill Row */}
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => void handleTogglePause()}
                className="apple-pill-cta rounded-full px-4 py-1.5 text-xs font-semibold"
                title="Play / Pause (Space)"
              >
                {snapshot.paused ? "▶ Play" : "❚❚ Pause"}
              </button>

              <button
                type="button"
                onClick={() => void sendCommand({ type: "seek_relative", delta_sec: -10 })}
                className="rounded-full bg-white/[0.08] px-3 py-1.5 text-xs font-medium text-white/85 transition hover:bg-white/[0.16]"
                title="Seek -10s (ArrowLeft)"
              >
                -10s
              </button>

              <button
                type="button"
                onClick={() => void sendCommand({ type: "seek_relative", delta_sec: 10 })}
                className="rounded-full bg-white/[0.08] px-3 py-1.5 text-xs font-medium text-white/85 transition hover:bg-white/[0.16]"
                title="Seek +10s (ArrowRight)"
              >
                +10s
              </button>

              <div className="ml-1 flex items-center gap-2 rounded-full bg-white/[0.08] px-3 py-1">
                <button
                  type="button"
                  onClick={() => void sendCommand({ type: "toggle_mute" })}
                  className="text-xs font-medium text-white/85 hover:text-white"
                  title="Mute (M)"
                >
                  {snapshot.muted ? "Muted" : "Vol"}
                </button>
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
                  className="h-1 w-20 cursor-pointer accent-white"
                />
                <span className="w-8 text-right font-mono text-[10px] text-white/65">
                  {snapshot.muted ? "0%" : `${Math.round(snapshot.volume)}%`}
                </span>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                onClick={() => togglePopover("audio")}
                className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                  activePopover === "audio"
                    ? "bg-white text-[#08090C]"
                    : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                }`}
                title="Audio Tracks (A)"
              >
                Audio
              </button>

              <button
                type="button"
                onClick={() => togglePopover("subtitles")}
                className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                  activePopover === "subtitles"
                    ? "bg-white text-[#08090C]"
                    : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                }`}
                title="Subtitles & Delay (S)"
              >
                Subtitles
              </button>

              <button
                type="button"
                onClick={() => togglePopover("speed")}
                className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                  activePopover === "speed"
                    ? "bg-white text-[#08090C]"
                    : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                }`}
              >
                {snapshot.speed}x
              </button>

              <button
                type="button"
                onClick={() => togglePopover("aspect")}
                className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                  activePopover === "aspect"
                    ? "bg-white text-[#08090C]"
                    : "bg-white/[0.08] text-white/85 hover:bg-white/[0.16]"
                }`}
              >
                {formatAspectLabel(snapshot.aspect_mode)}
              </button>

              <button
                type="button"
                onClick={() => void handleToggleFullscreen()}
                className="rounded-full bg-white/[0.08] px-3.5 py-1.5 text-xs font-medium text-white/85 transition hover:bg-white/[0.16]"
                title="Toggle Fullscreen (F)"
              >
                {isFullscreen ? "Exit Fullscreen" : "Fullscreen"}
              </button>
            </div>
          </div>
        </div>
      </footer>
    </div>
  );
}

export default PlayerOverlay;
