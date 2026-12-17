import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AssOverrideMode, AspectMode, SubtitleStyle } from "../types/player";
import { DEFAULT_SUBTITLE_STYLE } from "../types/player";
import type {
  BootstrapPayload,
  DiagnosticsSummary,
  GraphicsProfile,
  HwdecMode,
  PlayerSettings,
  ProfileRecord,
  TorrentCacheStats,
  TraktDeviceCode,
  TraktDevicePollResponse,
  TraktStatusResponse,
  TraktSyncReport,
  UpdateCheckResult,
} from "../types/stremio";

export type SettingsSection =
  | "playback"
  | "p2p"
  | "integrations"
  | "profiles"
  | "diagnostics";

interface SettingsViewProps {
  initialSettings: PlayerSettings;
  initialSection?: SettingsSection;
  profiles: ProfileRecord[];
  activeProfile: ProfileRecord;
  onSettingsChanged: (next: PlayerSettings) => void;
  onTraktChanged: () => void;
  onSwitchProfile: (profileIndex: number) => void;
  onCreateProfile: (name: string) => Promise<void>;
  onBackupImported: (next: BootstrapPayload) => void;
  onLaunchTestPlayer: () => void;
}

const SECTION_ITEMS: { id: SettingsSection; label: string }[] = [
  { id: "playback", label: "Playback & Subtitles" },
  { id: "p2p", label: "P2P & Cache" },
  { id: "integrations", label: "Integrations" },
  { id: "profiles", label: "Profiles" },
  { id: "diagnostics", label: "Diagnostics" },
];

const AUTO_SKIP_OPTIONS: { value: string; label: string; desc: string }[] = [
  { value: "intro", label: "Intro", desc: "Opening credits / theme song" },
  { value: "recap", label: "Recap", desc: "Previously-on episode summaries" },
  { value: "outro", label: "Outro", desc: "End credits" },
];

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KiB", "MiB", "GiB"];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value.toFixed(idx === 0 ? 0 : 1)} ${units[idx]}`;
}

function argbHexToCss(hex: string, fallback: string): string {
  const clean = hex.trim();
  if (!clean.startsWith("#")) return fallback;
  const body = clean.slice(1);
  if (body.length === 6) return `#${body}`;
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

function toRgbColorPicker(hex: string): string {
  const clean = hex.trim();
  if (clean.startsWith("#")) {
    if (clean.length === 7) return clean;
    if (clean.length === 9) return `#${clean.slice(3)}`;
  }
  return "#ffffff";
}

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
  initialSection,
  profiles,
  activeProfile,
  onSettingsChanged,
  onTraktChanged,
  onSwitchProfile,
  onCreateProfile,
  onBackupImported,
  onLaunchTestPlayer,
}: SettingsViewProps) {
  const [section, setSection] = useState<SettingsSection>(initialSection ?? "playback");

  useEffect(() => {
    if (initialSection) {
      setSection(initialSection);
    }
  }, [initialSection]);
  const [draft, setDraft] = useState<PlayerSettings>(initialSettings);
  const [saving, setSaving] = useState(false);
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  // P2P Cache stats
  const [cacheStats, setCacheStats] = useState<TorrentCacheStats | null>(null);
  const [clearingCache, setClearingCache] = useState(false);
  const [cacheMsg, setCacheMsg] = useState<string | null>(null);

  // Profiles form + Backup
  const [newProfileName, setNewProfileName] = useState("");
  const [creatingProfile, setCreatingProfile] = useState(false);
  const [backupBusy, setBackupBusy] = useState(false);
  const [backupMsg, setBackupMsg] = useState<string | null>(null);
  const [backupErr, setBackupErr] = useState<string | null>(null);
  const backupFileInputRef = useRef<HTMLInputElement | null>(null);

  // Diagnostics & Updater
  const [diagSummary, setDiagSummary] = useState<DiagnosticsSummary | null>(null);
  const [handoffInfo, setHandoffInfo] = useState<{ receiveUrl: string; port: number } | null>(null);
  useEffect(() => {
    void invoke<{ receiveUrl: string; port: number } | null>("handoff_status")
      .then((info) => setHandoffInfo(info))
      .catch(() => {});
  }, []);
  const [diagStatusMsg, setDiagStatusMsg] = useState<string | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);
  const [updateErr, setUpdateErr] = useState<string | null>(null);

  // Trakt state
  const [traktStatus, setTraktStatus] = useState<TraktStatusResponse | null>(null);
  const [clientId, setClientId] = useState("");
  const [clientSecret, setClientSecret] = useState("");
  const [deviceCode, setDeviceCode] = useState<TraktDeviceCode | null>(null);
  const [traktPollingMsg, setTraktPollingMsg] = useState<string | null>(null);
  const [traktError, setTraktError] = useState<string | null>(null);
  const [traktBusy, setTraktBusy] = useState(false);
  const [traktSyncing, setTraktSyncing] = useState(false);
  const [traktSyncMsg, setTraktSyncMsg] = useState<string | null>(null);
  const pollTimerRef = useRef<number | null>(null);

  useEffect(() => {
    setDraft(initialSettings);
  }, [initialSettings]);

  const loadCacheStats = useCallback(async () => {
    try {
      const stats = await invoke<TorrentCacheStats>("engine_cache_stats");
      setCacheStats(stats);
    } catch {
      // Ignore if P2P engine is not initialized
    }
  }, []);

  const loadTraktStatus = useCallback(async () => {
    try {
      const status = await invoke<TraktStatusResponse>("trakt_status");
      setTraktStatus(status);
      if (status.client_id) {
        setClientId((prev) => prev || status.client_id);
      }
    } catch (err) {
      setTraktError(typeof err === "string" ? err : "Failed to load Trakt status");
    }
  }, []);

  const loadDiagnostics = useCallback(async () => {
    try {
      const summary = await invoke<DiagnosticsSummary>("diagnostics_summary");
      setDiagSummary(summary);
    } catch {
      // Ignore if backend unavailable
    }
  }, []);

  useEffect(() => {
    setDeviceCode(null);
    setTraktPollingMsg(null);
    setTraktSyncMsg(null);
    setTraktError(null);
    void loadTraktStatus();
    void loadCacheStats();
    void loadDiagnostics();
    return () => {
      if (pollTimerRef.current !== null) {
        window.clearTimeout(pollTimerRef.current);
      }
    };
  }, [activeProfile.profile_index, loadCacheStats, loadDiagnostics, loadTraktStatus]);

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
          setTraktPollingMsg("Trakt account connected. Running initial two-way sync...");
          setTraktError(null);
          await loadTraktStatus();
          try {
            const report = await invoke<TraktSyncReport>("trakt_sync_now");
            setTraktSyncMsg(
              `Synced: +${report.pulled_watched_movies} movies, +${report.pulled_watched_episodes} eps, +${report.pulled_watchlist} watchlist pulled · ${report.pushed_watched_movies + report.pushed_watched_episodes + report.pushed_watchlist} pushed`
            );
          } catch {
            // Non-fatal; user can retry sync manually
          }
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
  }, [deviceCode, loadTraktStatus, onTraktChanged]);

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
      setSaveMessage("Saved");
    } catch (err) {
      setSaveError(typeof err === "string" ? err : "Failed to save settings");
    } finally {
      setSaving(false);
    }
  };

  const handleClearCache = async () => {
    setClearingCache(true);
    setCacheMsg(null);
    try {
      const reclaimed = await invoke<number>("engine_clear_cache");
      setCacheMsg(`Cleared ${formatBytes(reclaimed)} from torrent cache.`);
      await loadCacheStats();
    } catch (err) {
      setCacheMsg(typeof err === "string" ? err : "Failed to clear torrent cache");
    } finally {
      setClearingCache(false);
    }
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
    setTraktSyncMsg(null);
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

  const handleSyncTraktNow = async () => {
    setTraktSyncing(true);
    setTraktError(null);
    setTraktSyncMsg(null);
    try {
      const report = await invoke<TraktSyncReport>("trakt_sync_now");
      setTraktSyncMsg(
        `Synced: pulled ${report.pulled_watched_movies} movies, ${report.pulled_watched_episodes} episodes, ${report.pulled_watchlist} watchlist · pushed ${report.pushed_watched_movies} movies, ${report.pushed_watched_episodes} episodes, ${report.pushed_watchlist} watchlist.`
      );
      onTraktChanged();
    } catch (err) {
      setTraktError(typeof err === "string" ? err : "Failed to sync with Trakt");
    } finally {
      setTraktSyncing(false);
    }
  };

  const handleProfileCreateSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newProfileName.trim();
    if (!trimmed) return;
    setCreatingProfile(true);
    try {
      await onCreateProfile(trimmed);
      setNewProfileName("");
    } finally {
      setCreatingProfile(false);
    }
  };

  const handleExportBackup = async () => {
    setBackupBusy(true);
    setBackupMsg(null);
    setBackupErr(null);
    try {
      const json = await invoke<string>("backup_export");
      const blob = new Blob([json], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const anchor = document.createElement("a");
      const dateStr = new Date().toISOString().slice(0, 10);
      anchor.href = url;
      anchor.download = `nuvio-backup-${dateStr}.json`;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      setBackupMsg("Backup exported (Trakt tokens excluded).");
    } catch (err) {
      setBackupErr(typeof err === "string" ? err : "Failed to export backup");
    } finally {
      setBackupBusy(false);
    }
  };

  const handleImportBackupFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    setBackupBusy(true);
    setBackupMsg(null);
    setBackupErr(null);
    try {
      const text = await file.text();
      const restored = await invoke<BootstrapPayload>("backup_import", { json: text });
      onBackupImported(restored);
      setBackupMsg(
        `Restored ${restored.profiles.length} profile${restored.profiles.length === 1 ? "" : "s"}, addons, and settings.`
      );
    } catch (err) {
      setBackupErr(typeof err === "string" ? err : "Failed to import backup");
    } finally {
      setBackupBusy(false);
    }
  };

  const handleCopyDiagnostics = async () => {
    setDiagStatusMsg(null);
    try {
      const summary = diagSummary ?? (await invoke<DiagnosticsSummary>("diagnostics_summary"));
      setDiagSummary(summary);
      const text = [
        `Nuvio Desktop v${summary.app_version}`,
        `Platform: ${summary.target_os}/${summary.target_arch}`,
        `Graphics Profile: ${summary.graphics_profile}`,
        `Hardware Decoding: ${summary.hwdec_mode}`,
        `Log Dir: ${summary.log_dir}`,
        `Cache Dir: ${summary.cache_dir} (${formatBytes(summary.cache_size_bytes)})`,
      ].join("\n");
      await navigator.clipboard.writeText(text);
      setDiagStatusMsg("Diagnostics copied to clipboard.");
    } catch (err) {
      setDiagStatusMsg(typeof err === "string" ? err : "Failed to copy diagnostics");
    }
  };

  const handleOpenLogsFolder = async () => {
    setDiagStatusMsg(null);
    try {
      await invoke("diagnostics_open_logs_folder");
    } catch (err) {
      setDiagStatusMsg(typeof err === "string" ? err : "Failed to open logs folder");
    }
  };

  const handleCheckUpdates = async () => {
    setCheckingUpdates(true);
    setUpdateErr(null);
    try {
      const res = await invoke<UpdateCheckResult>("app_check_update");
      setUpdateResult(res);
    } catch (err) {
      setUpdateErr(typeof err === "string" ? err : "Failed to check for updates");
    } finally {
      setCheckingUpdates(false);
    }
  };

  const handleInstallUpdate = async () => {
    setInstallingUpdate(true);
    setUpdateErr(null);
    try {
      await invoke<boolean>("app_install_update");
    } catch (err) {
      setUpdateErr(typeof err === "string" ? err : "Failed to install update");
    } finally {
      setInstallingUpdate(false);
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
    <div className="mx-auto max-w-5xl px-10 pt-16 pb-16">
      <div className="mb-8 flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold tracking-tight text-white">Settings</h1>
          <p className="mt-1 text-xs text-white/55">
            Active profile: <span className="font-medium text-white/85">{activeProfile.name}</span>
          </p>
        </div>
        <div className="flex items-center gap-3">
          {saveMessage && (
            <span className="text-xs font-medium text-emerald-400">{saveMessage}</span>
          )}
          {saveError && <span className="text-xs font-medium text-red-400">{saveError}</span>}
          <button
            type="button"
            disabled={saving}
            onClick={() => void handleSave()}
            className="apple-pill-cta rounded-full px-5 py-2 text-xs font-semibold disabled:opacity-50"
          >
            {saving ? "Saving..." : "Save Changes"}
          </button>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-8 md:grid-cols-12">
        {/* Left Category Rail */}
        <aside className="space-y-1 md:col-span-3">
          {SECTION_ITEMS.map((item) => {
            const active = section === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setSection(item.id)}
                className={`flex w-full items-center rounded-xl px-3.5 py-2.5 text-left text-xs font-medium transition ${
                  active
                    ? "bg-white/[0.12] text-white"
                    : "text-white/60 hover:bg-white/[0.05] hover:text-white"
                }`}
              >
                {item.label}
              </button>
            );
          })}
        </aside>

        {/* Right Grouped-Inset Content Pane */}
        <div className="space-y-6 md:col-span-9">
          {section === "playback" && (
            <>
              <section className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
                <div className="flex items-center justify-between px-6 py-4">
                  <div>
                    <h2 className="text-sm font-semibold text-white">Playback & Language</h2>
                    <p className="text-xs text-white/50">
                      Applied automatically on launch. Press G / H in the player to nudge subtitle delay.
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => updateStyle({ ...DEFAULT_SUBTITLE_STYLE })}
                    className="rounded-full bg-white/[0.08] px-3 py-1 text-[11px] text-white/80 hover:bg-white/[0.15]"
                  >
                    Reset Style
                  </button>
                </div>

                <div className="grid grid-cols-1 gap-4 px-6 py-5 md:grid-cols-3">
                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Default Aspect</span>
                    <select
                      value={draft.default_aspect_mode}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          default_aspect_mode: e.target.value as AspectMode,
                        }));
                        setSaveMessage(null);
                      }}
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white outline-none focus:border-[#0A84FF]"
                    >
                      <option value="fit">Fit (Letterbox)</option>
                      <option value="zoom">Zoom (Crop)</option>
                      <option value="stretch">Stretch (Fill)</option>
                    </select>
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Audio Language</span>
                    <input
                      type="text"
                      value={draft.preferred_audio_lang ?? ""}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          preferred_audio_lang: e.target.value || null,
                        }));
                        setSaveMessage(null);
                      }}
                      placeholder="e.g. eng, jpn"
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Subtitle Language</span>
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
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-1 gap-4 px-6 py-5 md:grid-cols-2">
                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">
                      Graphics &amp; Memory Profile
                    </span>
                    <select
                      value={draft.graphics_profile}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          graphics_profile: e.target.value as GraphicsProfile,
                        }));
                        setSaveMessage(null);
                      }}
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white outline-none focus:border-[#0A84FF]"
                    >
                      <option value="low_memory">Low Memory (Unified / ARM64 Default)</option>
                      <option value="balanced">Balanced (Discrete / Intel / AMD GPU)</option>
                      <option value="high_quality">High Quality (OLED / HDR Desktop)</option>
                    </select>
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">
                      Hardware Acceleration
                    </span>
                    <select
                      value={draft.hwdec_mode}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          hwdec_mode: e.target.value as HwdecMode,
                        }));
                        setSaveMessage(null);
                      }}
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white outline-none focus:border-[#0A84FF]"
                    >
                      <option value="auto_safe">Auto-Safe (D3D11VA / DXVA2)</option>
                      <option value="software">Software Decode (CPU Fallback)</option>
                    </select>
                  </label>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">
                      Immersive Hover/Focus Preview Timing
                    </p>
                    <p className="text-[11px] text-white/50">
                      Choose how quickly the focused backdrop &amp; trailer preview appear on Home.
                    </p>
                  </div>
                  <select
                    value={draft.hover_preview_mode ?? "fast"}
                    onChange={(e) => {
                      setDraft((prev) => ({
                        ...prev,
                        hover_preview_mode: e.target.value,
                      }));
                      setSaveMessage(null);
                    }}
                    className="rounded-xl border border-white/[0.12] bg-[#08090C] px-3 py-1.5 text-xs text-white outline-none focus:border-white"
                  >
                    <option value="fast">Fast (0.5s info · 3s trailer)</option>
                    <option value="cinema">Cinema (10s info · 30s trailer)</option>
                    <option value="off">Off (Still artwork only)</option>
                  </select>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">Preview Autoplay Sound</p>
                    <p className="text-[11px] text-white/50">
                      Play audio during Home trailer previews (off = muted by default).
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={Boolean(draft.hover_preview_sound)}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          hover_preview_sound: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-white"
                    />
                    <span>{draft.hover_preview_sound ? "Sound On" : "Muted"}</span>
                  </label>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">
                      Smart Rewind Subtitles (&ldquo;What Did They Say?&rdquo;)
                    </p>
                    <p className="text-[11px] text-white/50">
                      Temporarily enable subtitles for 15 seconds when skipping back 10s while subtitles are off.
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={draft.smart_rewind_subtitles ?? true}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          smart_rewind_subtitles: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-white"
                    />
                    <span>{draft.smart_rewind_subtitles ?? true ? "Enabled" : "Off"}</span>
                  </label>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">
                      Apple TV Instant-Play Curtain
                    </p>
                    <p className="text-[11px] text-white/50">
                      Show a full-bleed ClearLogo curtain while auto-resolving the best stream on Play.
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={Boolean(draft.instant_play_mode)}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          instant_play_mode: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-white"
                    />
                    <span>{draft.instant_play_mode ? "Enabled" : "Pro Picker"}</span>
                  </label>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">Dynamic Ambient Backdrop Tint</p>
                    <p className="text-[11px] text-white/50">
                      Subtly tint the Home spotlight glow from the focused title&rsquo;s artwork.
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={draft.ambient_tint_enabled ?? true}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          ambient_tint_enabled: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-white"
                    />
                    <span>{draft.ambient_tint_enabled ?? true ? "Enabled" : "Off"}</span>
                  </label>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">
                      LAN Handoff Receiver (Receive from Android TV)
                    </p>
                    <p className="text-[11px] text-white/50">
                      {handoffInfo
                        ? `Listening on ${handoffInfo.receiveUrl}`
                        : "Start receiver to accept beamed streams from Nuvio Android TV on your Wi-Fi."}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={async () => {
                      if (handoffInfo) {
                        await invoke("handoff_stop_receiver").catch(() => {});
                        setHandoffInfo(null);
                      } else {
                        const info = await invoke<{ receiveUrl: string; port: number }>(
                          "handoff_start_receiver"
                        ).catch(() => null);
                        if (info) setHandoffInfo(info);
                      }
                    }}
                    className={`rounded-full px-4 py-1.5 text-xs font-semibold transition ${
                      handoffInfo
                        ? "bg-white text-[#08090C]"
                        : "border border-white/20 bg-white/10 text-white hover:bg-white hover:text-[#08090C]"
                    }`}
                  >
                    {handoffInfo ? "Stop Receiver" : "Start Receiver"}
                  </button>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">Ambient Idle Screensaver</p>
                    <p className="text-[11px] text-white/50">
                      Fade in featured artwork after 4 minutes of inactivity while browsing.
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={draft.ambient_screensaver_enabled}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          ambient_screensaver_enabled: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-[#0A84FF]"
                    />
                    <span>{draft.ambient_screensaver_enabled ? "Enabled" : "Off"}</span>
                  </label>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">
                      Spoiler Protection (Blur Unwatched Episodes)
                    </p>
                    <p className="text-[11px] text-white/50">
                      Blur episode thumbnails and hide synopses until an episode is marked watched.
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={draft.blur_unwatched_episodes}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          blur_unwatched_episodes: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-[#0A84FF]"
                    />
                    <span>{draft.blur_unwatched_episodes ? "Enabled" : "Off"}</span>
                  </label>
                </div>

                <div className="flex items-center justify-between gap-4 px-6 py-4">
                  <div>
                    <p className="text-xs font-medium text-white/90">
                      Dolby Vision / HDR Tone-Mapping (gpu-next)
                    </p>
                    <p className="text-[11px] text-white/50">
                      Forces <code className="font-mono text-white/75">vo=gpu-next</code> +{" "}
                      <code className="font-mono text-white/75">target-colorspace-hint=yes</code> for
                      accurate DV Profile 7 &amp; HDR playback.
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={draft.map_dv7_to_hevc}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          map_dv7_to_hevc: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-[#0A84FF]"
                    />
                    <span>{draft.map_dv7_to_hevc ? "Enabled" : "Off"}</span>
                  </label>
                </div>

                <div className="grid grid-cols-1 gap-4 px-6 py-4 md:grid-cols-2">
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <p className="text-xs font-medium text-white/90">
                        NVIDIA RTX Video Super Resolution
                      </p>
                      <p className="text-[11px] text-white/50">
                        AI upscaling via D3D11 Video Processor (GeForce RTX GPUs).
                      </p>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.nvidia_rtx_super_resolution_enabled}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          nvidia_rtx_super_resolution_enabled: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-[#0A84FF]"
                    />
                  </div>

                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <p className="text-xs font-medium text-white/90">NVIDIA RTX HDR</p>
                      <p className="text-[11px] text-white/50">
                        Hardware SDR-to-HDR10 tone mapping on HDR displays.
                      </p>
                    </div>
                    <input
                      type="checkbox"
                      checked={draft.nvidia_rtx_hdr_enabled}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          nvidia_rtx_hdr_enabled: e.target.checked,
                        }));
                        setSaveMessage(null);
                      }}
                      className="h-4 w-4 accent-[#0A84FF]"
                    />
                  </div>
                </div>

                {/* Auto-Select / One-Click Play Rules */}
                <div className="space-y-4 px-6 py-5">
                  <div className="flex items-center justify-between gap-4">
                    <div>
                      <p className="text-xs font-medium text-white/90">
                        One-Click Auto-Select Play
                      </p>
                      <p className="text-[11px] text-white/50">
                        Automatically pick and start the best matching stream when clicking Play.
                      </p>
                    </div>
                    <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                      <input
                        type="checkbox"
                        checked={draft.auto_select_enabled}
                        onChange={(e) => {
                          setDraft((prev) => ({
                            ...prev,
                            auto_select_enabled: e.target.checked,
                          }));
                          setSaveMessage(null);
                        }}
                        className="h-4 w-4 accent-[#0A84FF]"
                      />
                      <span>{draft.auto_select_enabled ? "Enabled" : "Off"}</span>
                    </label>
                  </div>

                  <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                    <label className="space-y-1.5 text-xs">
                      <span className="block font-medium text-white/75">
                        Max Resolution Cap
                      </span>
                      <select
                        value={draft.auto_select_max_resolution}
                        onChange={(e) => {
                          setDraft((prev) => ({
                            ...prev,
                            auto_select_max_resolution: e.target.value,
                          }));
                          setSaveMessage(null);
                        }}
                        className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white outline-none focus:border-[#0A84FF]"
                      >
                        <option value="any">Any Resolution (Prefer 4K)</option>
                        <option value="2160p">Up to 4K (2160p)</option>
                        <option value="1080p">Up to 1080p</option>
                        <option value="720p">Up to 720p</option>
                      </select>
                    </label>

                    <label className="space-y-1.5 text-xs">
                      <span className="block font-medium text-white/75">
                        Max File Size Limit (GB)
                      </span>
                      <input
                        type="number"
                        min={0.5}
                        max={200}
                        step={0.5}
                        value={draft.auto_select_max_size_gb ?? ""}
                        onChange={(e) => {
                          const raw = e.target.value.trim();
                          const parsed = raw ? Number(raw) : null;
                          setDraft((prev) => ({
                            ...prev,
                            auto_select_max_size_gb:
                              parsed && Number.isFinite(parsed) && parsed > 0 ? parsed : null,
                          }));
                          setSaveMessage(null);
                        }}
                        placeholder="Unlimited"
                        className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                      />
                    </label>
                  </div>

                  <div className="flex flex-wrap gap-4 text-xs text-white/80">
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={draft.auto_select_prefer_cached}
                        onChange={(e) => {
                          setDraft((prev) => ({
                            ...prev,
                            auto_select_prefer_cached: e.target.checked,
                          }));
                          setSaveMessage(null);
                        }}
                        className="h-4 w-4 accent-[#0A84FF]"
                      />
                      <span>Prefer Cached / Direct streams</span>
                    </label>
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={draft.auto_select_exclude_dv}
                        onChange={(e) => {
                          setDraft((prev) => ({
                            ...prev,
                            auto_select_exclude_dv: e.target.checked,
                          }));
                          setSaveMessage(null);
                        }}
                        className="h-4 w-4 accent-[#0A84FF]"
                      />
                      <span>Exclude Dolby Vision (DV)</span>
                    </label>
                    <label className="inline-flex cursor-pointer items-center gap-2">
                      <input
                        type="checkbox"
                        checked={draft.auto_select_exclude_hdr}
                        onChange={(e) => {
                          setDraft((prev) => ({
                            ...prev,
                            auto_select_exclude_hdr: e.target.checked,
                          }));
                          setSaveMessage(null);
                        }}
                        className="h-4 w-4 accent-[#0A84FF]"
                      />
                      <span>Exclude HDR</span>
                    </label>
                  </div>
                </div>

                {/* External Player Handoff */}
                <div className="grid grid-cols-1 gap-4 px-6 py-5 md:grid-cols-2">
                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">
                      External Player Handoff
                    </span>
                    <select
                      value={draft.external_player_preset}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          external_player_preset: e.target.value,
                        }));
                        setSaveMessage(null);
                      }}
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white outline-none focus:border-[#0A84FF]"
                    >
                      <option value="none">Disabled (Built-in libmpv Only)</option>
                      <option value="vlc">VLC Media Player</option>
                      <option value="mpv">External mpv</option>
                      <option value="mpc_hc">MPC-HC</option>
                      <option value="custom">Custom Executable Path</option>
                    </select>
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">
                      Custom Executable Path (Optional Override)
                    </span>
                    <input
                      type="text"
                      value={draft.external_player_path ?? ""}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          external_player_path: e.target.value.trim() || null,
                        }));
                        setSaveMessage(null);
                      }}
                      placeholder="C:\\Program Files\\VideoLAN\\VLC\\vlc.exe"
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>
                </div>

                <div className="grid grid-cols-1 gap-4 px-6 py-5 md:grid-cols-2">
                  <label className="space-y-1.5 text-xs">
                    <div className="flex justify-between text-white/75">
                      <span>Font Size</span>
                      <span className="font-mono text-white/50">{draft.subtitle_style.font_size}</span>
                    </div>
                    <input
                      type="range"
                      min={6}
                      max={40}
                      step={1}
                      value={draft.subtitle_style.font_size}
                      onChange={(e) => updateStyle({ font_size: Number(e.target.value) })}
                      className="w-full accent-[#0A84FF]"
                    />
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <div className="flex justify-between text-white/75">
                      <span>Bottom Offset</span>
                      <span className="font-mono text-white/50">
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
                      className="w-full accent-[#0A84FF]"
                    />
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <div className="flex justify-between text-white/75">
                      <span>Outline Width</span>
                      <span className="font-mono text-white/50">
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
                      className="w-full accent-[#0A84FF]"
                    />
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">ASS/SSA Override</span>
                    <select
                      value={draft.subtitle_style.ass_override}
                      onChange={(e) =>
                        updateStyle({ ass_override: e.target.value as AssOverrideMode })
                      }
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white outline-none focus:border-[#0A84FF]"
                    >
                      <option value="no">Preserve styled ASS (no)</option>
                      <option value="scale">Scale only (scale)</option>
                      <option value="force">Force custom style (force)</option>
                    </select>
                  </label>
                </div>

                <div className="grid grid-cols-1 gap-4 px-6 py-5 md:grid-cols-3">
                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Text Color</span>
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
                        className="h-8 w-10 cursor-pointer rounded-lg border border-white/10 bg-transparent"
                      />
                      <input
                        type="text"
                        value={draft.subtitle_style.text_color}
                        onChange={(e) => updateStyle({ text_color: e.target.value })}
                        className="min-w-0 flex-1 rounded-xl border border-white/[0.1] bg-[#08090C] px-2.5 py-1.5 font-mono text-xs text-white outline-none focus:border-[#0A84FF]"
                      />
                    </div>
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Background Box</span>
                    <select
                      value={draft.subtitle_style.background_color}
                      onChange={(e) => updateStyle({ background_color: e.target.value })}
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white outline-none focus:border-[#0A84FF]"
                    >
                      <option value="#00000000">None (Transparent)</option>
                      <option value="#66000000">Subtle Black (40%)</option>
                      <option value="#99000000">Translucent Black (60%)</option>
                      <option value="#CC000000">Solid Dark (80%)</option>
                    </select>
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Outline Color</span>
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
                        className="h-8 w-10 cursor-pointer rounded-lg border border-white/10 bg-transparent"
                      />
                      <input
                        type="text"
                        value={draft.subtitle_style.outline_color}
                        onChange={(e) => updateStyle({ outline_color: e.target.value })}
                        className="min-w-0 flex-1 rounded-xl border border-white/[0.1] bg-[#08090C] px-2.5 py-1.5 font-mono text-xs text-white outline-none focus:border-[#0A84FF]"
                      />
                    </div>
                  </label>
                </div>

                <div className="flex flex-wrap gap-6 px-6 py-4 text-xs text-white/85">
                  <label className="flex cursor-pointer items-center gap-2">
                    <input
                      type="checkbox"
                      checked={draft.subtitle_style.bold}
                      onChange={(e) => updateStyle({ bold: e.target.checked })}
                      className="h-4 w-4 rounded accent-[#0A84FF]"
                    />
                    <span>Bold subtitle text</span>
                  </label>

                  <label className="flex cursor-pointer items-center gap-2">
                    <input
                      type="checkbox"
                      checked={draft.subtitle_style.strip_sdh}
                      onChange={(e) => updateStyle({ strip_sdh: e.target.checked })}
                      className="h-4 w-4 rounded accent-[#0A84FF]"
                    />
                    <span>Strip SDH annotations</span>
                  </label>
                </div>

                <div className="p-6">
                  <div className="relative h-36 overflow-hidden rounded-xl bg-gradient-to-b from-slate-800/70 via-slate-900 to-black ring-1 ring-white/10">
                    <div className="absolute top-2.5 left-3.5 text-[10px] font-medium uppercase tracking-wider text-white/45">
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
                </div>
              </section>

              <section className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
                <div className="px-6 py-4">
                  <h2 className="text-sm font-semibold text-white">Skip Intro & Markers</h2>
                  <p className="text-xs text-white/50">
                    Configure IntroDB skip prompts and automatic skipping.
                  </p>
                </div>

                <label className="flex cursor-pointer items-start gap-3 px-6 py-4 text-xs">
                  <input
                    type="checkbox"
                    checked={draft.skip_intro_enabled}
                    onChange={(e) => {
                      setDraft((prev) => ({ ...prev, skip_intro_enabled: e.target.checked }));
                      setSaveMessage(null);
                    }}
                    className="mt-0.5 h-4 w-4 rounded accent-[#0A84FF]"
                  />
                  <div>
                    <p className="font-medium text-white">Enable Skip Intro / Recap / Outro</p>
                    <p className="text-white/50">
                      Queries IntroDB when playback starts and shows an on-screen skip pill.
                    </p>
                  </div>
                </label>

                <div className="grid grid-cols-1 gap-3 px-6 py-4 md:grid-cols-3">
                  {AUTO_SKIP_OPTIONS.map((opt) => {
                    const checked = draft.auto_skip_types.includes(opt.value);
                    return (
                      <label
                        key={opt.value}
                        className={`flex cursor-pointer items-start gap-2.5 rounded-xl p-3 text-xs transition ${
                          checked
                            ? "bg-[#0A84FF]/15 ring-1 ring-[#0A84FF]/45"
                            : "bg-white/[0.03] ring-1 ring-white/[0.08]"
                        }`}
                      >
                        <input
                          type="checkbox"
                          disabled={!draft.skip_intro_enabled}
                          checked={checked}
                          onChange={() => toggleAutoSkip(opt.value)}
                          className="mt-0.5 h-4 w-4 rounded accent-[#0A84FF] disabled:opacity-40"
                        />
                        <div>
                          <p className="font-medium text-white">{opt.label}</p>
                          <p className="text-[11px] text-white/50">{opt.desc}</p>
                        </div>
                      </label>
                    );
                  })}
                </div>
              </section>
            </>
          )}

          {section === "p2p" && (
            <section className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
              <div className="px-6 py-4">
                <h2 className="text-sm font-semibold text-white">P2P Engine & Disk Cache</h2>
                <p className="text-xs text-white/50">
                  Manage built-in BitTorrent streaming and temporary cache storage.
                </p>
              </div>

              <label className="flex cursor-pointer items-start gap-3 px-6 py-4 text-xs">
                <input
                  type="checkbox"
                  checked={draft.p2p_enabled}
                  onChange={(e) => {
                    setDraft((prev) => ({ ...prev, p2p_enabled: e.target.checked }));
                    setSaveMessage(null);
                  }}
                  className="mt-0.5 h-4 w-4 rounded accent-[#0A84FF]"
                />
                <div>
                  <p className="font-medium text-white">Enable P2P Torrent Streaming</p>
                  <p className="text-white/50">
                    Allows resolving infoHash and magnet streams through the local loopback bridge.
                  </p>
                </div>
              </label>

              <div className="flex flex-wrap items-center justify-between gap-4 px-6 py-5">
                <div className="min-w-0 space-y-1">
                  <p className="text-xs font-medium text-white">
                    Torrent Cache Usage:{" "}
                    <span className="font-mono text-[#64B5FF]">
                      {cacheStats ? formatBytes(cacheStats.size_bytes) : "0 B"}
                    </span>
                  </p>
                  {cacheStats?.cache_dir && (
                    <p className="truncate font-mono text-[11px] text-white/45">
                      {cacheStats.cache_dir}
                    </p>
                  )}
                  {cacheMsg && <p className="text-xs text-emerald-300">{cacheMsg}</p>}
                </div>

                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void loadCacheStats()}
                    className="rounded-full bg-white/[0.08] px-3.5 py-1.5 text-xs font-medium text-white/80 hover:bg-white/[0.15]"
                  >
                    Refresh
                  </button>
                  <button
                    type="button"
                    disabled={clearingCache}
                    onClick={() => void handleClearCache()}
                    className="rounded-full bg-red-500/15 px-4 py-1.5 text-xs font-semibold text-red-300 transition hover:bg-red-500/25 disabled:opacity-50"
                  >
                    {clearingCache ? "Clearing..." : "Clear Torrent Cache"}
                  </button>
                </div>
              </div>
            </section>
          )}

          {section === "integrations" && (
            <section className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
              <div className="flex flex-wrap items-center justify-between gap-2 px-6 py-4">
                <div>
                  <h2 className="text-sm font-semibold text-white">Trakt Sync</h2>
                  <p className="text-xs text-white/50">
                    Scrobble movie & episode playback via Device Code OAuth (secrets encrypted with Windows DPAPI).
                  </p>
                </div>
                {traktStatus && (
                  <span
                    className={`rounded-full px-3 py-1 text-[11px] font-semibold ${
                      traktStatus.connected
                        ? "bg-emerald-500/20 text-emerald-300"
                        : "bg-white/10 text-white/65"
                    }`}
                  >
                    {traktStatus.connected ? "Connected" : "Not Connected"}
                  </span>
                )}
              </div>

              <div className="space-y-4 px-6 py-5">
                <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Trakt Client ID</span>
                    <input
                      type="text"
                      value={clientId}
                      onChange={(e) => setClientId(e.target.value)}
                      placeholder="Paste client_id or set NUVIO_TRAKT_CLIENT_ID"
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Trakt Client Secret</span>
                    <input
                      type="password"
                      value={clientSecret}
                      onChange={(e) => setClientSecret(e.target.value)}
                      placeholder={
                        traktStatus?.has_client_secret
                          ? "Encrypted in profile / env (enter to replace)"
                          : "Paste Trakt app client_secret"
                      }
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>
                </div>

                {traktError && (
                  <div className="rounded-xl border border-red-500/30 bg-red-950/25 px-4 py-2.5 text-xs text-red-200">
                    {traktError}
                  </div>
                )}

                {traktPollingMsg && (
                  <div className="rounded-xl border border-[#0A84FF]/35 bg-[#0A84FF]/10 px-4 py-2.5 text-xs text-[#8CC8FF]">
                    {traktPollingMsg}
                  </div>
                )}

                {traktSyncMsg && (
                  <div className="rounded-xl border border-emerald-500/35 bg-emerald-500/10 px-4 py-2.5 text-xs text-emerald-200">
                    {traktSyncMsg}
                  </div>
                )}

                {deviceCode && (
                  <div className="space-y-3 rounded-xl bg-[#08090C] p-4 ring-1 ring-[#0A84FF]/35">
                    <div className="flex flex-wrap items-center justify-between gap-3">
                      <div>
                        <p className="text-xs text-white/55">
                          Open Trakt activation page and enter this code:
                        </p>
                        <p className="mt-1 font-mono text-2xl font-bold tracking-widest text-white">
                          {deviceCode.user_code}
                        </p>
                      </div>
                      {deviceCode.verification_url.startsWith("https://") ? (
                        <button
                          type="button"
                          onClick={() =>
                            void invoke("open_external_url", {
                              url: deviceCode.verification_url,
                            }).catch((err) =>
                              setTraktError(
                                typeof err === "string"
                                  ? err
                                  : "Failed to open Trakt activation page"
                              )
                            )
                          }
                          className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold"
                        >
                          Open {deviceCode.verification_url}
                        </button>
                      ) : (
                        <span className="rounded-xl border border-amber-500/35 bg-amber-950/35 px-3 py-1.5 text-xs text-amber-200">
                          Blocked non-HTTPS activation URL
                        </span>
                      )}
                    </div>
                    <div className="flex items-center justify-between text-[11px] text-white/50">
                      <span>Polling automatically every {deviceCode.interval}s...</span>
                      <button
                        type="button"
                        onClick={() => {
                          setDeviceCode(null);
                          setTraktPollingMsg(null);
                        }}
                        className="text-white/75 hover:text-white"
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                )}

                <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
                  {traktStatus?.connected ? (
                    <>
                      <span className="text-xs text-white/50">
                        {traktStatus.expires_at_epoch_sec
                          ? `Token expires ${new Date(
                              traktStatus.expires_at_epoch_sec * 1000
                            ).toLocaleDateString()}`
                          : "Active session"}
                      </span>
                      <div className="flex flex-wrap items-center gap-2">
                        <button
                          type="button"
                          disabled={traktSyncing || traktBusy}
                          onClick={() => void handleSyncTraktNow()}
                          className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold disabled:opacity-50"
                        >
                          {traktSyncing ? "Syncing..." : "Sync Two-Way Now"}
                        </button>
                        <button
                          type="button"
                          disabled={traktBusy || traktSyncing}
                          onClick={() => void handleDisconnectTrakt()}
                          className="rounded-full bg-red-500/15 px-4 py-2 text-xs font-semibold text-red-300 transition hover:bg-red-500/25 disabled:opacity-50"
                        >
                          Disconnect Trakt
                        </button>
                      </div>
                    </>
                  ) : (
                    <button
                      type="button"
                      disabled={traktBusy || deviceCode !== null}
                      onClick={() => void handleStartTrakt()}
                      className="rounded-full bg-white/[0.12] px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/[0.2] disabled:opacity-50"
                    >
                      {traktBusy ? "Starting..." : "Connect Trakt"}
                    </button>
                  )}
                </div>
              </div>

              {/* Discord Rich Presence */}
              <div className="space-y-4 px-6 py-5">
                <div className="flex items-center justify-between gap-4">
                  <div>
                    <h3 className="text-sm font-semibold text-white">Discord Rich Presence</h3>
                    <p className="text-xs text-white/50">
                      Broadcast currently playing movie/episode and progress to your Discord status via local IPC.
                    </p>
                  </div>
                  <label className="inline-flex cursor-pointer items-center gap-2 text-xs text-white/80">
                    <input
                      type="checkbox"
                      checked={draft.discord_rpc_enabled}
                      onChange={async (e) => {
                        const enabled = e.target.checked;
                        setDraft((prev) => ({ ...prev, discord_rpc_enabled: enabled }));
                        setSaveMessage(null);
                        try {
                          const saved = await invoke<PlayerSettings>("settings_save", {
                            settings: { ...initialSettings, discord_rpc_enabled: enabled },
                          });
                          onSettingsChanged(saved);
                          if (!saved.discord_rpc_enabled) {
                            await invoke("discord_update_presence", { activity: null }).catch(
                              () => {}
                            );
                          }
                        } catch {
                          // Saved via main Save Settings button if auto-save fails
                        }
                      }}
                      className="h-4 w-4 accent-[#0A84FF]"
                    />
                    <span>{draft.discord_rpc_enabled ? "Enabled" : "Off"}</span>
                  </label>
                </div>

                <label className="block space-y-1.5 text-xs">
                  <span className="block font-medium text-white/75">
                    Custom Discord Application ID (Optional)
                  </span>
                  <div className="flex flex-wrap gap-2">
                    <input
                      type="text"
                      value={draft.discord_client_id ?? ""}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          discord_client_id: e.target.value.trim() || null,
                        }));
                        setSaveMessage(null);
                      }}
                      placeholder="Leave empty to use built-in Nuvio Desktop App ID"
                      className="min-w-[260px] flex-1 rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                    <button
                      type="button"
                      onClick={() => void handleSave()}
                      disabled={saving}
                      className="rounded-full bg-white/[0.1] px-4 py-2 text-xs font-medium text-white hover:bg-white/[0.18] disabled:opacity-50"
                    >
                      {saving ? "Saving..." : "Save ID"}
                    </button>
                  </div>
                </label>
              </div>

              {/* Watch Party Defaults */}
              <div className="space-y-4 px-6 py-5">
                <div>
                  <h3 className="text-sm font-semibold text-white">Watch Party Defaults</h3>
                  <p className="text-xs text-white/50">
                    Optional display name and relay server URL for synchronized group playback (leave URL empty to host directly).
                  </p>
                </div>

                <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">Default Nickname</span>
                    <input
                      type="text"
                      value={draft.watch_party_nickname ?? ""}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          watch_party_nickname: e.target.value.trim() || null,
                        }));
                        setSaveMessage(null);
                      }}
                      placeholder="e.g. Alex"
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>

                  <label className="space-y-1.5 text-xs">
                    <span className="block font-medium text-white/75">
                      Default Relay WebSocket URL (Optional)
                    </span>
                    <input
                      type="text"
                      value={draft.watch_party_relay_url ?? ""}
                      onChange={(e) => {
                        setDraft((prev) => ({
                          ...prev,
                          watch_party_relay_url: e.target.value.trim() || null,
                        }));
                        setSaveMessage(null);
                      }}
                      placeholder="wss://party.example.com/ws"
                      className="w-full rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-2 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                    />
                  </label>
                </div>
              </div>
            </section>
          )}

          {section === "profiles" && (
            <section className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
              <div className="px-6 py-4">
                <h2 className="text-sm font-semibold text-white">Profiles ({profiles.length} / 6)</h2>
                <p className="text-xs text-white/50">
                  Each profile maintains separate watch progress, library items, subtitle styling, and Trakt tokens.
                </p>
              </div>

              <div className="space-y-2 px-6 py-4">
                {profiles.map((p) => {
                  const current = p.profile_index === activeProfile.profile_index;
                  return (
                    <div
                      key={p.profile_index}
                      className="flex items-center justify-between rounded-xl bg-white/[0.03] px-4 py-3"
                    >
                      <div className="flex items-center gap-3">
                        <span
                          className="flex h-8 w-8 items-center justify-center rounded-full text-xs font-bold text-white"
                          style={{ backgroundColor: p.avatar_color_hex || "#0A84FF" }}
                        >
                          {p.name.slice(0, 1).toUpperCase()}
                        </span>
                        <div>
                          <p className="text-xs font-semibold text-white">{p.name}</p>
                          <p className="text-[11px] text-white/45">
                            Profile #{p.profile_index}
                            {p.uses_primary_addons ? " · Inherits Primary Addons" : ""}
                          </p>
                        </div>
                      </div>
                      {current ? (
                        <span className="rounded-full bg-[#0A84FF]/20 px-3 py-1 text-[11px] font-semibold text-[#64B5FF]">
                          Active
                        </span>
                      ) : (
                        <button
                          type="button"
                          onClick={() => onSwitchProfile(p.profile_index)}
                          className="rounded-full bg-white/[0.1] px-3.5 py-1 text-xs font-medium text-white hover:bg-white/[0.18]"
                        >
                          Switch
                        </button>
                      )}
                    </div>
                  );
                })}
              </div>

              {profiles.length < 6 && (
                <form
                  onSubmit={(e) => void handleProfileCreateSubmit(e)}
                  className="flex flex-wrap gap-3 px-6 py-4"
                >
                  <input
                    type="text"
                    value={newProfileName}
                    onChange={(e) => setNewProfileName(e.target.value)}
                    placeholder="New profile name"
                    className="min-w-[200px] flex-1 rounded-full border border-white/[0.1] bg-[#08090C] px-4 py-2 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
                  />
                  <button
                    type="submit"
                    disabled={creatingProfile || !newProfileName.trim()}
                    className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold disabled:opacity-50"
                  >
                    {creatingProfile ? "Creating..." : "Create Profile"}
                  </button>
                </form>
              )}

              <div className="space-y-3 px-6 py-5">
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div>
                    <h3 className="text-xs font-semibold text-white">JSON Backup & Restore</h3>
                    <p className="mt-0.5 text-xs text-white/50">
                      Exports profiles, installed addons (with priority order), catalog visibility, and non-secret settings. Trakt secrets and tokens are never exported.
                    </p>
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    <input
                      ref={backupFileInputRef}
                      type="file"
                      accept=".json,application/json"
                      onChange={(e) => void handleImportBackupFile(e)}
                      className="hidden"
                    />
                    <button
                      type="button"
                      disabled={backupBusy}
                      onClick={() => void handleExportBackup()}
                      className="rounded-full bg-white/[0.1] px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/[0.18] disabled:opacity-50"
                    >
                      Export Backup (.json)
                    </button>
                    <button
                      type="button"
                      disabled={backupBusy}
                      onClick={() => backupFileInputRef.current?.click()}
                      className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold disabled:opacity-50"
                    >
                      Import Backup (.json)
                    </button>
                  </div>
                </div>
                {backupMsg && <p className="text-xs text-emerald-300">{backupMsg}</p>}
                {backupErr && (
                  <p className="rounded-xl border border-red-500/30 bg-red-950/25 px-3 py-2 text-xs text-red-200">
                    {backupErr}
                  </p>
                )}
              </div>
            </section>
          )}

          {section === "diagnostics" && (
            <section className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
              <div className="px-6 py-4">
                <h2 className="text-sm font-semibold text-white">Diagnostics &amp; Test Tools</h2>
                <p className="text-xs text-white/50">
                  Verify native libmpv hardware decoding, inspect rotating logs, and check for desktop releases.
                </p>
              </div>

              <div className="flex flex-wrap items-center justify-between gap-4 px-6 py-5">
                <div>
                  <p className="text-xs font-semibold text-white">Embedded Test Player</p>
                  <p className="mt-0.5 text-xs text-white/50">
                    Launches the sample 1080p Mux HLS stream with a custom URL input bar.
                  </p>
                </div>
                <button
                  type="button"
                  onClick={onLaunchTestPlayer}
                  className="apple-pill-cta rounded-full px-5 py-2 text-xs font-semibold"
                >
                  Launch Test Player
                </button>
              </div>

              <div className="space-y-3 px-6 py-5">
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div className="min-w-0 flex-1 space-y-1">
                    <p className="text-xs font-semibold text-white">Runtime Logs &amp; System Summary</p>
                    {diagSummary ? (
                      <div className="space-y-0.5 font-mono text-[11px] text-white/55">
                        <p>
                          v{diagSummary.app_version} · {diagSummary.target_os}/{diagSummary.target_arch} · profile={diagSummary.graphics_profile} · hwdec={diagSummary.hwdec_mode}
                        </p>
                        <p className="truncate">Logs: {diagSummary.log_dir}</p>
                      </div>
                    ) : (
                      <p className="text-xs text-white/45">Loading diagnostics...</p>
                    )}
                  </div>
                  <div className="flex shrink-0 items-center gap-2">
                    <button
                      type="button"
                      onClick={() => void handleCopyDiagnostics()}
                      className="rounded-full bg-white/[0.1] px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/[0.18]"
                    >
                      Copy Diagnostics
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleOpenLogsFolder()}
                      className="rounded-full bg-white/[0.1] px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/[0.18]"
                    >
                      Open Logs Folder
                    </button>
                  </div>
                </div>
                {diagStatusMsg && <p className="text-xs text-emerald-300">{diagStatusMsg}</p>}
              </div>

              <div className="space-y-3 px-6 py-5">
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div>
                    <p className="text-xs font-semibold text-white">Application Updates</p>
                    <p className="mt-0.5 text-xs text-white/50">
                      Current version: <span className="font-mono text-white/75">v{diagSummary?.app_version ?? "3.0.0"}</span>
                    </p>
                  </div>
                  <button
                    type="button"
                    disabled={checkingUpdates}
                    onClick={() => void handleCheckUpdates()}
                    className="rounded-full bg-white/[0.1] px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/[0.18] disabled:opacity-50"
                  >
                    {checkingUpdates ? "Checking..." : "Check for Updates"}
                  </button>
                </div>
                {updateResult && (
                  <div className="rounded-xl bg-[#08090C] px-4 py-3 text-xs ring-1 ring-white/[0.08]">
                    {updateResult.update_available ? (
                      <div className="flex flex-wrap items-center justify-between gap-3">
                        <span className="font-medium text-emerald-300">
                          Update available: v{updateResult.latest_version}
                        </span>
                        <div className="flex flex-wrap items-center gap-2">
                          {updateResult.source === "tauri_updater" && (
                            <button
                              type="button"
                              disabled={installingUpdate}
                              onClick={() => void handleInstallUpdate()}
                              className="apple-pill-cta rounded-full px-4 py-1.5 text-xs font-semibold disabled:opacity-50"
                            >
                              {installingUpdate ? "Installing..." : "Install & Restart"}
                            </button>
                          )}
                          {(updateResult.download_url ?? updateResult.release_url).startsWith("https://") && (
                            <button
                              type="button"
                              onClick={() =>
                                void invoke("open_external_url", {
                                  url: updateResult.download_url ?? updateResult.release_url,
                                }).catch((err) =>
                                  setUpdateErr(
                                    typeof err === "string"
                                      ? err
                                      : "Failed to open update download link"
                                  )
                                )
                              }
                              className={`${
                                updateResult.source === "tauri_updater"
                                  ? "rounded-full bg-white/[0.1] text-white hover:bg-white/[0.18]"
                                  : "apple-pill-cta"
                              } rounded-full px-4 py-1.5 text-xs font-semibold`}
                            >
                              {updateResult.asset_name ? `Download ${updateResult.asset_name}` : "Open Release"}
                            </button>
                          )}
                          {updateResult.portable_url &&
                            updateResult.portable_url.startsWith("https://") && (
                              <button
                                type="button"
                                onClick={() =>
                                  void invoke("open_external_url", {
                                    url: updateResult.portable_url,
                                  }).catch((err) =>
                                    setUpdateErr(
                                      typeof err === "string"
                                        ? err
                                        : "Failed to open portable download link"
                                    )
                                  )
                                }
                                className="rounded-full bg-white/[0.1] px-4 py-1.5 text-xs font-semibold text-white transition hover:bg-white/[0.18]"
                              >
                                {updateResult.portable_asset_name ?? "Portable (.zip)"}
                              </button>
                            )}
                        </div>
                      </div>
                    ) : (
                      <span className="text-white/70">
                        You are on the latest release (v{updateResult.latest_version}).
                      </span>
                    )}
                  </div>
                )}
                {updateErr && (
                  <p className="rounded-xl border border-amber-500/30 bg-amber-950/25 px-3 py-2 text-xs text-amber-200">
                    {updateErr}
                  </p>
                )}
              </div>
            </section>
          )}
        </div>
      </div>
    </div>
  );
}

export default SettingsView;
