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
} from "./types/player";

const SAMPLE_HLS_URL = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";
const HUD_IDLE_HIDE_MS = 3500;

const INITIAL_SNAPSHOT: PlayerSnapshot = {
  position_sec: 0,
  duration_sec: 0,
  buffered_sec: 0,
  paused: true,
  volume: 100,
  muted: false,
  speed: 1,
  aspect_mode: "fit",
  audio_tracks: [],
  subtitle_tracks: [],
  active_audio_id: null,
  active_sub_id: null,
  error: null,
};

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

export function App() {
  const [streamUrl, setStreamUrl] = useState<string>(SAMPLE_HLS_URL);
  const [snapshot, setSnapshot] = useState<PlayerSnapshot>(INITIAL_SNAPSHOT);
  const [videoActive, setVideoActive] = useState<boolean>(false);
  const [isFullscreen, setIsFullscreen] = useState<boolean>(false);
  const [hudVisible, setHudVisible] = useState<boolean>(true);
  const [playerError, setPlayerError] = useState<PlayerErrorPayload | null>(null);
  const [scrubSec, setScrubSec] = useState<number | null>(null);
  const idleTimerRef = useRef<number | null>(null);

  const resetIdleTimer = useCallback(() => {
    setHudVisible(true);
    if (idleTimerRef.current !== null) {
      window.clearTimeout(idleTimerRef.current);
    }
    if (videoActive) {
      idleTimerRef.current = window.setTimeout(() => {
        setHudVisible(false);
      }, HUD_IDLE_HIDE_MS);
    }
  }, [videoActive]);

  useEffect(() => {
    resetIdleTimer();
    return () => {
      if (idleTimerRef.current !== null) {
        window.clearTimeout(idleTimerRef.current);
      }
    };
  }, [resetIdleTimer]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;

    listen<PlayerSnapshot>("player://snapshot", (event) => {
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

    invoke<PlayerInitStatus>("player_init", { config: null })
      .then((res) => {
        setSnapshot(res.snapshot);
        setPlayerError(null);
      })
      .catch((err) => {
        setPlayerError(normalizeError(err));
      });

    return () => {
      unlisten?.();
    };
  }, []);

  const sendCommand = useCallback(async (command: PlayerCommand) => {
    try {
      const next = await invoke<PlayerSnapshot>("player_command", { command });
      setSnapshot(next);
      setPlayerError(null);
      if (command.type === "load_url") {
        setVideoActive(true);
      } else if (command.type === "stop") {
        setVideoActive(false);
        setHudVisible(true);
      }
    } catch (err) {
      setPlayerError(normalizeError(err));
    }
  }, []);

  const handleLoadAndPlay = useCallback(
    async (targetUrl?: string) => {
      const urlToLoad = (targetUrl ?? streamUrl).trim();
      if (!urlToLoad) return;
      await sendCommand({ type: "load_url", url: urlToLoad });
    },
    [sendCommand, streamUrl]
  );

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

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT")
      ) {
        return;
      }

      if (event.code === "Space") {
        event.preventDefault();
        resetIdleTimer();
        void sendCommand({ type: "toggle_pause" });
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
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [handleToggleFullscreen, resetIdleTimer, sendCommand]);

  const effectivePosition = scrubSec ?? snapshot.position_sec;
  const maxDuration = snapshot.duration_sec > 0 ? snapshot.duration_sec : 1;

  return (
    <div
      onMouseMove={resetIdleTimer}
      onMouseDown={resetIdleTimer}
      className={`relative flex h-screen w-screen flex-col justify-between overflow-hidden transition-colors duration-200 ${
        videoActive ? "bg-transparent" : "bg-neutral-950"
      } ${videoActive && !hudVisible ? "cursor-none" : "cursor-default"}`}
    >
      {/* Top Bar */}
      <header
        className={`z-20 flex flex-wrap items-center gap-2 bg-gradient-to-b from-black/85 via-black/55 to-transparent px-4 py-3 transition-opacity duration-300 ${
          hudVisible || !videoActive ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        <span className="mr-2 text-sm font-semibold tracking-wide text-white">
          nuvio-rs <span className="text-xs font-normal text-neutral-400">Phase 1 Spike</span>
        </span>

        <input
          type="text"
          value={streamUrl}
          onChange={(e) => setStreamUrl(e.target.value)}
          placeholder="Enter local file path or HTTP/HLS URL..."
          className="min-w-[260px] flex-1 rounded-md border border-white/15 bg-black/60 px-3 py-1.5 text-sm text-neutral-100 placeholder-neutral-500 outline-none focus:border-sky-400"
        />

        <button
          type="button"
          onClick={() => {
            setStreamUrl(SAMPLE_HLS_URL);
            void handleLoadAndPlay(SAMPLE_HLS_URL);
          }}
          className="rounded-md border border-white/15 bg-white/10 px-3 py-1.5 text-xs font-medium text-neutral-100 hover:bg-white/20"
        >
          Load Sample Stream
        </button>

        <button
          type="button"
          onClick={() => void handleLoadAndPlay()}
          className="rounded-md bg-sky-500 px-3.5 py-1.5 text-xs font-semibold text-neutral-950 hover:bg-sky-400"
        >
          Play
        </button>

        <button
          type="button"
          onClick={() => void sendCommand({ type: "stop" })}
          disabled={!videoActive}
          className="rounded-md border border-white/15 bg-white/10 px-3 py-1.5 text-xs font-medium text-neutral-100 hover:bg-white/20 disabled:opacity-40"
        >
          Stop
        </button>
      </header>

      {/* Center Status / Error Banner */}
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

        {!videoActive && !playerError && (
          <p className="rounded-md bg-black/40 px-4 py-2 text-xs text-neutral-400">
            Load a local file or HTTP/HLS URL to start transparent libmpv playback.
          </p>
        )}
      </div>

      {/* Bottom Transparent HUD Controls */}
      <footer
        className={`z-20 bg-gradient-to-t from-black/90 via-black/65 to-transparent px-4 pt-6 pb-4 transition-opacity duration-300 ${
          hudVisible || !videoActive ? "opacity-100" : "pointer-events-none opacity-0"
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
              const target = Number((e.target as HTMLInputElement).value);
              setScrubSec(null);
              void sendCommand({ type: "seek_absolute", position_sec: target });
            }}
            onKeyUp={(e) => {
              const target = Number((e.target as HTMLInputElement).value);
              setScrubSec(null);
              void sendCommand({ type: "seek_absolute", position_sec: target });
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
              onClick={() => void sendCommand({ type: "toggle_pause" })}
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
                  void sendCommand({
                    type: "select_audio_track",
                    track_id: val === "" ? null : Number(val),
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

            {/* Subtitle Track Selector */}
            <label className="flex items-center gap-1.5 text-xs text-neutral-300">
              <span>Subs</span>
              <select
                value={snapshot.active_sub_id ?? ""}
                onChange={(e) => {
                  const val = e.target.value;
                  void sendCommand({
                    type: "select_subtitle_track",
                    track_id: val === "" ? null : Number(val),
                  });
                }}
                className="rounded border border-white/15 bg-neutral-900/90 px-2 py-1 text-xs text-neutral-100 outline-none"
              >
                <option value="">Off</option>
                {snapshot.subtitle_tracks.map((t) => (
                  <option key={t.id} value={t.id}>
                    {t.title ?? t.language ?? `Sub #${t.id}`}
                  </option>
                ))}
              </select>
            </label>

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

export default App;
