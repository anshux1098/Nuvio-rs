import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AssOverrideMode, AspectMode, SubtitleStyle } from "../types/player";
import { DEFAULT_SUBTITLE_STYLE } from "../types/player";
import type {
  PlayerSettings,
  TraktDeviceCode,
  TraktDevicePollResponse,
  TraktStatusResponse,
} from "../types/stremio";

interface SettingsViewProps {
  initialSettings: PlayerSettings;
  onSettingsChanged: (next: PlayerSettings) => void;
  onTraktChanged: () => void;
}

const AUTO_SKIP_OPTIONS: { value: string; label: string; desc: string }[] = [
  { value: "intro", label: "Intro", desc: "Opening credits / theme song" },
  { value: "recap", label: "Recap", desc: "Previously-on episode summaries" },
  { value: "outro", label: "Outro", desc: "End credits" },
];

/** Converts `#AARRGGBB` or `#RRGGBB` to CSS `rgba(...)` for the live subtitle preview. */
function argbHexToCss(hex: string, fallback: string): string {
  const clean = hex.trim();
  if (!clean.startsWith("#")) return fallback;
  const body = clean.slice(1);
  if (body.length === 6) {
    return `#${body}`;
  }
  if (body.length === 8) {
    const a = parseInt(body.slice(0, 2), 16) / 255;
    const r = parseInt(body.slice(2, 4), 16);
    const g = parseInt(body.slice(4, 6), 16);
    const b = parseInt(body.slice(6, 8), 16);
    if ([a, r, g, b].every((n) => Number.isFinite(n))) {
      return `rgba(${r}, ${g}, ${b}, ${a.toFixed(2)})`;
    }
  }
  return fallback;
}

/** Extracts `#RRGGBB` from `#AARRGGBB` or `#RRGGBB` for HTML color inputs. */
function toRgbColorPicker(hex: string): string {
  const clean = hex.trim();
  if (clean.startsWith("#")) {
    if (clean.length === 7) return clean;
    if (clean.length === 9) return `#${clean.slice(3)}`;
  }
  return "#ffffff";
}

/** Preserves existing alpha prefix when picking a new RGB hex color. */
function mergeAlphaWithRgb(existingArgb: string, rgbHex: string): string {
  const cleanRgb = rgbHex.replace(/^#/, "");
  const cleanExisting = existingArgb.trim();
  if (cleanExisting.startsWith("#") && cleanExisting.length === 9) {
    const alpha = cleanExisting.slice(1, 3);
    return `#${alpha}${cleanRgb}`.toUpperCase();
  }
  return `#FF${cleanRgb}`.toUpperCase();
}

export function SettingsView({
  initialSettings,
  onSettingsChanged,
  onTraktChanged,
}: SettingsViewProps) {
  const [draft, setDraft] = useState<PlayerSettings>(initialSettings);
  const [saving, setSaving] = useState(false);
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  // Trakt state
  const [traktStatus, setTraktStatus] = useState<TraktStatusResponse | null>(null);
  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [deviceCode, setDeviceCode] = useState<TraktDeviceCode | null>(null);
  const [traktPollingMsg, setTraktPollingMsg] = useState<string | null>(null);
  const [traktError, setTraktError] = useState<string | null>(null);
  const [traktBusy, setTraktBusy] = useState(false);
  const pollTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setDraft(initialSettings);
  }, [initialSettings]);

  const loadTraktStatus = async () => {
    try {
      const status = await invoke<TraktStatusResponse>("trakt_status");
      setTraktStatus(status);
      if (status.client_id && !clientId) {
        setClientId(status.client_id);
      }
    } catch (err) {
      setTraktError(typeof err === "string" ? err : "Failed to load Trakt status");
    }
  };

  useEffect(() => {
    void loadTraktStatus();
    return () => {
      if (pollTimerRef.current !== null) {
        window.clearTimeout(pollTimerRef.current);
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Poll Trakt device token endpoint while a device code is active
  useEffect(() => {
    if (!deviceCode) return;
    let cancelled = false;
    let currentIntervalMs = Math.max(2, deviceCode.interval || 5) * 1000;

    const scheduleNext = (delayMs: number) => {
      if (cancelled) return;
      pollTimerRef.current = window.setTimeout(() => {
        void runPoll();
      }, delayMs);
    };

    const runPoll = async () => {
      if (cancelled) return;
      try {
        const res = await invoke<TraktDevicePollResponse>("trakt_device_poll", {
          deviceCode: deviceCode.device_code,
        });
        if (cancelled) return;

        if (res.status === "authorized") {
          setDeviceCode(null);
          setTraktPollingMsg("Trakt account connected.");
          setTraktError(null);
          await loadTraktStatus();
          onTraktChanged();
          return;
        }
        if (res.status === "expired") {
          setDeviceCode(null);
          setTraktPollingMsg(null);
          setTraktError("Device code expired. Click Connect Trakt to start again.");
          return;
        }
        if (res.status === "denied") {
          setDeviceCode(null);
          setTraktPollingMsg(null);
          setTraktError("Authorization was denied in Trakt.");
          return;
        }
        if (res.status === "slow_down") {
          currentIntervalMs += 5000;
          setTraktPollingMsg(
            `Waiting for Trakt authorization (slowing poll to ${Math.round(currentIntervalMs / 1000)}s)...`
          );
          scheduleNext(currentIntervalMs);
          return;
        }

        setTraktPollingMsg("Waiting for authorization in browser...");
        scheduleNext(currentIntervalMs);
      } catch (err) {
        if (!cancelled) {
          setTraktError(typeof err === "string" ? err : "Trakt polling failed");
          setDeviceCode(null);
          setTraktPollingMsg(null);
        }
      }
    };

    setTraktPollingMsg("Waiting for authorization in browser...");
    scheduleNext(currentIntervalMs);

    return () => {
      cancelled = true;
      if (pollTimerRef.current !== null) {
        window.clearTimeout(pollTimerRef.current);
        pollTimerRef.current = null;
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [deviceCode]);

  const updateStyle = (patch: Partial<SubtitleStyle>) => {
    setDraft((prev) => ({
      ...prev,
      subtitle_style: { ...prev.subtitle_style, ...patch },
    }));
    setSaveMessage(null);
  };

  const toggleAutoSkip = (kind: string) => {
    setDraft((prev) => {
      const exists = prev.auto_skip_types.includes(kind);
      const auto_skip_types = exists
        ? prev.auto_skip_types.filter((t) => t !== kind)
        : [...prev.auto_skip_types, kind];
      return { ...prev, auto_skip_types };
    });
    setSaveMessage(null);
  };

  const handleSave = async () => {
    setSaving(true);
    setSaveError(null);
    setSaveMessage(null);
    try {
      const saved = await invoke<PlayerSettings>("settings_save", {
        settings: {
          ...draft,
          preferred_audio_lang: draft.preferred_audio_lang?.trim() || null,
          preferred_subtitle_lang: draft.preferred_subtitle_lang?.trim() || null,
        },
      });
      setDraft(saved);
      onSettingsChanged(saved);
      setSaveMessage("Settings saved for active profile.");
    } catch (err) {
      setSaveError(typeof err === "string" ? err : "Failed to save settings");
    } finally {
      setSaving(false);
    }
  };

  const handleResetSubtitleDefaults = () => {
    updateStyle({ ...DEFAULT_SUBTITLE_STYLE });
  };

  const handleStartTrakt = async () => {
    setTraktBusy(true);
    setTraktError(null);
    setTraktPollingMsg(null);
    try {
      const code = await invoke<TraktDeviceCode>("trakt_device_start", {
        clientId: clientId.trim() || null,
        clientSecret: clientSecret.trim() || null,
      });
      setDeviceCode(code);
    } catch (err) {
      setTraktError(typeof err === "string" ? err : "Failed to start Trakt device auth");
    } finally {
      setTraktBusy(false);
    }
  };

  const handleDisconnectTrakt = async () => {
    setTraktBusy(true);
    setTraktError(null);
    setDeviceCode(null);
    setTraktPollingMsg(null);
    try {
      await invoke("trakt_disconnect");
      setClientSecret("");
      await loadTraktStatus();
      onTraktChanged();
    } catch (err) {
      setTraktError(typeof err === "string" ? err : "Failed to disconnect Trakt");
    } finally {
      setTraktBusy(false);
    }
  };

  const previewStyle = useMemo(() => {
    const s = draft.subtitle_style;
    const outlinePx = Math.max(0, Math.min(8, s.outline_width));
    const outlineCss = argbHexToCss(s.outline_color, "#000000");
    const shadow =
      outlinePx > 0
        ? `0 0 ${outlinePx * 1.5}px ${outlineCss}, 0 1px ${outlinePx + 1}px ${outlineCss}`
        : "none";
    return {
      fontSize: `${Math.max(12, Math.min(36, s.font_size))}px`,
      fontWeight: s.bold ? 700 : 500,
      color: argbHexToCss(s.text_color, "#ffffff"),
      backgroundColor: argbHexToCss(s.background_color, "transparent"),
      textShadow: shadow,
      bottom: `${Math.max(4, Math.min(80, s.bottom_offset))}%`,
    };
  }, [draft.subtitle_style]);

  return (
    <div className="mx-auto max-w-4xl space-y-6 pb-12">
      <div className="flex flex-wrap items-center justify-between gap-4 border-b border-white/10 pb-4">
        <div>
          <h1 className="text-2xl font-bold text-white">Settings</h1>
          <p className="text-xs text-neutral-400">
            Per-profile playback preferences, subtitle styling, skip rules, P2P streaming, and Trakt sync.
          </p>
        </div>
        <div className="flex items-center gap-3">
          {saveMessage && (
            <span className="text-xs font-medium text-emerald-400">{saveMessage}</span>
          )}
          {saveError && (
            <span className="text-xs font-medium text-red-400">{saveError}</span>
          )}
          <button
            type="button"
            disabled={saving}
            onClick={() => void handleSave()}
            className="rounded-xl bg-sky-500 px-4 py-2 text-xs font-semibold text-neutral-950 transition hover:bg-sky-400 disabled:opacity-50"
          >
            {saving ? "Saving..." : "Save Settings"}
          </button>
        </div>
      </div>

      {/* Section 1: Playback & Subtitles */}
      <section className="space-y-5 rounded-2xl border border-white/10 bg-[#121620] p-6">
        <div className="flex items-center justify-between">
          <div>
            <h2 className="text-base font-semibold text-white">Playback & Subtitles</h2>
            <p className="text-xs text-neutral-400">
              Applied automatically when playback starts. Press G / H in the player to adjust delay.
            </p>
          </div>
          <button
            type="button"
            onClick={handleResetSubtitleDefaults}
            className="rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-xs text-neutral-300 hover:bg-white/10"
          >
            Reset Style
          </button>
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Default Aspect Mode</span>
            <select
              value={draft.default_aspect_mode}
              onChange={(e) => {
                setDraft((prev) => ({
                  ...prev,
                  default_aspect_mode: e.target.value as AspectMode,
                }));
                setSaveMessage(null);
              }}
              className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-3 py-2 text-xs text-white outline-none focus:border-sky-400"
            >
              <option value="fit">Fit (Letterbox)</option>
              <option value="zoom">Zoom (Crop)</option>
              <option value="stretch">Stretch (Fill)</option>
            </select>
          </label>

          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Preferred Audio Language</span>
            <input
              type="text"
              value={draft.preferred_audio_lang ?? ""}
              onChange={(e) => {
                setDraft((prev) => ({ ...prev, preferred_audio_lang: e.target.value || null }));
                setSaveMessage(null);
              }}
              placeholder="e.g. eng, jpn"
              className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-3 py-2 text-xs text-white placeholder-neutral-500 outline-none focus:border-sky-400"
            />
          </label>

          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Preferred Subtitle Language</span>
            <input
              type="text"
              value={draft.preferred_subtitle_lang ?? ""}
              onChange={(e) => {
                setDraft((prev) => ({
                  ...prev,
                  preferred_subtitle_lang: e.target.value || null,
                }));
                setSaveMessage(null);
              }}
              placeholder="e.g. eng, spa"
              className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-3 py-2 text-xs text-white placeholder-neutral-500 outline-none focus:border-sky-400"
            />
          </label>
        </div>

        <div className="grid grid-cols-1 gap-4 border-t border-white/10 pt-4 md:grid-cols-2">
          <label className="space-y-1.5 text-xs">
            <div className="flex justify-between text-neutral-300">
              <span>Font Size</span>
              <span className="font-mono text-neutral-400">{draft.subtitle_style.font_size}</span>
            </div>
            <input
              type="range"
              min={6}
              max={40}
              step={1}
              value={draft.subtitle_style.font_size}
              onChange={(e) => updateStyle({ font_size: Number(e.target.value) })}
              className="w-full accent-sky-400"
            />
          </label>

          <label className="space-y-1.5 text-xs">
            <div className="flex justify-between text-neutral-300">
              <span>Bottom Offset</span>
              <span className="font-mono text-neutral-400">
                {draft.subtitle_style.bottom_offset}%
              </span>
            </div>
            <input
              type="range"
              min={0}
              max={100}
              step={1}
              value={draft.subtitle_style.bottom_offset}
              onChange={(e) => updateStyle({ bottom_offset: Number(e.target.value) })}
              className="w-full accent-sky-400"
            />
          </label>

          <label className="space-y-1.5 text-xs">
            <div className="flex justify-between text-neutral-300">
              <span>Outline Width</span>
              <span className="font-mono text-neutral-400">
                {draft.subtitle_style.outline_width.toFixed(1)}
              </span>
            </div>
            <input
              type="range"
              min={0}
              max={8}
              step={0.5}
              value={draft.subtitle_style.outline_width}
              onChange={(e) => updateStyle({ outline_width: Number(e.target.value) })}
              className="w-full accent-sky-400"
            />
          </label>

          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">ASS/SSA Override</span>
            <select
              value={draft.subtitle_style.ass_override}
              onChange={(e) =>
                updateStyle({ ass_override: e.target.value as AssOverrideMode })
              }
              className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-3 py-2 text-xs text-white outline-none focus:border-sky-400"
            >
              <option value="no">Preserve styled ASS (no)</option>
              <option value="scale">Scale only (scale)</option>
              <option value="force">Force custom style (force)</option>
            </select>
          </label>
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Text Color</span>
            <div className="flex items-center gap-2">
              <input
                type="color"
                value={toRgbColorPicker(draft.subtitle_style.text_color)}
                onChange={(e) =>
                  updateStyle({
                    text_color: mergeAlphaWithRgb(
                      draft.subtitle_style.text_color,
                      e.target.value
                    ),
                  })
                }
                className="h-8 w-10 cursor-pointer rounded border border-white/10 bg-transparent"
              />
              <input
                type="text"
                value={draft.subtitle_style.text_color}
                onChange={(e) => updateStyle({ text_color: e.target.value })}
                className="min-w-0 flex-1 rounded-lg border border-white/10 bg-[#0B0D12] px-2.5 py-1.5 font-mono text-xs text-white outline-none focus:border-sky-400"
              />
            </div>
          </label>

          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Background Box</span>
            <select
              value={draft.subtitle_style.background_color}
              onChange={(e) => updateStyle({ background_color: e.target.value })}
              className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-3 py-2 text-xs text-white outline-none focus:border-sky-400"
            >
              <option value="#00000000">None (Transparent)</option>
              <option value="#66000000">Subtle Black (40%)</option>
              <option value="#99000000">Translucent Black (60%)</option>
              <option value="#CC000000">Solid Dark (80%)</option>
            </select>
          </label>

          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Outline Color</span>
            <div className="flex items-center gap-2">
              <input
                type="color"
                value={toRgbColorPicker(draft.subtitle_style.outline_color)}
                onChange={(e) =>
                  updateStyle({
                    outline_color: mergeAlphaWithRgb(
                      draft.subtitle_style.outline_color,
                      e.target.value
                    ),
                  })
                }
                className="h-8 w-10 cursor-pointer rounded border border-white/10 bg-transparent"
              />
              <input
                type="text"
                value={draft.subtitle_style.outline_color}
                onChange={(e) => updateStyle({ outline_color: e.target.value })}
                className="min-w-0 flex-1 rounded-lg border border-white/10 bg-[#0B0D12] px-2.5 py-1.5 font-mono text-xs text-white outline-none focus:border-sky-400"
              />
            </div>
          </label>
        </div>

        <div className="flex flex-wrap gap-6 pt-1 text-xs text-neutral-200">
          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={draft.subtitle_style.bold}
              onChange={(e) => updateStyle({ bold: e.target.checked })}
              className="h-4 w-4 rounded accent-sky-400"
            />
            <span>Bold subtitle text</span>
          </label>

          <label className="flex cursor-pointer items-center gap-2">
            <input
              type="checkbox"
              checked={draft.subtitle_style.strip_sdh}
              onChange={(e) => updateStyle({ strip_sdh: e.target.checked })}
              className="h-4 w-4 rounded accent-sky-400"
            />
            <span>Strip SDH annotations</span>
          </label>
        </div>

        {/* Live Preview Box */}
        <div className="relative h-36 overflow-hidden rounded-xl border border-white/10 bg-gradient-to-b from-slate-800/70 via-slate-900 to-black">
          <div className="absolute left-3 top-2 text-[10px] uppercase tracking-wider text-neutral-400">
            Live Subtitle Preview
          </div>
          <div
            className="pointer-events-none absolute inset-x-4 flex justify-center text-center"
            style={{ bottom: previewStyle.bottom }}
          >
            <span
              className="rounded px-2.5 py-0.5 leading-snug"
              style={{
                fontSize: previewStyle.fontSize,
                fontWeight: previewStyle.fontWeight,
                color: previewStyle.color,
                backgroundColor: previewStyle.backgroundColor,
                textShadow: previewStyle.textShadow,
              }}
            >
              The signal is clear. Let&apos;s begin playback.
            </span>
          </div>
        </div>
      </section>

      {/* Section 2: Skip & P2P */}
      <section className="space-y-4 rounded-2xl border border-white/10 bg-[#121620] p-6">
        <div>
          <h2 className="text-base font-semibold text-white">Skip Intro & P2P</h2>
          <p className="text-xs text-neutral-400">
            Configure IntroDB skip prompts, automatic segment skipping, and local BitTorrent streaming.
          </p>
        </div>

        <label className="flex cursor-pointer items-start gap-3 rounded-xl border border-white/10 bg-[#0B0D12] p-3.5 text-xs">
          <input
            type="checkbox"
            checked={draft.skip_intro_enabled}
            onChange={(e) => {
              setDraft((prev) => ({ ...prev, skip_intro_enabled: e.target.checked }));
              setSaveMessage(null);
            }}
            className="mt-0.5 h-4 w-4 rounded accent-sky-400"
          />
          <div>
            <p className="font-medium text-white">Enable Skip Intro / Recap / Outro Markers</p>
            <p className="text-neutral-400">
              Queries IntroDB when playback starts and shows an on-screen skip button.
            </p>
          </div>
        </label>

        <div className="space-y-2">
          <p className="text-xs font-medium text-neutral-300">Auto-Skip Segments</p>
          <div className="grid grid-cols-1 gap-2.5 md:grid-cols-3">
            {AUTO_SKIP_OPTIONS.map((opt) => {
              const checked = draft.auto_skip_types.includes(opt.value);
              return (
                <label
                  key={opt.value}
                  className={`flex cursor-pointer items-start gap-2.5 rounded-xl border p-3 text-xs transition ${
                    checked
                      ? "border-sky-400/50 bg-sky-500/10"
                      : "border-white/10 bg-[#0B0D12]"
                  }`}
                >
                  <input
                    type="checkbox"
                    disabled={!draft.skip_intro_enabled}
                    checked={checked}
                    onChange={() => toggleAutoSkip(opt.value)}
                    className="mt-0.5 h-4 w-4 rounded accent-sky-400 disabled:opacity-40"
                  />
                  <div>
                    <p className="font-medium text-white">{opt.label}</p>
                    <p className="text-[11px] text-neutral-400">{opt.desc}</p>
                  </div>
                </label>
              );
            })}
          </div>
        </div>

        <label className="flex cursor-pointer items-start gap-3 rounded-xl border border-white/10 bg-[#0B0D12] p-3.5 text-xs">
          <input
            type="checkbox"
            checked={draft.p2p_enabled}
            onChange={(e) => {
              setDraft((prev) => ({ ...prev, p2p_enabled: e.target.checked }));
              setSaveMessage(null);
            }}
            className="mt-0.5 h-4 w-4 rounded accent-sky-400"
          />
          <div>
            <p className="font-medium text-white">Enable P2P Torrent Streaming</p>
            <p className="text-neutral-400">
              Allows resolving `infoHash` and `magnet:` streams through the built-in `librqbit` HTTP bridge.
            </p>
          </div>
        </label>
      </section>

      {/* Section 3: Trakt Sync */}
      <section className="space-y-4 rounded-2xl border border-white/10 bg-[#121620] p-6">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-base font-semibold text-white">Trakt Sync</h2>
            <p className="text-xs text-neutral-400">
              Scrobble movie & episode playback automatically using Trakt Device Code OAuth.
            </p>
          </div>
          {traktStatus && (
            <span
              className={`rounded-full px-3 py-1 text-[11px] font-semibold ${
                traktStatus.connected
                  ? "bg-emerald-500/20 text-emerald-300"
                  : "bg-white/10 text-neutral-300"
              }`}
            >
              {traktStatus.connected ? "Connected" : "Not Connected"}
            </span>
          )}
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Trakt Client ID</span>
            <input
              type="text"
              value={clientId}
              onChange={(e) => setClientId(e.target.value)}
              placeholder="Paste Trakt app client_id (or set NUVIO_TRAKT_CLIENT_ID)"
              className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-3 py-2 font-mono text-xs text-white placeholder-neutral-500 outline-none focus:border-sky-400"
            />
          </label>

          <label className="space-y-1.5 text-xs">
            <span className="block font-medium text-neutral-300">Trakt Client Secret</span>
            <input
              type="password"
              value={clientSecret}
              onChange={(e) => setClientSecret(e.target.value)}
              placeholder={
                traktStatus?.has_client_secret
                  ? "Stored in profile / env (enter to replace)"
                  : "Paste Trakt app client_secret"
              }
              className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-3 py-2 font-mono text-xs text-white placeholder-neutral-500 outline-none focus:border-sky-400"
            />
          </label>
        </div>

        {traktError && (
          <div className="rounded-xl border border-red-500/40 bg-red-950/30 px-4 py-2.5 text-xs text-red-200">
            {traktError}
          </div>
        )}

        {traktPollingMsg && (
          <div className="rounded-xl border border-sky-500/40 bg-sky-950/30 px-4 py-2.5 text-xs text-sky-200">
            {traktPollingMsg}
          </div>
        )}

        {deviceCode && (
          <div className="space-y-3 rounded-xl border border-sky-400/40 bg-[#0B0D12] p-4">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <p className="text-xs text-neutral-400">
                  Open Trakt activation page and enter this code:
                </p>
                <p className="mt-1 font-mono text-2xl font-bold tracking-widest text-sky-300">
                  {deviceCode.user_code}
                </p>
              </div>
              {deviceCode.verification_url.startsWith("https://") ? (
                <a
                  href={deviceCode.verification_url}
                  target="_blank"
                  rel="noreferrer"
                  className="rounded-lg bg-sky-500 px-3.5 py-2 text-xs font-semibold text-neutral-950 hover:bg-sky-400"
                >
                  Open {deviceCode.verification_url}
                </a>
              ) : (
                <span className="rounded-lg border border-amber-500/40 bg-amber-950/40 px-3 py-1.5 text-xs text-amber-200">
                  Blocked non-HTTPS activation URL
                </span>
              )}
            </div>
            <div className="flex items-center justify-between text-[11px] text-neutral-400">
              <span>Polling automatically every {deviceCode.interval}s...</span>
              <button
                type="button"
                onClick={() => {
                  setDeviceCode(null);
                  setTraktPollingMsg(null);
                }}
                className="text-neutral-300 hover:text-white"
              >
                Cancel
              </button>
            </div>
          </div>
        )}

        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          {traktStatus?.connected ? (
            <>
              <span className="text-xs text-neutral-400">
                {traktStatus.expires_at_epoch_sec
                  ? `Token expires ${new Date(
                      traktStatus.expires_at_epoch_sec * 1000
                    ).toLocaleDateString()}`
                  : "Active session"}
              </span>
              <button
                type="button"
                disabled={traktBusy}
                onClick={() => void handleDisconnectTrakt()}
                className="rounded-xl border border-red-500/40 bg-red-950/40 px-4 py-2 text-xs font-semibold text-red-200 transition hover:bg-red-900/50 disabled:opacity-50"
              >
                Disconnect Trakt
              </button>
            </>
          ) : (
            <button
              type="button"
              disabled={traktBusy || deviceCode !== null}
              onClick={() => void handleStartTrakt()}
              className="rounded-xl bg-white/10 px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/20 disabled:opacity-50"
            >
              {traktBusy ? "Starting..." : "Connect Trakt"}
            </button>
          )}
        </div>
      </section>
    </div>
  );
}
