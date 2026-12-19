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
  | "general"
  | "subtitles"
  | "accounts"
  | "about"
  | "advanced"
  // Legacy aliases kept for App.tsx compatibility
  | "playback"
  | "p2p"
  | "integrations"
  | "profiles"
  | "diagnostics";

type ActiveTab = "general" | "subtitles" | "accounts" | "about" | "advanced";

function normalizeSection(sec?: SettingsSection): ActiveTab {
  switch (sec) {
    case "subtitles":
      return "subtitles";
    case "accounts":
    case "integrations":
    case "profiles":
      return "accounts";
    case "about":
    case "diagnostics":
      return "about";
    case "advanced":
    case "p2p":
      return "advanced";
    case "general":
    case "playback":
    default:
      return "general";
  }
}

interface SettingsViewProps {
  initialSettings: PlayerSettings;
  initialSection?: SettingsSection;
  profiles: ProfileRecord[];
  activeProfile: ProfileRecord;
  onSettingsChanged: (next: PlayerSettings) => void;
  onTraktChanged: () => void;
  onSwitchProfile: (profileIndex: number) => void;
  onCreateProfile: (name: string) => Promise<void>;
  onDeleteProfile?: (profileIndex: number) => Promise<void>;
  onBackupImported: (next: BootstrapPayload) => void;
  onLaunchTestPlayer: () => void;
}

const TAB_ITEMS: { id: ActiveTab; label: string; hint: string }[] = [
  { id: "general", label: "General", hint: "Everyday playback & browsing" },
  { id: "subtitles", label: "Subtitles & Audio", hint: "Languages & readability" },
  { id: "accounts", label: "Accounts & Profiles", hint: "Profiles, Trakt & Discord" },
  { id: "about", label: "About & Updates", hint: "Version & storage" },
  { id: "advanced", label: "Advanced", hint: "Troubleshooting & power users" },
];

const LANGUAGE_OPTIONS: { code: string; label: string }[] = [
  { code: "", label: "Automatic / Original" },
  { code: "eng", label: "English" },
  { code: "spa", label: "Spanish" },
  { code: "fre", label: "French" },
  { code: "ger", label: "German" },
  { code: "ita", label: "Italian" },
  { code: "por", label: "Portuguese" },
  { code: "jpn", label: "Japanese" },
  { code: "kor", label: "Korean" },
  { code: "hin", label: "Hindi" },
  { code: "rus", label: "Russian" },
  { code: "ara", label: "Arabic" },
  { code: "chi", label: "Chinese" },
  { code: "dut", label: "Dutch" },
  { code: "pol", label: "Polish" },
  { code: "tur", label: "Turkish" },
];

const TEXT_SIZE_PRESETS: { label: string; size: number }[] = [
  { label: "Small", size: 16 },
  { label: "Medium", size: 22 },
  { label: "Large", size: 28 },
  { label: "XL", size: 34 },
];

const TEXT_COLOR_PRESETS: { label: string; hex: string; swatch: string }[] = [
  { label: "White", hex: "#FFFFFFFF", swatch: "#FFFFFF" },
  { label: "Yellow", hex: "#FFFFE066", swatch: "#FFE066" },
  { label: "Cyan", hex: "#FF7DD3FC", swatch: "#7DD3FC" },
];

const AUTO_SKIP_OPTIONS: { value: string; label: string }[] = [
  { value: "intro", label: "Intro" },
  { value: "recap", label: "Recap" },
  { value: "outro", label: "Outro" },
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

function ToggleSwitch({
  checked,
  onChange,
  label,
  description,
  disabled,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
  description: string;
  disabled?: boolean;
}) {
  return (
    <label
      className={`flex items-center justify-between gap-4 rounded-xl px-3.5 py-3 transition ${
        disabled
          ? "cursor-not-allowed opacity-50"
          : "cursor-pointer hover:bg-white/[0.04]"
      }`}
    >
      <div className="min-w-0">
        <div className="text-sm font-medium text-white">{label}</div>
        <div className="mt-0.5 text-xs text-white/60">{description}</div>
      </div>
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className={`relative h-6 w-11 shrink-0 rounded-full border transition ${
          checked
            ? "border-white bg-white"
            : "border-white/20 bg-white/10"
        }`}
      >
        <span
          className={`absolute top-0.5 h-4.5 w-4.5 rounded-full transition-all ${
            checked
              ? "left-[22px] bg-[#0B0D12]"
              : "left-0.5 bg-white/80"
          }`}
        />
      </button>
    </label>
  );
}

function SectionCard({
  title,
  subtitle,
  children,
}: {
  title: string;
  subtitle?: string;
  children: React.ReactNode;
}) {
  return (
    <section className="space-y-3 rounded-2xl border border-white/10 bg-white/[0.03] p-5">
      <div>
        <h2 className="text-sm font-semibold text-white">{title}</h2>
        {subtitle && <p className="mt-0.5 text-xs text-white/60">{subtitle}</p>}
      </div>
      {children}
    </section>
  );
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
  onDeleteProfile,
  onBackupImported,
  onLaunchTestPlayer,
}: SettingsViewProps) {
  const [tab, setTab] = useState<ActiveTab>(() => normalizeSection(initialSection));

  useEffect(() => {
    if (initialSection) {
      setTab(normalizeSection(initialSection));
    }
  }, [initialSection]);

  const [draft, setDraft] = useState<PlayerSettings>(initialSettings);
  const draftRef = useRef<PlayerSettings>(initialSettings);
  const [saving, setSaving] = useState(false);
  const [saveMessage, setSaveMessage] = useState<string | null>(null);
  const [saveError, setSaveError] = useState<string | null>(null);

  // Progressive disclosure toggles
  const [showCustomTraktKeys, setShowCustomTraktKeys] = useState(false);
  const [showCustomDiscordId, setShowCustomDiscordId] = useState(false);

  // Cache stats
  const [cacheStats, setCacheStats] = useState<TorrentCacheStats | null>(null);
  const [clearingCache, setClearingCache] = useState(false);
  const [cacheMsg, setCacheMsg] = useState<string | null>(null);

  // Profiles & backup
  const [newProfileName, setNewProfileName] = useState("");
  const [creatingProfile, setCreatingProfile] = useState(false);
  const [confirmingDeleteProfile, setConfirmingDeleteProfile] = useState(false);
  const [deletingProfile, setDeletingProfile] = useState(false);
  const [profileErr, setProfileErr] = useState<string | null>(null);
  const [backupBusy, setBackupBusy] = useState(false);
  const [backupMsg, setBackupMsg] = useState<string | null>(null);
  const [backupErr, setBackupErr] = useState<string | null>(null);
  const backupFileInputRef = useRef<HTMLInputElement | null>(null);

  // Diagnostics, handoff & updater
  const [diagSummary, setDiagSummary] = useState<DiagnosticsSummary | null>(null);
  const [handoffInfo, setHandoffInfo] = useState<{ receiveUrl: string; port: number } | null>(null);
  const [handoffErr, setHandoffErr] = useState<string | null>(null);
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
  const savedFlashTimerRef = useRef<number | null>(null);

  useEffect(() => {
    draftRef.current = initialSettings;
    setDraft(initialSettings);
  }, [initialSettings]);

  useEffect(() => {
    void invoke<{ receiveUrl: string; port: number } | null>("handoff_status")
      .then((info) => setHandoffInfo(info))
      .catch(() => {});
    return () => {
      if (savedFlashTimerRef.current !== null) {
        window.clearTimeout(savedFlashTimerRef.current);
      }
    };
  }, []);

  const persistSettings = useCallback(
    async (next: PlayerSettings) => {
      draftRef.current = next;
      setDraft(next);
      setSaving(true);
      setSaveError(null);
      try {
        const saved = await invoke<PlayerSettings>("settings_save", {
          settings: {
            ...next,
            preferred_audio_lang: next.preferred_audio_lang?.trim() || null,
            preferred_subtitle_lang: next.preferred_subtitle_lang?.trim() || null,
            external_player_path: next.external_player_path?.trim() || null,
            discord_client_id: next.discord_client_id?.trim() || null,
            watch_party_nickname: next.watch_party_nickname?.trim() || null,
            watch_party_relay_url: next.watch_party_relay_url?.trim() || null,
          },
        });
        draftRef.current = saved;
        setDraft(saved);
        onSettingsChanged(saved);
        setSaveMessage("Saved");
        if (savedFlashTimerRef.current !== null) {
          window.clearTimeout(savedFlashTimerRef.current);
        }
        savedFlashTimerRef.current = window.setTimeout(() => {
          setSaveMessage(null);
        }, 1800);
      } catch (err) {
        setSaveError(typeof err === "string" ? err : "Failed to save settings");
      } finally {
        setSaving(false);
      }
    },
    [onSettingsChanged]
  );

  // Instant-save helper for switches, dropdowns, and preset chips
  const patchAndSave = useCallback(
    (patch: Partial<PlayerSettings>) => {
      void persistSettings({ ...draftRef.current, ...patch });
    },
    [persistSettings]
  );

  // Local-only draft helper for sliders/text inputs (saved on release/blur/Save)
  const patchDraft = useCallback((patch: Partial<PlayerSettings>) => {
    setDraft((prev) => {
      const next = { ...prev, ...patch };
      draftRef.current = next;
      return next;
    });
    setSaveMessage(null);
  }, []);

  const updateStyle = useCallback(
    (patch: Partial<SubtitleStyle>, saveNow = false) => {
      const next: PlayerSettings = {
        ...draftRef.current,
        subtitle_style: { ...draftRef.current.subtitle_style, ...patch },
      };
      if (saveNow) {
        void persistSettings(next);
      } else {
        draftRef.current = next;
        setDraft(next);
        setSaveMessage(null);
      }
    },
    [persistSettings]
  );

  const toggleAutoSkip = (kind: string) => {
    const current = draftRef.current.auto_skip_types;
    const auto_skip_types = current.includes(kind)
      ? current.filter((t) => t !== kind)
      : [...current, kind];
    patchAndSave({ auto_skip_types });
  };

  const hasUnsavedChanges = useMemo(
    () => JSON.stringify(draft) !== JSON.stringify(initialSettings),
    [draft, initialSettings]
  );

  const loadCacheStats = useCallback(async () => {
    try {
      const stats = await invoke<TorrentCacheStats>("engine_cache_stats");
      setCacheStats(stats);
    } catch {
      // Engine not initialized yet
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
    setConfirmingDeleteProfile(false);
    setProfileErr(null);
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
          setTraktPollingMsg("Trakt connected! Syncing your history...");
          setTraktError(null);
          await loadTraktStatus();
          try {
            const report = await invoke<TraktSyncReport>("trakt_sync_now");
            setTraktSyncMsg(
              `Synced: +${report.pulled_watched_movies} movies, +${report.pulled_watched_episodes} eps, +${report.pulled_watchlist} watchlist pulled.`
            );
          } catch {
            // User can retry sync manually
          }
          onTraktChanged();
          return;
        }
        if (res.status === "expired") {
          setDeviceCode(null);
          setTraktPollingMsg(null);
          setTraktError("Code expired. Click Connect Trakt to try again.");
          return;
        }
        if (res.status === "denied") {
          setDeviceCode(null);
          setTraktPollingMsg(null);
          setTraktError("Sign-in was declined on Trakt.");
          return;
        }
        if (res.status === "slow_down") {
          currentIntervalMs += 5000;
        }
        setTraktPollingMsg("Waiting for approval in your browser...");
        scheduleNext(currentIntervalMs);
      } catch (err) {
        if (!cancelled) {
          setTraktError(typeof err === "string" ? err : "Trakt sign-in failed");
          setDeviceCode(null);
          setTraktPollingMsg(null);
        }
      }
    };

    setTraktPollingMsg("Waiting for approval in your browser...");
    scheduleNext(currentIntervalMs);
    return () => {
      cancelled = true;
      if (pollTimerRef.current !== null) {
        window.clearTimeout(pollTimerRef.current);
        pollTimerRef.current = null;
      }
    };
  }, [deviceCode, loadTraktStatus, onTraktChanged]);

  const handleClearCache = async () => {
    setClearingCache(true);
    setCacheMsg(null);
    try {
      const reclaimed = await invoke<number>("engine_clear_cache");
      setCacheMsg(`Cleared ${formatBytes(reclaimed)}.`);
      await loadCacheStats();
    } catch (err) {
      setCacheMsg(typeof err === "string" ? err : "Failed to clear cache");
    } finally {
      setClearingCache(false);
    }
  };

  const handleToggleHandoff = async () => {
    setHandoffErr(null);
    try {
      if (handoffInfo) {
        await invoke("handoff_stop_receiver");
        setHandoffInfo(null);
      } else {
        const info = await invoke<{ receiveUrl: string; port: number }>("handoff_start_receiver");
        setHandoffInfo(info);
      }
    } catch (err) {
      setHandoffErr(typeof err === "string" ? err : "Could not toggle LAN Handoff receiver");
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
      setTraktError(typeof err === "string" ? err : "Failed to start Trakt sign-in");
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
        `Synced: ${report.pulled_watched_movies} movies, ${report.pulled_watched_episodes} eps, ${report.pulled_watchlist} watchlist pulled.`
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
    setProfileErr(null);
    try {
      await onCreateProfile(trimmed);
      setNewProfileName("");
    } catch (err) {
      setProfileErr(typeof err === "string" ? err : "Failed to create profile");
    } finally {
      setCreatingProfile(false);
    }
  };

  const handleConfirmDeleteProfile = async () => {
    if (!onDeleteProfile || activeProfile.profile_index === 1) return;
    setDeletingProfile(true);
    setProfileErr(null);
    try {
      await onDeleteProfile(activeProfile.profile_index);
      setConfirmingDeleteProfile(false);
    } catch (err) {
      setProfileErr(typeof err === "string" ? err : "Failed to delete profile");
    } finally {
      setDeletingProfile(false);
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
      anchor.href = url;
      anchor.download = `nuvio-backup-${new Date().toISOString().slice(0, 10)}.json`;
      document.body.appendChild(anchor);
      anchor.click();
      anchor.remove();
      URL.revokeObjectURL(url);
      setBackupMsg("Backup saved (Trakt sign-in excluded for safety).");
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
      setBackupMsg(`Restored ${restored.profiles.length} profile(s), addons, and settings.`);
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
        `Performance: ${summary.graphics_profile} / ${summary.hwdec_mode}`,
        `Logs: ${summary.log_dir}`,
        `Cache: ${summary.cache_dir} (${formatBytes(summary.cache_size_bytes)})`,
      ].join("\n");
      await navigator.clipboard.writeText(text);
      setDiagStatusMsg("System info copied.");
    } catch (err) {
      setDiagStatusMsg(typeof err === "string" ? err : "Failed to copy system info");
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
      setUpdateResult(await invoke<UpdateCheckResult>("app_check_update"));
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
    return {
      fontSize: `${Math.max(12, Math.min(36, s.font_size))}px`,
      fontWeight: s.bold ? 700 : 500,
      color: argbHexToCss(s.text_color, "#ffffff"),
      backgroundColor: argbHexToCss(s.background_color, "transparent"),
      textShadow:
        outlinePx > 0
          ? `0 0 ${outlinePx * 1.5}px ${outlineCss}, 0 1px ${outlinePx + 1}px ${outlineCss}`
          : "none",
      bottom: `${Math.max(4, Math.min(80, s.bottom_offset))}%`,
    };
  }, [draft.subtitle_style]);

  const audioOptions = useMemo(() => {
    const val = (draft.preferred_audio_lang ?? "").trim();
    if (!val || LANGUAGE_OPTIONS.some((o) => o.code === val)) return LANGUAGE_OPTIONS;
    return [...LANGUAGE_OPTIONS, { code: val, label: `Custom (${val})` }];
  }, [draft.preferred_audio_lang]);

  const subOptions = useMemo(() => {
    const val = (draft.preferred_subtitle_lang ?? "").trim();
    if (!val || LANGUAGE_OPTIONS.some((o) => o.code === val)) return LANGUAGE_OPTIONS;
    return [...LANGUAGE_OPTIONS, { code: val, label: `Custom (${val})` }];
  }, [draft.preferred_subtitle_lang]);

  const activePresetBg = draft.subtitle_style.background_color.toUpperCase();
  const showCustomExternalPath =
    draft.external_player_preset === "custom" || Boolean(draft.external_player_path?.trim());

  return (
    <div className="mx-auto max-w-5xl px-10 pt-16 pb-16">
      <div className="mb-7 flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold tracking-tight text-white">Settings</h1>
          <p className="mt-1 text-xs text-white/60">
            Profile: <span className="font-medium text-white/90">{activeProfile.name}</span>
            <span className="mx-2 text-white/25">·</span>
            Changes save automatically
          </p>
        </div>
        <div className="flex items-center gap-3">
          {saving && <span className="text-xs text-white/60">Saving…</span>}
          {!saving && saveMessage && (
            <span className="text-xs font-medium text-emerald-400">✓ {saveMessage}</span>
          )}
          {saveError && <span className="text-xs font-medium text-red-400">{saveError}</span>}
          {hasUnsavedChanges && (
            <button
              type="button"
              onClick={() => void persistSettings(draftRef.current)}
              disabled={saving}
              className="rounded-xl bg-white px-4 py-2 text-xs font-semibold text-[#0B0D12] transition hover:bg-white/90 disabled:opacity-60"
            >
              Save Changes
            </button>
          )}
        </div>
      </div>

      <div className="grid gap-6 md:grid-cols-[220px_1fr]">
        {/* Left Navigation */}
        <nav aria-label="Settings categories" className="space-y-1">
          {TAB_ITEMS.map((item) => {
            const active = tab === item.id;
            return (
              <button
                key={item.id}
                type="button"
                onClick={() => setTab(item.id)}
                className={`w-full rounded-xl px-3.5 py-2.5 text-left transition ${
                  active
                    ? "bg-white text-[#0B0D12]"
                    : "text-white/75 hover:bg-white/[0.06] hover:text-white"
                }`}
              >
                <div className="text-sm font-semibold">{item.label}</div>
                <div
                  className={`mt-0.5 text-[11px] ${
                    active ? "text-[#0B0D12]/70" : "text-white/50"
                  }`}
                >
                  {item.hint}
                </div>
              </button>
            );
          })}
        </nav>

        {/* Right Content Pane */}
        <div className="space-y-5">
          {/* ─── 1. GENERAL ─────────────────────────────────────────────── */}
          {tab === "general" && (
            <>
              <SectionCard title="Playback">
                <div className="divide-y divide-white/[0.06]">
                  <div>
                    <ToggleSwitch
                      checked={draft.auto_select_enabled}
                      onChange={(auto_select_enabled) => patchAndSave({ auto_select_enabled })}
                      label="Auto-Pick Best Stream"
                      description="Start playing automatically with the best available stream when you hit Play."
                    />
                    {draft.auto_select_enabled && (
                      <div className="mb-2 ml-3.5 space-y-3 border-l border-white/10 pl-4">
                        <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                          <div>
                            <div className="text-xs font-medium text-white/90">Max Quality</div>
                            <div className="text-[11px] text-white/55">
                              Cap quality for slower internet or older displays.
                            </div>
                          </div>
                          <div className="flex gap-1.5">
                            {(
                              [
                                ["any", "Best"],
                                ["2160p", "4K"],
                                ["1080p", "1080p"],
                                ["720p", "720p"],
                              ] as const
                            ).map(([value, label]) => (
                              <button
                                key={value}
                                type="button"
                                onClick={() => patchAndSave({ auto_select_max_resolution: value })}
                                className={`rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                                  draft.auto_select_max_resolution === value
                                    ? "bg-white text-[#0B0D12]"
                                    : "bg-white/[0.07] text-white/75 hover:bg-white/[0.12]"
                                }`}
                              >
                                {label}
                              </button>
                            ))}
                          </div>
                        </div>
                        <ToggleSwitch
                          checked={draft.instant_play_mode}
                          onChange={(instant_play_mode) => patchAndSave({ instant_play_mode })}
                          label="Fast-Start Loading Screen"
                          description="Show clean title artwork while your stream connects."
                        />
                      </div>
                    )}
                  </div>

                  <div>
                    <ToggleSwitch
                      checked={draft.skip_intro_enabled}
                      onChange={(skip_intro_enabled) => patchAndSave({ skip_intro_enabled })}
                      label="Skip Intros & Credits"
                      description="Show a quick Skip button during intros, recaps, and end credits."
                    />
                    {draft.skip_intro_enabled && (
                      <div className="mb-2 ml-3.5 flex flex-wrap items-center gap-2 border-l border-white/10 pl-4 pt-1">
                        <span className="mr-1 text-[11px] text-white/55">Auto-skip:</span>
                        {AUTO_SKIP_OPTIONS.map((opt) => {
                          const on = draft.auto_skip_types.includes(opt.value);
                          return (
                            <button
                              key={opt.value}
                              type="button"
                              onClick={() => toggleAutoSkip(opt.value)}
                              className={`rounded-full px-3 py-1 text-xs font-medium transition ${
                                on
                                  ? "bg-white text-[#0B0D12]"
                                  : "bg-white/[0.07] text-white/70 hover:bg-white/[0.12]"
                              }`}
                            >
                              {on ? `✓ ${opt.label}` : opt.label}
                            </button>
                          );
                        })}
                      </div>
                    )}
                  </div>

                  <ToggleSwitch
                    checked={draft.blur_unwatched_episodes}
                    onChange={(blur_unwatched_episodes) =>
                      patchAndSave({ blur_unwatched_episodes })
                    }
                    label="Hide Episode Spoilers"
                    description="Blur thumbnails and hide summaries until you watch an episode."
                  />
                </div>
              </SectionCard>

              <SectionCard title="Home & Browsing">
                <div className="divide-y divide-white/[0.06]">
                  <div className="flex flex-wrap items-center justify-between gap-3 px-3.5 py-3">
                    <div>
                      <div className="text-sm font-medium text-white">Home Previews</div>
                      <div className="mt-0.5 text-xs text-white/60">
                        How quickly trailers start when you pause on a title.
                      </div>
                    </div>
                    <div className="flex gap-1.5">
                      {(
                        [
                          ["fast", "Fast"],
                          ["cinema", "Slow"],
                          ["off", "Off"],
                        ] as const
                      ).map(([mode, label]) => (
                        <button
                          key={mode}
                          type="button"
                          onClick={() => patchAndSave({ hover_preview_mode: mode })}
                          className={`rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                            draft.hover_preview_mode === mode
                              ? "bg-white text-[#0B0D12]"
                              : "bg-white/[0.07] text-white/75 hover:bg-white/[0.12]"
                          }`}
                        >
                          {label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <ToggleSwitch
                    checked={draft.hover_preview_sound}
                    onChange={(hover_preview_sound) => patchAndSave({ hover_preview_sound })}
                    label="Preview Sound"
                    description="Play audio during Home trailer previews."
                    disabled={draft.hover_preview_mode === "off"}
                  />

                  <ToggleSwitch
                    checked={draft.ambient_screensaver_enabled}
                    onChange={(ambient_screensaver_enabled) =>
                      patchAndSave({ ambient_screensaver_enabled })
                    }
                    label="Idle Screensaver"
                    description="Show featured artwork when you step away from Nuvio."
                  />
                </div>
              </SectionCard>
            </>
          )}

          {/* ─── 2. SUBTITLES & AUDIO ───────────────────────────────────── */}
          {tab === "subtitles" && (
            <>
              <SectionCard title="Languages">
                <div className="grid gap-4 sm:grid-cols-2">
                  <label className="space-y-1.5">
                    <span className="text-xs font-medium text-white/80">Audio Language</span>
                    <select
                      value={draft.preferred_audio_lang ?? ""}
                      onChange={(e) =>
                        patchAndSave({ preferred_audio_lang: e.target.value || null })
                      }
                      className="w-full rounded-xl border border-white/15 bg-[#12151E] px-3 py-2.5 text-sm text-white outline-none focus:border-white/40"
                    >
                      {audioOptions.map((o) => (
                        <option key={o.code || "auto"} value={o.code}>
                          {o.label}
                        </option>
                      ))}
                    </select>
                  </label>
                  <label className="space-y-1.5">
                    <span className="text-xs font-medium text-white/80">Subtitle Language</span>
                    <select
                      value={draft.preferred_subtitle_lang ?? ""}
                      onChange={(e) =>
                        patchAndSave({ preferred_subtitle_lang: e.target.value || null })
                      }
                      className="w-full rounded-xl border border-white/15 bg-[#12151E] px-3 py-2.5 text-sm text-white outline-none focus:border-white/40"
                    >
                      {subOptions.map((o) => (
                        <option key={o.code || "auto"} value={o.code}>
                          {o.label}
                        </option>
                      ))}
                    </select>
                  </label>
                </div>

                <div className="border-t border-white/[0.06] pt-2">
                  <ToggleSwitch
                    checked={draft.smart_rewind_subtitles}
                    onChange={(smart_rewind_subtitles) =>
                      patchAndSave({ smart_rewind_subtitles })
                    }
                    label="Smart Rewind Subtitles"
                    description="Briefly turn subtitles on for 15 seconds whenever you jump back 10 seconds."
                  />
                </div>
              </SectionCard>

              <SectionCard
                title="Subtitle Appearance"
                subtitle="Fine-tune outline, position, and style overrides in Advanced."
              >
                <div className="relative h-28 overflow-hidden rounded-xl border border-white/10 bg-gradient-to-br from-slate-800 via-zinc-900 to-black">
                  <div
                    className="pointer-events-none absolute left-1/2 max-w-[90%] -translate-x-1/2 rounded px-2.5 py-0.5 text-center leading-snug"
                    style={previewStyle}
                  >
                    &ldquo;Wait — what did they just say?&rdquo;
                  </div>
                </div>

                <div className="grid gap-4 pt-1 sm:grid-cols-2">
                  <div className="space-y-2">
                    <div className="text-xs font-medium text-white/80">Text Size</div>
                    <div className="flex gap-1.5">
                      {TEXT_SIZE_PRESETS.map((p) => (
                        <button
                          key={p.label}
                          type="button"
                          onClick={() => updateStyle({ font_size: p.size }, true)}
                          className={`flex-1 rounded-lg px-2 py-2 text-xs font-medium transition ${
                            Math.abs(draft.subtitle_style.font_size - p.size) <= 2
                              ? "bg-white text-[#0B0D12]"
                              : "bg-white/[0.07] text-white/75 hover:bg-white/[0.12]"
                          }`}
                        >
                          {p.label}
                        </button>
                      ))}
                    </div>
                  </div>

                  <div className="space-y-2">
                    <div className="text-xs font-medium text-white/80">Text Color</div>
                    <div className="flex gap-2">
                      {TEXT_COLOR_PRESETS.map((p) => {
                        const active =
                          draft.subtitle_style.text_color.toUpperCase() === p.hex.toUpperCase();
                        return (
                          <button
                            key={p.label}
                            type="button"
                            onClick={() => updateStyle({ text_color: p.hex }, true)}
                            className={`flex flex-1 items-center justify-center gap-1.5 rounded-lg border px-2 py-2 text-xs font-medium transition ${
                              active
                                ? "border-white bg-white/15 text-white"
                                : "border-white/10 bg-white/[0.05] text-white/70 hover:bg-white/[0.1]"
                            }`}
                          >
                            <span
                              className="h-3 w-3 rounded-full border border-black/30"
                              style={{ backgroundColor: p.swatch }}
                            />
                            {p.label}
                          </button>
                        );
                      })}
                    </div>
                  </div>
                </div>

                <div className="space-y-2">
                  <div className="text-xs font-medium text-white/80">Background Box</div>
                  <div className="flex gap-1.5">
                    {(
                      [
                        ["#00000000", "None"],
                        ["#80000000", "Subtle"],
                        ["#CC000000", "Dark"],
                      ] as const
                    ).map(([hex, label]) => (
                      <button
                        key={hex}
                        type="button"
                        onClick={() => updateStyle({ background_color: hex }, true)}
                        className={`flex-1 rounded-lg px-3 py-2 text-xs font-medium transition ${
                          activePresetBg === hex
                            ? "bg-white text-[#0B0D12]"
                            : "bg-white/[0.07] text-white/75 hover:bg-white/[0.12]"
                        }`}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                </div>

                <ToggleSwitch
                  checked={draft.subtitle_style.bold}
                  onChange={(bold) => updateStyle({ bold }, true)}
                  label="Bold Text"
                  description="Make subtitle letters thicker for easier reading."
                />
              </SectionCard>
            </>
          )}

          {/* ─── 3. ACCOUNTS & PROFILES ─────────────────────────────────── */}
          {tab === "accounts" && (
            <>
              <SectionCard
                title="Profiles"
                subtitle="Keep watch history, watchlists, and subtitle settings separate (up to 6)."
              >
                <div className="flex flex-wrap gap-2">
                  {profiles.map((p) => {
                    const active = p.profile_index === activeProfile.profile_index;
                    return (
                      <button
                        key={p.profile_index}
                        type="button"
                        onClick={() => onSwitchProfile(p.profile_index)}
                        className={`rounded-xl border px-4 py-2 text-sm font-medium transition ${
                          active
                            ? "border-white bg-white text-[#0B0D12]"
                            : "border-white/10 bg-white/[0.05] text-white/80 hover:bg-white/[0.1]"
                        }`}
                      >
                        {p.name}
                      </button>
                    );
                  })}
                </div>

                {profiles.length < 6 && (
                  <form
                    onSubmit={(e) => void handleProfileCreateSubmit(e)}
                    className="flex flex-wrap gap-2 pt-1"
                  >
                    <input
                      type="text"
                      value={newProfileName}
                      onChange={(e) => setNewProfileName(e.target.value)}
                      placeholder="New profile name"
                      maxLength={32}
                      className="min-w-[200px] flex-1 rounded-xl border border-white/15 bg-black/30 px-3.5 py-2 text-sm text-white placeholder:text-white/40 outline-none focus:border-white/40"
                    />
                    <button
                      type="submit"
                      disabled={creatingProfile || !newProfileName.trim()}
                      className="rounded-xl bg-white/12 px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/20 disabled:opacity-50"
                    >
                      {creatingProfile ? "Adding…" : "Add Profile"}
                    </button>
                  </form>
                )}

                {onDeleteProfile && activeProfile.profile_index !== 1 && (
                  <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.06] pt-3">
                    <div className="min-w-0">
                      <div className="text-xs font-medium text-white/85">
                        Remove &ldquo;{activeProfile.name}&rdquo;
                      </div>
                      <div className="mt-0.5 text-[11px] text-white/50">
                        Deletes this profile&apos;s history, watchlist, and settings.
                      </div>
                    </div>
                    {!confirmingDeleteProfile ? (
                      <button
                        type="button"
                        onClick={() => setConfirmingDeleteProfile(true)}
                        className="rounded-xl border border-red-400/30 bg-red-500/10 px-3.5 py-1.5 text-xs font-semibold text-red-300 transition hover:bg-red-500/20"
                      >
                        Delete
                      </button>
                    ) : (
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          onClick={() => setConfirmingDeleteProfile(false)}
                          disabled={deletingProfile}
                          className="rounded-xl bg-white/[0.08] px-3 py-1.5 text-xs font-medium text-white/80 transition hover:bg-white/[0.14] disabled:opacity-50"
                        >
                          Cancel
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleConfirmDeleteProfile()}
                          disabled={deletingProfile}
                          className="rounded-xl bg-red-500 px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-red-400 disabled:opacity-50"
                        >
                          {deletingProfile ? "Deleting…" : "Confirm"}
                        </button>
                      </div>
                    )}
                  </div>
                )}

                {profileErr && <p className="text-xs text-red-400">{profileErr}</p>}
              </SectionCard>

              <SectionCard
                title="Trakt Sync"
                subtitle="Keep your watched shows, movies, and watchlist synced with Trakt."
              >
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <span
                    className={`rounded-full px-3 py-1 text-xs font-semibold ${
                      traktStatus?.connected
                        ? "bg-emerald-500/20 text-emerald-300"
                        : "bg-white/10 text-white/70"
                    }`}
                  >
                    {traktStatus?.connected ? "Connected" : "Not connected"}
                  </span>
                  <div className="flex flex-wrap gap-2">
                    {traktStatus?.connected ? (
                      <>
                        <button
                          type="button"
                          onClick={() => void handleSyncTraktNow()}
                          disabled={traktSyncing}
                          className="rounded-xl bg-white px-4 py-2 text-xs font-semibold text-[#0B0D12] transition hover:bg-white/90 disabled:opacity-60"
                        >
                          {traktSyncing ? "Syncing…" : "Sync Now"}
                        </button>
                        <button
                          type="button"
                          onClick={() => void handleDisconnectTrakt()}
                          disabled={traktBusy}
                          className="rounded-xl border border-red-400/30 bg-red-500/10 px-4 py-2 text-xs font-semibold text-red-300 transition hover:bg-red-500/20 disabled:opacity-60"
                        >
                          Disconnect
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        onClick={() => void handleStartTrakt()}
                        disabled={traktBusy}
                        className="rounded-xl bg-white px-4 py-2 text-xs font-semibold text-[#0B0D12] transition hover:bg-white/90 disabled:opacity-60"
                      >
                        {traktBusy ? "Starting…" : "Connect Trakt"}
                      </button>
                    )}
                  </div>
                </div>

                {deviceCode && (
                  <div className="rounded-xl border border-white/15 bg-black/30 p-4 text-center">
                    <p className="text-xs text-white/65">
                      Open <span className="font-semibold text-white">{deviceCode.verification_url}</span>{" "}
                      and enter this code:
                    </p>
                    <p className="mt-2 font-mono text-2xl font-bold tracking-[0.2em] text-white">
                      {deviceCode.user_code}
                    </p>
                  </div>
                )}

                {traktPollingMsg && <p className="text-xs text-white/70">{traktPollingMsg}</p>}
                {traktSyncMsg && <p className="text-xs text-emerald-400">{traktSyncMsg}</p>}
                {traktError && <p className="text-xs text-red-400">{traktError}</p>}

                {!traktStatus?.connected && (
                  <div className="pt-1">
                    <button
                      type="button"
                      onClick={() => setShowCustomTraktKeys((v) => !v)}
                      className="text-xs text-white/55 underline decoration-white/25 underline-offset-4 hover:text-white/85"
                    >
                      {showCustomTraktKeys
                        ? "Hide custom Trakt API keys"
                        : "Use custom Trakt API keys (optional)"}
                    </button>
                    {showCustomTraktKeys && (
                      <div className="mt-3 grid gap-3 sm:grid-cols-2">
                        <input
                          type="text"
                          value={clientId}
                          onChange={(e) => setClientId(e.target.value)}
                          placeholder="Trakt Client ID"
                          className="rounded-xl border border-white/15 bg-black/30 px-3 py-2 text-xs text-white placeholder:text-white/40 outline-none focus:border-white/40"
                        />
                        <input
                          type="password"
                          value={clientSecret}
                          onChange={(e) => setClientSecret(e.target.value)}
                          placeholder="Trakt Client Secret"
                          className="rounded-xl border border-white/15 bg-black/30 px-3 py-2 text-xs text-white placeholder:text-white/40 outline-none focus:border-white/40"
                        />
                      </div>
                    )}
                  </div>
                )}
              </SectionCard>

              <SectionCard title="Connected Apps & Social">
                <ToggleSwitch
                  checked={draft.discord_rpc_enabled}
                  onChange={(discord_rpc_enabled) => patchAndSave({ discord_rpc_enabled })}
                  label="Discord Status"
                  description="Show what you're watching on your Discord profile."
                />
                <div className="px-3.5">
                  <button
                    type="button"
                    onClick={() => setShowCustomDiscordId((v) => !v)}
                    className="text-xs text-white/55 underline decoration-white/25 underline-offset-4 hover:text-white/85"
                  >
                    {showCustomDiscordId
                      ? "Hide custom Discord App ID"
                      : "Use custom Discord App ID"}
                  </button>
                  {showCustomDiscordId && (
                    <input
                      type="text"
                      value={draft.discord_client_id ?? ""}
                      onChange={(e) => patchDraft({ discord_client_id: e.target.value || null })}
                      onBlur={() => void persistSettings(draftRef.current)}
                      placeholder="Optional Discord Application ID"
                      className="mt-2 w-full rounded-xl border border-white/15 bg-black/30 px-3 py-2 text-xs text-white placeholder:text-white/40 outline-none focus:border-white/40"
                    />
                  )}
                </div>

                <div className="border-t border-white/[0.06] px-3.5 pt-3">
                  <label className="block space-y-1.5">
                    <span className="text-sm font-medium text-white">Watch Party Name</span>
                    <input
                      type="text"
                      value={draft.watch_party_nickname ?? ""}
                      onChange={(e) => patchDraft({ watch_party_nickname: e.target.value || null })}
                      onBlur={() => void persistSettings(draftRef.current)}
                      placeholder="How friends see you in Watch Party"
                      maxLength={32}
                      className="w-full max-w-sm rounded-xl border border-white/15 bg-black/30 px-3.5 py-2 text-sm text-white placeholder:text-white/40 outline-none focus:border-white/40"
                    />
                  </label>
                </div>
              </SectionCard>
            </>
          )}

          {/* ─── 4. ABOUT & UPDATES ─────────────────────────────────────── */}
          {tab === "about" && (
            <>
              <SectionCard title="Nuvio Desktop">
                <div className="flex flex-wrap items-center justify-between gap-4">
                  <div>
                    <div className="text-lg font-bold text-white">
                      Version {diagSummary?.app_version ?? "4.0.0"}
                    </div>
                    <p className="mt-0.5 text-xs text-white/60">
                      {diagSummary
                        ? `Windows ${diagSummary.target_arch.toUpperCase()} · Media player shell (bring your own addons & files)`
                        : "Media player shell — bring your own addons & local files."}
                    </p>
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleCheckUpdates()}
                    disabled={checkingUpdates}
                    className="rounded-xl bg-white px-4 py-2 text-xs font-semibold text-[#0B0D12] transition hover:bg-white/90 disabled:opacity-60"
                  >
                    {checkingUpdates ? "Checking…" : "Check for Updates"}
                  </button>
                </div>

                {updateResult && (
                  <div className="rounded-xl border border-white/10 bg-black/25 p-3.5 text-xs">
                    {updateResult.update_available ? (
                      <div className="flex flex-wrap items-center justify-between gap-3">
                        <span className="font-medium text-emerald-300">
                          Update available: v{updateResult.latest_version}
                        </span>
                        <div className="flex gap-2">
                          <button
                            type="button"
                            onClick={() => void handleInstallUpdate()}
                            disabled={installingUpdate}
                            className="rounded-lg bg-white px-3 py-1.5 font-semibold text-[#0B0D12] disabled:opacity-60"
                          >
                            {installingUpdate ? "Downloading…" : "Install Update"}
                          </button>
                        </div>
                      </div>
                    ) : (
                      <span className="text-white/75">You&apos;re on the latest version.</span>
                    )}
                  </div>
                )}
                {updateErr && <p className="text-xs text-red-400">{updateErr}</p>}
              </SectionCard>

              <SectionCard title="Storage">
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <div className="text-sm font-medium text-white">Temporary Streaming Cache</div>
                    <div className="mt-0.5 text-xs text-white/60">
                      Currently using{" "}
                      <span className="font-medium text-white/85">
                        {formatBytes(cacheStats?.size_bytes ?? 0)}
                      </span>
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleClearCache()}
                    disabled={clearingCache}
                    className="rounded-xl border border-white/15 bg-white/[0.06] px-4 py-2 text-xs font-semibold text-white transition hover:bg-white/[0.12] disabled:opacity-50"
                  >
                    {clearingCache ? "Clearing…" : "Clear Cache"}
                  </button>
                </div>
                {cacheMsg && <p className="text-xs text-emerald-400">{cacheMsg}</p>}
              </SectionCard>
            </>
          )}

          {/* ─── 5. ADVANCED ────────────────────────────────────────────── */}
          {tab === "advanced" && (
            <>
              <div className="rounded-xl border border-amber-400/20 bg-amber-500/[0.06] px-4 py-3 text-xs text-amber-200/90">
                These settings are for troubleshooting and power users. Default values work best for
                most setups.
              </div>

              <SectionCard title="Subtitle Details">
                <div className="grid gap-4 sm:grid-cols-2">
                  <label className="space-y-1.5">
                    <div className="flex justify-between text-xs text-white/75">
                      <span>Bottom Position</span>
                      <span>{draft.subtitle_style.bottom_offset}%</span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={80}
                      value={draft.subtitle_style.bottom_offset}
                      onChange={(e) =>
                        updateStyle({ bottom_offset: Number(e.target.value) })
                      }
                      onMouseUp={() => void persistSettings(draftRef.current)}
                      onTouchEnd={() => void persistSettings(draftRef.current)}
                      className="w-full"
                    />
                  </label>
                  <label className="space-y-1.5">
                    <div className="flex justify-between text-xs text-white/75">
                      <span>Outline Width</span>
                      <span>{draft.subtitle_style.outline_width}px</span>
                    </div>
                    <input
                      type="range"
                      min={0}
                      max={8}
                      value={draft.subtitle_style.outline_width}
                      onChange={(e) =>
                        updateStyle({ outline_width: Number(e.target.value) })
                      }
                      onMouseUp={() => void persistSettings(draftRef.current)}
                      onTouchEnd={() => void persistSettings(draftRef.current)}
                      className="w-full"
                    />
                  </label>
                </div>

                <div className="grid gap-4 sm:grid-cols-2">
                  <label className="space-y-1.5">
                    <span className="text-xs text-white/75">ASS/SSA Style Override</span>
                    <select
                      value={draft.subtitle_style.ass_override}
                      onChange={(e) =>
                        updateStyle({ ass_override: e.target.value as AssOverrideMode }, true)
                      }
                      className="w-full rounded-xl border border-white/15 bg-[#12151E] px-3 py-2 text-xs text-white"
                    >
                      <option value="no">Keep original styles</option>
                      <option value="yes">Override fonts</option>
                      <option value="force">Force custom style</option>
                      <option value="strip">Strip all styling</option>
                    </select>
                  </label>
                  <label className="space-y-1.5">
                    <span className="text-xs text-white/75">Outline Color</span>
                    <div className="flex gap-2">
                      <input
                        type="color"
                        value={toRgbColorPicker(draft.subtitle_style.outline_color)}
                        onChange={(e) =>
                          updateStyle(
                            {
                              outline_color: mergeAlphaWithRgb(
                                draft.subtitle_style.outline_color,
                                e.target.value
                              ),
                            },
                            true
                          )
                        }
                        className="h-9 w-12 cursor-pointer rounded-lg border border-white/15 bg-transparent"
                      />
                      <input
                        type="text"
                        value={draft.subtitle_style.outline_color}
                        onChange={(e) => updateStyle({ outline_color: e.target.value })}
                        onBlur={() => void persistSettings(draftRef.current)}
                        className="flex-1 rounded-xl border border-white/15 bg-black/30 px-3 py-1.5 font-mono text-xs text-white"
                      />
                    </div>
                  </label>
                </div>

                <ToggleSwitch
                  checked={draft.subtitle_style.strip_sdh}
                  onChange={(strip_sdh) => updateStyle({ strip_sdh }, true)}
                  label="Hide Sound Descriptions"
                  description="Strip bracketed cues like [music] or [door slams] from subtitles."
                />

                <div className="flex justify-end">
                  <button
                    type="button"
                    onClick={() =>
                      patchAndSave({ subtitle_style: { ...DEFAULT_SUBTITLE_STYLE } })
                    }
                    className="rounded-lg border border-white/15 px-3 py-1.5 text-xs font-medium text-white/75 hover:bg-white/[0.08] hover:text-white"
                  >
                    Reset Subtitle Style
                  </button>
                </div>
              </SectionCard>

              <SectionCard title="Video & Performance">
                <div className="grid gap-4 sm:grid-cols-3">
                  <label className="space-y-1.5">
                    <span className="text-xs text-white/75">Default Aspect Ratio</span>
                    <select
                      value={draft.default_aspect_mode}
                      onChange={(e) =>
                        patchAndSave({ default_aspect_mode: e.target.value as AspectMode })
                      }
                      className="w-full rounded-xl border border-white/15 bg-[#12151E] px-3 py-2 text-xs text-white"
                    >
                      <option value="fit">Fit</option>
                      <option value="zoom">Zoom / Fill</option>
                      <option value="stretch">Stretch</option>
                    </select>
                  </label>
                  <label className="space-y-1.5">
                    <span className="text-xs text-white/75">Performance Profile</span>
                    <select
                      value={draft.graphics_profile}
                      onChange={(e) =>
                        patchAndSave({ graphics_profile: e.target.value as GraphicsProfile })
                      }
                      className="w-full rounded-xl border border-white/15 bg-[#12151E] px-3 py-2 text-xs text-white"
                    >
                      <option value="low_memory">Low Memory</option>
                      <option value="balanced">Balanced</option>
                      <option value="high_quality">High Quality</option>
                    </select>
                  </label>
                  <label className="space-y-1.5">
                    <span className="text-xs text-white/75">Hardware Decoding</span>
                    <select
                      value={draft.hwdec_mode}
                      onChange={(e) =>
                        patchAndSave({ hwdec_mode: e.target.value as HwdecMode })
                      }
                      className="w-full rounded-xl border border-white/15 bg-[#12151E] px-3 py-2 text-xs text-white"
                    >
                      <option value="auto_safe">Auto (Recommended)</option>
                      <option value="software">Software Fallback</option>
                    </select>
                  </label>
                </div>

                <div className="divide-y divide-white/[0.06] pt-1">
                  <ToggleSwitch
                    checked={draft.map_dv7_to_hevc}
                    onChange={(map_dv7_to_hevc) => patchAndSave({ map_dv7_to_hevc })}
                    label="Dolby Vision / HDR Tone-Mapping (gpu-next)"
                    description="Enables advanced tone-mapping via libmpv gpu-next for Dolby Vision & HDR files."
                  />
                  <ToggleSwitch
                    checked={draft.nvidia_rtx_super_resolution_enabled}
                    onChange={(nvidia_rtx_super_resolution_enabled) =>
                      patchAndSave({ nvidia_rtx_super_resolution_enabled })
                    }
                    label="NVIDIA RTX Video Super Resolution"
                    description="RTX GPUs on Windows only. Leave off on Intel/AMD/ARM64."
                  />
                  <ToggleSwitch
                    checked={draft.nvidia_rtx_hdr_enabled}
                    onChange={(nvidia_rtx_hdr_enabled) => patchAndSave({ nvidia_rtx_hdr_enabled })}
                    label="NVIDIA RTX Video HDR"
                    description="RTX GPUs with an HDR monitor on Windows only."
                  />
                  <ToggleSwitch
                    checked={draft.ambient_tint_enabled}
                    onChange={(ambient_tint_enabled) => patchAndSave({ ambient_tint_enabled })}
                    label="Ambient Glow Tint"
                    description="Tint background subtly based on focused title artwork."
                  />
                </div>
              </SectionCard>

              <SectionCard title="Stream Auto-Select Rules">
                <div className="divide-y divide-white/[0.06]">
                  <ToggleSwitch
                    checked={draft.auto_select_prefer_cached}
                    onChange={(auto_select_prefer_cached) =>
                      patchAndSave({ auto_select_prefer_cached })
                    }
                    label="Prefer Cached / Direct Streams"
                    description="Favor instant direct/debrid streams over P2P swarms."
                  />
                  <ToggleSwitch
                    checked={draft.auto_select_exclude_dv}
                    onChange={(auto_select_exclude_dv) => patchAndSave({ auto_select_exclude_dv })}
                    label="Exclude Dolby Vision"
                    description="Skip DV streams if your monitor shows purple/green tints."
                  />
                  <ToggleSwitch
                    checked={draft.auto_select_exclude_hdr}
                    onChange={(auto_select_exclude_hdr) =>
                      patchAndSave({ auto_select_exclude_hdr })
                    }
                    label="Exclude HDR"
                    description="Pick SDR streams only."
                  />
                </div>
                <label className="flex flex-wrap items-center justify-between gap-3 px-3.5 pt-2">
                  <span className="text-xs font-medium text-white/80">Max File Size (GB, optional)</span>
                  <input
                    type="number"
                    min={0}
                    step={0.5}
                    value={draft.auto_select_max_size_gb ?? ""}
                    onChange={(e) => {
                      const raw = e.target.value;
                      patchDraft({
                        auto_select_max_size_gb: raw === "" ? null : Math.max(0, Number(raw)),
                      });
                    }}
                    onBlur={() => void persistSettings(draftRef.current)}
                    placeholder="No limit"
                    className="w-32 rounded-xl border border-white/15 bg-black/30 px-3 py-1.5 text-xs text-white"
                  />
                </label>
              </SectionCard>

              <SectionCard title="Connections & External Player">
                <ToggleSwitch
                  checked={draft.p2p_enabled}
                  onChange={(p2p_enabled) => patchAndSave({ p2p_enabled })}
                  label="Built-in P2P Torrent Engine"
                  description="Allow streaming magnet/infoHash sources sequentially over loopback HTTP."
                />

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-white/[0.06] px-3.5 pt-3">
                  <div className="min-w-0 flex-1">
                    <div className="text-sm font-medium text-white">LAN Handoff Receiver</div>
                    <div className="mt-0.5 text-xs text-white/60">
                      {handoffInfo
                        ? `Listening at ${handoffInfo.receiveUrl}`
                        : "Accept streams beamed from your Android TV on home Wi-Fi."}
                    </div>
                    {handoffErr && <p className="mt-1 text-xs text-red-400">{handoffErr}</p>}
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleToggleHandoff()}
                    className="rounded-xl border border-white/15 bg-white/[0.07] px-3.5 py-2 text-xs font-semibold text-white hover:bg-white/[0.12]"
                  >
                    {handoffInfo ? "Stop" : "Start"}
                  </button>
                </div>

                <div className="grid gap-3 border-t border-white/[0.06] px-3.5 pt-3 sm:grid-cols-2">
                  <label className="space-y-1.5">
                    <span className="text-xs text-white/75">External Player</span>
                    <select
                      value={draft.external_player_preset}
                      onChange={(e) =>
                        patchAndSave({ external_player_preset: e.target.value })
                      }
                      className="w-full rounded-xl border border-white/15 bg-[#12151E] px-3 py-2 text-xs text-white"
                    >
                      <option value="none">None (Built-in player)</option>
                      <option value="vlc">VLC</option>
                      <option value="mpv">mpv</option>
                      <option value="mpc_hc">MPC-HC</option>
                      <option value="custom">Custom Executable…</option>
                    </select>
                  </label>
                  <label className="space-y-1.5">
                    <span className="text-xs text-white/75">Watch Party Relay URL (optional)</span>
                    <input
                      type="text"
                      value={draft.watch_party_relay_url ?? ""}
                      onChange={(e) =>
                        patchDraft({ watch_party_relay_url: e.target.value || null })
                      }
                      onBlur={() => void persistSettings(draftRef.current)}
                      placeholder="wss://relay.example.com/ws"
                      className="w-full rounded-xl border border-white/15 bg-black/30 px-3 py-2 text-xs text-white placeholder:text-white/35"
                    />
                  </label>
                </div>

                {showCustomExternalPath && (
                  <div className="px-3.5">
                    <input
                      type="text"
                      value={draft.external_player_path ?? ""}
                      onChange={(e) =>
                        patchDraft({ external_player_path: e.target.value || null })
                      }
                      onBlur={() => void persistSettings(draftRef.current)}
                      placeholder="C:\Program Files\VideoLAN\VLC\vlc.exe"
                      className="w-full rounded-xl border border-white/15 bg-black/30 px-3 py-2 font-mono text-xs text-white placeholder:text-white/35"
                    />
                  </div>
                )}
              </SectionCard>

              <SectionCard title="Backup & Diagnostics">
                <div className="flex flex-wrap gap-2">
                  <button
                    type="button"
                    onClick={() => void handleExportBackup()}
                    disabled={backupBusy}
                    className="rounded-xl border border-white/15 bg-white/[0.06] px-3.5 py-2 text-xs font-medium text-white hover:bg-white/[0.12] disabled:opacity-50"
                  >
                    Export Backup (.json)
                  </button>
                  <button
                    type="button"
                    onClick={() => backupFileInputRef.current?.click()}
                    disabled={backupBusy}
                    className="rounded-xl border border-white/15 bg-white/[0.06] px-3.5 py-2 text-xs font-medium text-white hover:bg-white/[0.12] disabled:opacity-50"
                  >
                    Import Backup
                  </button>
                  <input
                    ref={backupFileInputRef}
                    type="file"
                    accept="application/json,.json"
                    onChange={(e) => void handleImportBackupFile(e)}
                    className="hidden"
                  />
                  <button
                    type="button"
                    onClick={() => void handleCopyDiagnostics()}
                    className="rounded-xl border border-white/15 bg-white/[0.06] px-3.5 py-2 text-xs font-medium text-white hover:bg-white/[0.12]"
                  >
                    Copy System Info
                  </button>
                  <button
                    type="button"
                    onClick={() => void handleOpenLogsFolder()}
                    className="rounded-xl border border-white/15 bg-white/[0.06] px-3.5 py-2 text-xs font-medium text-white hover:bg-white/[0.12]"
                  >
                    Open Logs Folder
                  </button>
                  <button
                    type="button"
                    onClick={onLaunchTestPlayer}
                    className="rounded-xl border border-white/15 bg-white/[0.06] px-3.5 py-2 text-xs font-medium text-white/75 hover:bg-white/[0.12]"
                  >
                    Test Video Player
                  </button>
                </div>

                {cacheStats?.cache_dir && (
                  <p className="font-mono text-[11px] text-white/45">
                    Cache path: {cacheStats.cache_dir} ({formatBytes(cacheStats.size_bytes)})
                  </p>
                )}
                {backupMsg && <p className="text-xs text-emerald-400">{backupMsg}</p>}
                {backupErr && <p className="text-xs text-red-400">{backupErr}</p>}
                {diagStatusMsg && <p className="text-xs text-white/75">{diagStatusMsg}</p>}
              </SectionCard>
            </>
          )}
        </div>
      </div>
    </div>
  );
}

export default SettingsView;
