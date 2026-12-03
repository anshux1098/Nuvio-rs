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
  AddonSubtitleGroup,
  PlayerLaunchTarget,
  PlayerSettings,
  SkipSegment,
  SkipSegmentKind,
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
const PROGRESS_SAVE_INTERVAL_MS = 15000;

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
  error: null,
};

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

function nextAspectMode(mode: AspectMode): AspectMode {
  switch (mode) {
    case "fit":
      return "zoom";
    case "zoom":
      return "stretch";
    case "stretch":
      return "fit";
  }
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
  onClose: () => void;
}

export function PlayerOverlay({
  target,
  settings,
  traktConnected,
  onClose,
}: PlayerOverlayProps) {
  const [streamUrl, setStreamUrl] = useState<string>(target.url || SAMPLE_HLS_URL);
  const [snapshot, setSnapshot] = useState<PlayerSnapshot>(INITIAL_SNAPSHOT);
  const [isFullscreen, setIsFullscreen] = useState<boolean>(false);
  const [hudVisible, setHudVisible] = useState<boolean>(true);
  const [playerError, setPlayerError] = useState<PlayerErrorPayload | null>(null);
  const [scrubSec, setScrubSec] = useState<number | null>(null);
  const [addonSubtitles, setAddonSubtitles] = useState<AddonSubOption[]>([]);
  const [selectedAddonSubUrl, setSelectedAddonSubUrl] = useState<string>("");
  const [p2pStats, setP2pStats] = useState<TorrentStats | null>(null);
  const [skipSegments, setSkipSegments] = useState<SkipSegment[]>([]);
  const [dismissedSkipKeys, setDismissedSkipKeys] = useState<Record<string, boolean>>({});
  const [skipAutoHidden, setSkipAutoHidden] = useState<boolean>(false);
  const [toastMessage, setToastMessage] = useState<string | null>(null);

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
      if (!traktConnected || !target.imdbId) return;
      try {
        await invoke("trakt_scrobble", {
          action,
          mediaType: target.contentType,
          imdbId: target.imdbId,
          season: target.seasonNumber,
          episode: target.episodeNumber,
          progress: computeProgressPercent(snap),
        });
      } catch {
        // Best-effort scrobble
      }
    },
    [
      target.contentType,
      target.episodeNumber,
      target.imdbId,
      target.seasonNumber,
      traktConnected,
    ]
  );

  const saveTrackPreference = useCallback(
    async (patch: Partial<TrackPreference>, snap: PlayerSnapshot, addonUrl: string) => {
      if (!target.contentId) return;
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
        content_id: target.contentId,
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
    [target.contentId]
  );

  const persistProgress = useCallback(
    async (snap: PlayerSnapshot, ended = false) => {
      if (!target.contentId || !activeUrlRef.current) return;
      const positionMs = Math.round(Math.max(0, snap.position_sec) * 1000);
      const durationMs = Math.round(Math.max(0, snap.duration_sec) * 1000);
      if (positionMs < 1000) return;

      const payload: UpsertWatchProgress = {
        content_id: target.contentId,
        content_type: target.contentType,
        video_id: target.videoId,
        title: target.title,
        poster: target.poster,
        season_number: target.seasonNumber,
        episode_number: target.episodeNumber,
        episode_title: target.episodeTitle,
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
    [target]
  );

  const resetIdleTimer = useCallback(() => {
    setHudVisible(true);
    if (idleTimerRef.current !== null) {
      window.clearTimeout(idleTimerRef.current);
    }
    idleTimerRef.current = window.setTimeout(() => {
      setHudVisible(false);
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

  // Initialize mpv, load target URL, listen to 250ms snapshots, and fetch addon subtitles
  useEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;
    resumeSoughtRef.current = false;
    initialPrefsAppliedRef.current = false;
    addonSubRestoredRef.current = false;
    savedTrackPrefRef.current = null;
    autoSkippedKeysRef.current = new Set();
    traktStartedRef.current = false;
    closedExplicitlyRef.current = false;

    if (target.contentId) {
      invoke<TrackPreference | null>("track_pref_get", { contentId: target.contentId })
        .then((pref) => {
          if (mounted) {
            savedTrackPrefRef.current = pref;
          }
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
        unlisten = fn;
      })
      .catch(() => {});

    (async () => {
      try {
        await invoke<PlayerInitStatus>("player_init", { config: null });
        if (!mounted) return;
        if (target.url) {
          await sendCommand({ type: "load_url", url: target.url });
        }
      } catch (err) {
        if (mounted) {
          setPlayerError(normalizeError(err));
        }
      }
    })();

    if (target.videoId) {
      invoke<AddonSubtitleGroup[]>("subtitles_fetch", {
        mediaType: target.contentType,
        videoId: target.videoId,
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

    if (target.imdbId && settings.skip_intro_enabled) {
      invoke<SkipSegment[]>("introdb_segments", {
        imdbId: target.imdbId,
        season: target.seasonNumber,
        episode: target.episodeNumber,
        isMovie: target.contentType.toLowerCase() === "movie",
      })
        .then((segs) => {
          if (mounted) setSkipSegments(segs);
        })
        .catch(() => {});
    } else {
      setSkipSegments([]);
    }

    return () => {
      mounted = false;
      unlisten?.();
      if (!closedExplicitlyRef.current) {
        void invoke("player_destroy").catch(() => {});
        if (target.p2pSessionId) {
          void invoke("engine_stop_session", { sessionId: target.p2pSessionId }).catch(() => {});
        }
      }
    };
  }, [sendCommand, settings.skip_intro_enabled, target]);

  // Poll P2P stats while playing a torrent session
  useEffect(() => {
    const sessionId = target.p2pSessionId;
    if (!sessionId) {
      setP2pStats(null);
      return;
    }

    let cancelled = false;
    const poll = () => {
      invoke<TorrentStats | null>("engine_session_stats", { sessionId })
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
  }, [target.p2pSessionId]);

  // Seek to saved resume position and apply profile style/track preferences once duration is known
  useEffect(() => {
    if (snapshot.duration_sec <= 0) return;

    if (!resumeSoughtRef.current && target.resumePositionMs > 1000) {
      resumeSoughtRef.current = true;
      void sendCommand({
        type: "seek_absolute",
        position_sec: target.resumePositionMs / 1000,
      });
    }

    if (!initialPrefsAppliedRef.current) {
      initialPrefsAppliedRef.current = true;
      const pref = savedTrackPrefRef.current;

      void (async () => {
        await sendCommand({ type: "apply_subtitle_style", style: settings.subtitle_style });
        await sendCommand({ type: "set_aspect_mode", mode: settings.default_aspect_mode });

        if (pref && Math.abs(pref.subtitle_delay_sec) > 0.001) {
          await sendCommand({
            type: "set_subtitle_delay",
            delay_sec: pref.subtitle_delay_sec,
          });
        }

        // Audio track selection: content preference (id -> lang) -> profile preferred language
        const desiredAudio =
          (pref?.audio_track_id != null
            ? snapshot.audio_tracks.find((t) => t.id === pref.audio_track_id)
            : undefined) ??
          (pref?.audio_lang
            ? snapshot.audio_tracks.find((t) => matchesLanguage(t.language, pref.audio_lang))
            : undefined) ??
          (settings.preferred_audio_lang
            ? snapshot.audio_tracks.find((t) =>
                matchesLanguage(t.language, settings.preferred_audio_lang)
              )
            : undefined);

        if (desiredAudio && desiredAudio.id !== snapshot.active_audio_id) {
          await sendCommand({ type: "select_audio_track", track_id: desiredAudio.id });
        }

        // Subtitle track selection
        if (pref?.subtitle_mode === "disabled") {
          setSelectedAddonSubUrl("");
          await sendCommand({ type: "select_subtitle_track", track_id: null });
        } else if (pref?.subtitle_mode !== "addon") {
          const desiredSub =
            (pref?.subtitle_track_id != null
              ? snapshot.subtitle_tracks.find((t) => t.id === pref.subtitle_track_id)
              : undefined) ??
            (pref?.subtitle_lang
              ? snapshot.subtitle_tracks.find((t) =>
                  matchesLanguage(t.language, pref.subtitle_lang)
                )
              : undefined) ??
            (settings.preferred_subtitle_lang
              ? snapshot.subtitle_tracks.find((t) =>
                  matchesLanguage(t.language, settings.preferred_subtitle_lang)
                )
              : undefined);
          if (desiredSub && desiredSub.id !== snapshot.active_sub_id) {
            setSelectedAddonSubUrl("");
            await sendCommand({ type: "select_subtitle_track", track_id: desiredSub.id });
          }
        }
      })();
    }
  }, [
    sendCommand,
    settings.default_aspect_mode,
    settings.preferred_audio_lang,
    settings.preferred_subtitle_lang,
    settings.subtitle_style,
    snapshot.active_audio_id,
    snapshot.active_sub_id,
    snapshot.audio_tracks,
    snapshot.duration_sec,
    snapshot.subtitle_tracks,
    target.resumePositionMs,
  ]);

  // Restore saved addon subtitle once addon subtitles finish fetching
  useEffect(() => {
    if (addonSubRestoredRef.current || snapshot.duration_sec <= 0) return;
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
  }, [addonSubtitles, sendCommand, snapshot.duration_sec]);

  // Send initial Trakt "start" scrobble once playback is active
  useEffect(() => {
    if (!traktStartedRef.current && snapshot.duration_sec > 0 && !snapshot.paused) {
      traktStartedRef.current = true;
      void sendTraktScrobble("start", snapshot);
    }
  }, [sendTraktScrobble, snapshot]);

  // Auto-save watch progress every 15s while playing
  useEffect(() => {
    if (snapshot.paused || snapshot.duration_sec <= 0) return;
    const timer = window.setInterval(() => {
      void persistProgress(snapshotRef.current, false);
    }, PROGRESS_SAVE_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [persistProgress, snapshot.duration_sec, snapshot.paused]);

  const handleClose = useCallback(async () => {
    closedExplicitlyRef.current = true;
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
    if (target.p2pSessionId) {
      try {
        await invoke("engine_stop_session", { sessionId: target.p2pSessionId });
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
  }, [onClose, persistProgress, sendTraktScrobble, target.p2pSessionId]);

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

  // Auto-skip segments configured in settings (once per segment)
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
        void handleClose();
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
    handleSkipSegment,
    handleToggleFullscreen,
    handleTogglePause,
    resetIdleTimer,
    sendCommand,
    skipAutoHidden,
  ]);

  const effectivePosition = scrubSec ?? snapshot.position_sec;
  const maxDuration = snapshot.duration_sec > 0 ? snapshot.duration_sec : 1;

  return (
    <div
      onMouseMove={resetIdleTimer}
      onMouseDown={resetIdleTimer}
      className={`fixed inset-0 z-50 flex h-screen w-screen flex-col justify-between overflow-hidden bg-transparent ${
        !hudVisible ? "cursor-none" : "cursor-default"
      }`}
    >
      {/* Top Bar */}
      <header
        className={`z-20 flex flex-wrap items-center gap-3 bg-gradient-to-b from-black/85 via-black/55 to-transparent px-5 py-4 transition-opacity duration-300 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <button
          type="button"
          onClick={() => void handleClose()}
          className="rounded-lg border border-white/20 bg-black/50 px-3 py-1.5 text-xs font-medium text-white hover:bg-white/20"
        >
          ← Back
        </button>

        <div className="min-w-0 flex-1">
          <p className="truncate text-sm font-semibold text-white">{target.title}</p>
          {target.subtitle && (
            <p className="truncate text-xs text-neutral-300">{target.subtitle}</p>
          )}
        </div>

        {p2pStats && (
          <div className="rounded-lg border border-sky-400/30 bg-black/60 px-3 py-1.5 font-mono text-[11px] text-sky-200">
            {p2pStats.peers} peers · {formatSpeed(p2pStats.download_speed_bps)} ·{" "}
            {Math.round(p2pStats.progress_percent)}%
          </div>
        )}

        {target.showTestBar && (
          <div className="flex flex-wrap items-center gap-2">
            <input
              type="text"
              value={streamUrl}
              onChange={(e) => setStreamUrl(e.target.value)}
              placeholder="Local file path or HTTP/HLS URL..."
              className="w-72 rounded-md border border-white/15 bg-black/60 px-3 py-1.5 text-xs text-neutral-100 placeholder-neutral-500 outline-none focus:border-sky-400"
            />
            <button
              type="button"
              onClick={() => {
                setStreamUrl(SAMPLE_HLS_URL);
                void sendCommand({ type: "load_url", url: SAMPLE_HLS_URL });
              }}
              className="rounded-md border border-white/15 bg-white/10 px-3 py-1.5 text-xs font-medium text-neutral-100 hover:bg-white/20"
            >
              Load Sample Stream
            </button>
            <button
              type="button"
              onClick={() => {
                const u = streamUrl.trim();
                if (u) void sendCommand({ type: "load_url", url: u });
              }}
              className="rounded-md bg-sky-500 px-3 py-1.5 text-xs font-semibold text-neutral-950 hover:bg-sky-400"
            >
              Play
            </button>
          </div>
        )}
      </header>

      {/* Center Error Banner */}
      <div className="pointer-events-none z-10 flex flex-1 flex-col items-center justify-center px-6">
        {playerError && (
          <div
            role="alert"
            className="pointer-events-auto max-w-2xl rounded-lg border border-red-500/40 bg-neutral-950/90 p-4 text-sm text-red-100 shadow-2xl backdrop-blur-md"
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
                  <div className="mt-2 text-xs text-neutral-300">
                    <span className="font-medium text-neutral-200">Runtime DLL paths: </span>
                    <span className="font-mono">
                      {playerError.dll_search_paths.join(" | ")}
                    </span>
                  </div>
                )}
              </div>
              <button
                type="button"
                onClick={() => setPlayerError(null)}
                className="rounded border border-white/15 px-2 py-0.5 text-xs text-neutral-300 hover:bg-white/10"
              >
                Dismiss
              </button>
            </div>
          </div>
        )}
      </div>

      {/* Compact Toast Notice (Subtitle Delay / Auto-Skip) */}
      {toastMessage && (
        <div className="pointer-events-none fixed top-20 left-1/2 z-30 -translate-x-1/2 rounded-full border border-white/20 bg-black/80 px-4 py-1.5 text-xs font-medium text-white shadow-lg backdrop-blur-md">
          {toastMessage}
        </div>
      )}

      {/* P2P Buffering Pill when HUD is hidden and duration is still resolving */}
      {!hudVisible && p2pStats && snapshot.duration_sec <= 0 && (
        <div className="pointer-events-none fixed top-5 right-5 z-20 rounded-lg border border-sky-400/30 bg-black/75 px-3 py-1.5 font-mono text-xs text-sky-200 backdrop-blur-sm">
          Buffering P2P: {p2pStats.peers} peers · {formatSpeed(p2pStats.download_speed_bps)}
        </div>
      )}

      {/* IntroDB #skipPrompt Button */}
      {activeSkipSegment && !skipAutoHidden && (
        <div
          className={`fixed right-6 z-30 transition-all duration-200 ${
            hudVisible ? "bottom-28" : "bottom-8"
          }`}
        >
          <button
            id="skipPrompt"
            type="button"
            onClick={handleSkipSegment}
            className="rounded-xl border border-white/25 bg-black/80 px-4 py-2 text-xs font-semibold text-white shadow-xl backdrop-blur-md transition hover:border-sky-400 hover:bg-sky-500 hover:text-neutral-950"
          >
            {skipLabel(activeSkipSegment.kind)} →
          </button>
        </div>
      )}

      {/* Bottom Transparent HUD Controls */}
      <footer
        className={`z-20 bg-gradient-to-t from-black/90 via-black/65 to-transparent px-5 pt-6 pb-4 transition-opacity duration-300 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        {/* Scrubber */}
        <div className="mb-3 flex items-center gap-3">
          <span className="w-14 text-right font-mono text-xs text-neutral-300">
            {formatTime(effectivePosition)}
          </span>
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
            className="h-1.5 flex-1 cursor-pointer accent-sky-400"
          />
          <span className="w-14 font-mono text-xs text-neutral-400">
            {formatTime(snapshot.duration_sec)}
          </span>
        </div>

        {/* Control Row */}
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void handleTogglePause()}
              className="rounded-md bg-white/15 px-3 py-1.5 text-xs font-semibold text-white hover:bg-white/25"
              title="Play / Pause (Space)"
            >
              {snapshot.paused ? "Play" : "Pause"}
            </button>

            <button
              type="button"
              onClick={() => void sendCommand({ type: "seek_relative", delta_sec: -10 })}
              className="rounded-md border border-white/15 bg-white/5 px-2.5 py-1.5 text-xs text-neutral-200 hover:bg-white/15"
              title="Seek -10s (ArrowLeft)"
            >
              -10s
            </button>

            <button
              type="button"
              onClick={() => void sendCommand({ type: "seek_relative", delta_sec: 10 })}
              className="rounded-md border border-white/15 bg-white/5 px-2.5 py-1.5 text-xs text-neutral-200 hover:bg-white/15"
              title="Seek +10s (ArrowRight)"
            >
              +10s
            </button>

            {/* Volume 0-200% + Mute */}
            <div className="ml-2 flex items-center gap-2 rounded-md border border-white/10 bg-black/40 px-2.5 py-1">
              <button
                type="button"
                onClick={() => void sendCommand({ type: "toggle_mute" })}
                className="text-xs font-medium text-neutral-200 hover:text-white"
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
                className="h-1 w-24 cursor-pointer accent-sky-400"
              />
              <span className="w-9 text-right font-mono text-[11px] text-neutral-300">
                {snapshot.muted ? "0%" : `${Math.round(snapshot.volume)}%`}
              </span>
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {/* Audio Track Selector */}
            <label className="flex items-center gap-1.5 text-xs text-neutral-300">
              <span>Audio</span>
              <select
                value={snapshot.active_audio_id ?? ""}
                onChange={(e) => {
                  const val = e.target.value;
                  const trackId = val === "" ? null : Number(val);
                  void sendCommand({
                    type: "select_audio_track",
                    track_id: trackId,
                  }).then((next) => {
                    if (next) {
                      const matched = next.audio_tracks.find((t) => t.id === trackId);
                      void saveTrackPreference(
                        {
                          audio_track_id: trackId,
                          audio_lang: matched?.language ?? null,
                        },
                        next,
                        selectedAddonSubUrl
                      );
                    }
                  });
                }}
                className="rounded border border-white/15 bg-neutral-900/90 px-2 py-1 text-xs text-neutral-100 outline-none"
              >
                <option value="">Off</option>
                {snapshot.audio_tracks.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.title ?? t.language ?? `Audio #${t.id}`}
                  </option>
                ))}
              </select>
            </label>

            {/* Subtitle Track + Addon Subtitles Selector */}
            <label className="flex items-center gap-1.5 text-xs text-neutral-300">
              <span>Subs</span>
              <select
                value={
                  selectedAddonSubUrl
                    ? `addon:${selectedAddonSubUrl}`
                    : snapshot.active_sub_id != null
                      ? `track:${snapshot.active_sub_id}`
                      : ""
                }
                onChange={(e) => {
                  const val = e.target.value;
                  if (val === "") {
                    setSelectedAddonSubUrl("");
                    void sendCommand({ type: "select_subtitle_track", track_id: null }).then(
                      (next) => {
                        if (next) {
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
                  } else if (val.startsWith("track:")) {
                    const trackId = Number(val.slice("track:".length));
                    setSelectedAddonSubUrl("");
                    void sendCommand({
                      type: "select_subtitle_track",
                      track_id: trackId,
                    }).then((next) => {
                      if (next) {
                        const matched = next.subtitle_tracks.find((t) => t.id === trackId);
                        void saveTrackPreference(
                          {
                            subtitle_mode: "internal",
                            subtitle_track_id: trackId,
                            subtitle_lang: matched?.language ?? null,
                            addon_subtitle_url: null,
                          },
                          next,
                          ""
                        );
                      }
                    });
                  } else if (val.startsWith("addon:")) {
                    const url = val.slice("addon:".length);
                    const matched = addonSubtitles.find((a) => a.sub.url === url);
                    setSelectedAddonSubUrl(url);
                    if (matched) {
                      void sendCommand({
                        type: "add_external_subtitle",
                        url: matched.sub.url,
                        title: matched.sub.label ?? matched.addonName,
                        language: matched.sub.lang,
                      }).then((next) => {
                        if (next) {
                          void saveTrackPreference(
                            {
                              subtitle_mode: "addon",
                              subtitle_track_id: null,
                              subtitle_lang: matched.sub.lang,
                              addon_subtitle_url: matched.sub.url,
                            },
                            next,
                            matched.sub.url
                          );
                        }
                      });
                    }
                  }
                }}
                className="max-w-[200px] rounded border border-white/15 bg-neutral-900/90 px-2 py-1 text-xs text-neutral-100 outline-none"
              >
                <option value="">Off</option>
                {snapshot.subtitle_tracks.map((t) => (
                  <option key={`track-${t.id}`} value={`track:${t.id}`}>
                    {t.title ?? t.language ?? `Track #${t.id}`}
                  </option>
                ))}
                {addonSubtitles.length > 0 && (
                  <optgroup label="Addon Subtitles">
                    {addonSubtitles.map((entry, idx) => (
                      <option key={`addon-${idx}`} value={`addon:${entry.sub.url}`}>
                        [{entry.sub.lang}] {entry.sub.label ?? entry.addonName}
                      </option>
                    ))}
                  </optgroup>
                )}
              </select>
            </label>

            {/* Subtitle Delay Controls (G / H) */}
            <div
              className="flex items-center gap-1 rounded border border-white/15 bg-white/5 px-1.5 py-1 text-[11px] text-neutral-200"
              title="Subtitle delay (G: -0.1s, H: +0.1s)"
            >
              <button
                type="button"
                onClick={() => void handleAdjustSubtitleDelay(-0.1)}
                className="rounded px-1 hover:bg-white/15"
              >
                -0.1s
              </button>
              <span className="font-mono text-neutral-300">
                {snapshot.subtitle_delay_sec >= 0 ? "+" : ""}
                {snapshot.subtitle_delay_sec.toFixed(1)}s
              </span>
              <button
                type="button"
                onClick={() => void handleAdjustSubtitleDelay(0.1)}
                className="rounded px-1 hover:bg-white/15"
              >
                +0.1s
              </button>
            </div>

            {/* Aspect Ratio Cycle */}
            <button
              type="button"
              onClick={() =>
                void sendCommand({
                  type: "set_aspect_mode",
                  mode: nextAspectMode(snapshot.aspect_mode),
                })
              }
              className="rounded-md border border-white/15 bg-white/10 px-2.5 py-1.5 text-xs font-medium text-neutral-100 hover:bg-white/20"
            >
              Aspect: {formatAspectLabel(snapshot.aspect_mode)}
            </button>

            {/* Fullscreen Toggle */}
            <button
              type="button"
              onClick={() => void handleToggleFullscreen()}
              className="rounded-md border border-white/15 bg-white/10 px-2.5 py-1.5 text-xs font-medium text-neutral-100 hover:bg-white/20"
              title="Toggle Fullscreen (F)"
            >
              {isFullscreen ? "Exit Fullscreen" : "Fullscreen"}
            </button>
          </div>
        </div>
      </footer>
    </div>
  );
}
