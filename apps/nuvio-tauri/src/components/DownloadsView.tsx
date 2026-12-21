import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  DownloadsSnapshotDto,
  LocalMediaPlayResult,
  OfflineDownloadRecord,
  PlayerLaunchTarget,
  WatchProgressEntry,
} from "../types/stremio";
import { optimizeImageUrl } from "../utils/imageUrl";

interface DownloadsViewProps {
  continueWatching?: WatchProgressEntry[];
  onPlayTarget: (target: PlayerLaunchTarget) => void;
}

type DownloadFilter = "all" | "active" | "completed";

function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes <= 0) {
    return "0 B";
  }
  const units = ["B", "KB", "MB", "GB", "TB"];
  let value = bytes;
  let idx = 0;
  while (value >= 1024 && idx < units.length - 1) {
    value /= 1024;
    idx += 1;
  }
  return `${value >= 100 || idx === 0 ? value.toFixed(0) : value.toFixed(1)} ${units[idx]}`;
}

function statusPillClasses(status: string): string {
  switch (status) {
    case "completed":
      return "bg-emerald-500/20 text-emerald-300";
    case "downloading":
      return "bg-[#0A84FF]/25 text-[#7CC0FF]";
    case "queued":
      return "bg-sky-500/20 text-sky-200";
    case "paused":
      return "bg-amber-500/20 text-amber-200";
    case "failed":
      return "bg-red-500/20 text-red-200";
    default:
      return "bg-white/10 text-white/70";
  }
}

function formatSpeed(bytesPerSec: number | undefined): string | null {
  if (!bytesPerSec || !Number.isFinite(bytesPerSec) || bytesPerSec <= 0) return null;
  return `${formatBytes(bytesPerSec)}/s`;
}

function formatEta(remainingBytes: number, bytesPerSec: number | undefined): string | null {
  if (!bytesPerSec || !Number.isFinite(bytesPerSec) || bytesPerSec < 1024 || remainingBytes <= 0) {
    return null;
  }
  const secs = Math.max(1, Math.round(remainingBytes / bytesPerSec));
  if (secs < 60) return `${secs}s left`;
  const mins = Math.floor(secs / 60);
  if (mins < 60) return `${mins}m ${secs % 60}s left`;
  const hrs = Math.floor(mins / 60);
  return `${hrs}h ${mins % 60}m left`;
}

export function DownloadsView({ continueWatching = [], onPlayTarget }: DownloadsViewProps) {
  const [snapshot, setSnapshot] = useState<DownloadsSnapshotDto | null>(null);
  const [loading, setLoading] = useState(true);
  const [filter, setFilter] = useState<DownloadFilter>("all");
  const [busyId, setBusyId] = useState<string | null>(null);
  const [bulkBusy, setBulkBusy] = useState(false);
  const [confirmRemoveId, setConfirmRemoveId] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [speedMap, setSpeedMap] = useState<Record<string, number>>({});
  const samplesRef = useRef<Record<string, { bytes: number; ts: number }>>({});

  const loadSnapshot = useCallback(async () => {
    try {
      const data = await invoke<DownloadsSnapshotDto>("downloads_list");
      setSnapshot(data);
      setError(null);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadSnapshot();
    const unlistenPromise = listen<OfflineDownloadRecord>(
      "nuvio://downloads-updated",
      (event) => {
        const updated = event.payload;
        const now = Date.now();
        if (updated.status === "downloading") {
          const prevSample = samplesRef.current[updated.id];
          if (prevSample && now - prevSample.ts >= 400) {
            const deltaBytes = updated.bytes_downloaded - prevSample.bytes;
            const deltaSec = (now - prevSample.ts) / 1000;
            if (deltaBytes >= 0 && deltaSec > 0) {
              const instantBps = deltaBytes / deltaSec;
              setSpeedMap((prev) => ({
                ...prev,
                [updated.id]: prev[updated.id]
                  ? prev[updated.id] * 0.55 + instantBps * 0.45
                  : instantBps,
              }));
            }
            samplesRef.current[updated.id] = { bytes: updated.bytes_downloaded, ts: now };
          } else if (!prevSample) {
            samplesRef.current[updated.id] = { bytes: updated.bytes_downloaded, ts: now };
          }
        } else {
          delete samplesRef.current[updated.id];
          setSpeedMap((prev) => {
            if (!(updated.id in prev)) return prev;
            const next = { ...prev };
            delete next[updated.id];
            return next;
          });
        }
        setSnapshot((prev) => {
          if (!prev) return prev;
          const exists = prev.items.some((item) => item.id === updated.id);
          const nextItems = exists
            ? prev.items.map((item) => (item.id === updated.id ? updated : item))
            : [updated, ...prev.items];
          return { ...prev, items: nextItems };
        });
        if (updated.status === "completed" || updated.status === "failed") {
          void invoke<DownloadsSnapshotDto>("downloads_list")
            .then(setSnapshot)
            .catch(() => {});
        }
      }
    );

    return () => {
      void unlistenPromise.then((fn) => fn());
    };
  }, [loadSnapshot]);

  const filteredItems = useMemo(() => {
    const items = snapshot?.items ?? [];
    if (filter === "active") {
      return items.filter(
        (i) => i.status === "downloading" || i.status === "queued" || i.status === "paused" || i.status === "failed"
      );
    }
    if (filter === "completed") {
      return items.filter((i) => i.status === "completed");
    }
    return items;
  }, [snapshot?.items, filter]);

  const handlePause = async (id: string) => {
    setBusyId(id);
    setError(null);
    try {
      await invoke("downloads_pause", { id });
      await loadSnapshot();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const handleResume = async (id: string) => {
    setBusyId(id);
    setError(null);
    try {
      await invoke("downloads_resume", { id });
      await loadSnapshot();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const handleRemove = async (id: string) => {
    setBusyId(id);
    setConfirmRemoveId(null);
    setError(null);
    try {
      await invoke("downloads_remove", { id });
      await loadSnapshot();
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const handleBulkPause = async () => {
    const targets = (snapshot?.items ?? []).filter(
      (i) => i.status === "downloading" || i.status === "queued"
    );
    if (targets.length === 0) return;
    setBulkBusy(true);
    setError(null);
    try {
      await Promise.allSettled(
        targets.map((i) => invoke("downloads_pause", { id: i.id }))
      );
      await loadSnapshot();
    } catch (err) {
      setError(String(err));
    } finally {
      setBulkBusy(false);
    }
  };

  const handleBulkResume = async () => {
    const targets = (snapshot?.items ?? []).filter(
      (i) => i.status === "paused" || i.status === "failed"
    );
    if (targets.length === 0) return;
    setBulkBusy(true);
    setError(null);
    try {
      await Promise.allSettled(
        targets.map((i) => invoke("downloads_resume", { id: i.id }))
      );
      await loadSnapshot();
    } catch (err) {
      setError(String(err));
    } finally {
      setBulkBusy(false);
    }
  };

  const handleClearCompleted = async () => {
    const targets = (snapshot?.items ?? []).filter((i) => i.status === "completed");
    if (targets.length === 0) return;
    setBulkBusy(true);
    setError(null);
    try {
      await Promise.allSettled(
        targets.map((i) => invoke("downloads_remove", { id: i.id }))
      );
      await loadSnapshot();
    } catch (err) {
      setError(String(err));
    } finally {
      setBulkBusy(false);
    }
  };

  const handlePlayOffline = async (item: OfflineDownloadRecord) => {
    setBusyId(item.id);
    setError(null);
    try {
      const local = await invoke<LocalMediaPlayResult>("downloads_play", { id: item.id });
      const savedProgress = continueWatching.find(
        (cw) =>
          cw.content_id === item.content_id &&
          (cw.video_id === item.video_id ||
            (item.season_number !== null &&
              cw.season_number === item.season_number &&
              cw.episode_number === item.episode_number))
      );
      onPlayTarget({
        url: local.stream_url,
        headers: null,
        title: item.title,
        subtitle:
          item.season_number !== null && item.episode_number !== null
            ? `S${item.season_number} E${item.episode_number}${item.episode_title ? ` · ${item.episode_title}` : ""}`
            : item.file_name,
        contentId: item.content_id,
        contentType: item.content_type,
        videoId: item.video_id,
        imdbId: item.content_id.startsWith("tt") ? item.content_id : null,
        localSessionId: local.session_id,
        poster: item.poster,
        backdrop: item.backdrop,
        seasonNumber: item.season_number,
        episodeNumber: item.episode_number,
        episodeTitle: item.episode_title,
        resumePositionMs: savedProgress?.position_ms ?? 0,
      });
    } catch (err) {
      setError(String(err));
    } finally {
      setBusyId(null);
    }
  };

  const handleOpenFolder = async () => {
    try {
      await invoke("downloads_open_folder");
    } catch (err) {
      setError(String(err));
    }
  };

  const items = snapshot?.items ?? [];
  const totalCount = items.length;
  const completedCount = items.filter((i) => i.status === "completed").length;
  const activeCount = items.filter(
    (i) => i.status === "downloading" || i.status === "queued"
  ).length;
  const pausedOrFailedCount = items.filter(
    (i) => i.status === "paused" || i.status === "failed"
  ).length;
  const totalSpeedBps = Object.values(speedMap).reduce((sum, v) => sum + v, 0);
  const totalExpectedBytes = items.reduce(
    (sum, i) => sum + (i.total_bytes ?? i.bytes_downloaded ?? 0),
    0
  );
  const storedBytes = snapshot?.totalDiskBytes ?? 0;
  const storagePct =
    totalExpectedBytes > 0
      ? Math.min(100, (storedBytes / Math.max(storedBytes, totalExpectedBytes)) * 100)
      : 0;

  return (
    <div className="mx-auto max-w-6xl space-y-6 px-10 pb-24 pt-16">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold tracking-tight text-white">Offline Downloads</h1>
          <p className="mt-1 text-sm text-white/55">
            {totalCount === 0
              ? "Download Direct/HTTP or P2P streams from any title page to watch offline anytime."
              : `${completedCount} ready offline · ${formatBytes(storedBytes)} stored locally${
                  totalSpeedBps > 0 ? ` · ${formatSpeed(totalSpeedBps)}` : ""
                }`}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded-full bg-white/[0.06] p-1">
            {(
              [
                { id: "all", label: "All" },
                { id: "active", label: "Active & Paused" },
                { id: "completed", label: "Ready Offline" },
              ] as const
            ).map((opt) => (
              <button
                key={opt.id}
                type="button"
                onClick={() => setFilter(opt.id)}
                className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                  filter === opt.id
                    ? "bg-white text-[#08090C]"
                    : "text-white/70 hover:text-white"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>

          <button
            type="button"
            onClick={() => void handleOpenFolder()}
            className="rounded-full bg-white/[0.08] px-4 py-2 text-xs font-medium text-white/85 transition hover:bg-white/[0.16]"
            title={snapshot?.downloadsDir ?? "Open Downloads Folder"}
          >
            Open Folder ↗
          </button>
        </div>
      </div>

      {/* Disk Storage & Bulk Controls Bar */}
      {totalCount > 0 && (
        <div className="apple-glass flex flex-wrap items-center justify-between gap-4 rounded-2xl px-5 py-4">
          <div className="min-w-[220px] flex-1 space-y-1.5">
            <div className="flex items-center justify-between text-xs">
              <span className="font-medium text-white/80">Local Offline Storage</span>
              <span className="font-mono text-white/60">
                {formatBytes(storedBytes)}
                {totalExpectedBytes > storedBytes
                  ? ` / ${formatBytes(totalExpectedBytes)} queued`
                  : ""}
              </span>
            </div>
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-white/[0.08]">
              <div
                className="h-full rounded-full bg-gradient-to-r from-[#0A84FF] to-emerald-400 transition-all duration-300"
                style={{ width: `${Math.max(storagePct, storedBytes > 0 ? 4 : 0)}%` }}
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {activeCount > 0 && (
              <button
                type="button"
                disabled={bulkBusy}
                onClick={() => void handleBulkPause()}
                className="rounded-full bg-white/[0.09] px-3.5 py-1.5 text-xs font-medium text-white/90 transition hover:bg-white/[0.18] disabled:opacity-50"
              >
                Pause All ({activeCount})
              </button>
            )}
            {pausedOrFailedCount > 0 && (
              <button
                type="button"
                disabled={bulkBusy}
                onClick={() => void handleBulkResume()}
                className="rounded-full bg-[#0A84FF]/25 px-3.5 py-1.5 text-xs font-semibold text-[#8CC8FF] transition hover:bg-[#0A84FF]/40 disabled:opacity-50"
              >
                Resume All ({pausedOrFailedCount})
              </button>
            )}
            {completedCount > 0 && (
              <button
                type="button"
                disabled={bulkBusy}
                onClick={() => void handleClearCompleted()}
                className="rounded-full bg-white/[0.06] px-3.5 py-1.5 text-xs font-medium text-white/65 transition hover:bg-red-500/20 hover:text-red-200 disabled:opacity-50"
              >
                Clear Completed
              </button>
            )}
          </div>
        </div>
      )}

      {error && (
        <div className="rounded-2xl border border-red-500/30 bg-red-950/30 px-4 py-3 text-xs text-red-200">
          {error}
        </div>
      )}

      {loading ? (
        <div className="space-y-3">
          {Array.from({ length: 3 }).map((_, idx) => (
            <div key={idx} className="h-24 animate-pulse rounded-2xl bg-white/[0.04]" />
          ))}
        </div>
      ) : filteredItems.length === 0 ? (
        <div className="apple-glass rounded-3xl px-8 py-14 text-center">
          <p className="text-base font-semibold text-white">No downloads here yet</p>
          <p className="mt-1.5 text-xs text-white/55">
            Open any movie or episode and click <span className="text-white/85">Save Offline</span> on a stream card.
          </p>
        </div>
      ) : (
        <div className="space-y-3">
          {filteredItems.map((item) => {
            const pct =
              item.total_bytes && item.total_bytes > 0
                ? Math.min(100, (item.bytes_downloaded / item.total_bytes) * 100)
                : item.status === "completed"
                  ? 100
                  : 0;
            const isBusy = busyId === item.id;
            return (
              <div
                key={item.id}
                className="flex flex-wrap items-center justify-between gap-4 rounded-2xl bg-white/[0.04] p-4 ring-1 ring-white/[0.08]"
              >
                <div className="flex min-w-0 flex-1 items-center gap-4">
                  <div className="h-20 w-14 shrink-0 overflow-hidden rounded-xl bg-white/[0.06]">
                    {optimizeImageUrl(item.poster ?? item.backdrop, "poster") ? (
                      <img
                        src={optimizeImageUrl(item.poster ?? item.backdrop, "poster")!}
                        alt={item.title}
                        loading="lazy"
                        className="h-full w-full object-cover"
                      />
                    ) : (
                      <div className="flex h-full w-full items-center justify-center text-[10px] font-semibold uppercase text-white/30">
                        Nuvio
                      </div>
                    )}
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2">
                      <p className="truncate text-sm font-semibold text-white">{item.title}</p>
                      {item.season_number !== null && item.episode_number !== null && (
                        <span className="rounded-full bg-white/[0.08] px-2 py-0.5 font-mono text-[10px] text-white/80">
                          S{String(item.season_number).padStart(2, "0")}E
                          {String(item.episode_number).padStart(2, "0")}
                        </span>
                      )}
                      <span
                        className={`rounded-full px-2.5 py-0.5 text-[10px] font-semibold uppercase tracking-wider ${statusPillClasses(item.status)}`}
                      >
                        {item.status}
                      </span>
                      <span className="rounded-full bg-white/[0.06] px-2 py-0.5 text-[10px] uppercase text-white/55">
                        {item.source_kind}
                      </span>
                    </div>

                    <p className="mt-1 truncate text-xs text-white/55">
                      {item.episode_title ? `${item.episode_title} · ` : ""}
                      {item.file_name}
                    </p>

                    <div className="mt-2.5 flex items-center gap-3">
                      <div className="h-1.5 flex-1 overflow-hidden rounded-full bg-white/[0.08]">
                        <div
                          className={`h-full rounded-full transition-all duration-300 ${
                            item.status === "completed"
                              ? "bg-emerald-400"
                              : item.status === "failed"
                                ? "bg-red-400"
                                : "bg-[#0A84FF]"
                          }`}
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                      <span className="shrink-0 font-mono text-[11px] text-white/70">
                        {formatBytes(item.bytes_downloaded)}
                        {item.total_bytes ? ` / ${formatBytes(item.total_bytes)}` : ""}
                        {item.total_bytes ? ` (${pct.toFixed(0)}%)` : ""}
                        {item.status === "downloading" && formatSpeed(speedMap[item.id])
                          ? ` · ${formatSpeed(speedMap[item.id])}`
                          : ""}
                        {item.status === "downloading" &&
                        item.total_bytes &&
                        formatEta(item.total_bytes - item.bytes_downloaded, speedMap[item.id])
                          ? ` · ${formatEta(item.total_bytes - item.bytes_downloaded, speedMap[item.id])}`
                          : ""}
                      </span>
                    </div>

                    {item.error && (
                      <p className="mt-1 text-[11px] text-red-300">{item.error}</p>
                    )}
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-2">
                  {item.status === "completed" ? (
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => void handlePlayOffline(item)}
                      className="apple-pill-cta rounded-full px-4 py-1.5 text-xs font-semibold disabled:opacity-50"
                    >
                      Play Offline
                    </button>
                  ) : item.status === "downloading" || item.status === "queued" ? (
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => void handlePause(item.id)}
                      className="rounded-full bg-white/[0.1] px-4 py-1.5 text-xs font-medium text-white hover:bg-white/[0.18] disabled:opacity-50"
                    >
                      Pause
                    </button>
                  ) : (
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => void handleResume(item.id)}
                      className="rounded-full bg-[#0A84FF]/25 px-4 py-1.5 text-xs font-semibold text-[#8CC8FF] hover:bg-[#0A84FF]/40 disabled:opacity-50"
                    >
                      {item.status === "failed" ? "Retry" : "Resume"}
                    </button>
                  )}

                  {confirmRemoveId === item.id ? (
                    <div className="flex items-center gap-1.5">
                      <button
                        type="button"
                        disabled={isBusy}
                        onClick={() => void handleRemove(item.id)}
                        className="rounded-full bg-red-500 px-3 py-1.5 text-xs font-semibold text-white hover:bg-red-400 disabled:opacity-50"
                      >
                        Confirm
                      </button>
                      <button
                        type="button"
                        onClick={() => setConfirmRemoveId(null)}
                        className="rounded-full bg-white/[0.08] px-3 py-1.5 text-xs font-medium text-white/75 hover:bg-white/[0.16] hover:text-white"
                      >
                        Cancel
                      </button>
                    </div>
                  ) : (
                    <button
                      type="button"
                      disabled={isBusy}
                      onClick={() => setConfirmRemoveId(item.id)}
                      className="rounded-full bg-white/[0.06] px-3.5 py-1.5 text-xs font-medium text-white/70 hover:bg-red-500/20 hover:text-red-200 disabled:opacity-50"
                    >
                      Remove
                    </button>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

export default DownloadsView;
