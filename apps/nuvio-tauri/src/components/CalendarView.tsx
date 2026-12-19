import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { CalendarEpisodeItem } from "../types/stremio";
import { useSpatialNav } from "../hooks/useSpatialNav";
import { optimizeImageUrl } from "../utils/imageUrl";

interface CalendarViewProps {
  embedded?: boolean;
  onOpenDetail: (mediaType: string, id: string) => void;
}

function formatDayBadge(epochMs: number): string {
  const now = new Date();
  const startToday = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  const target = new Date(epochMs);
  const startTarget = new Date(
    target.getFullYear(),
    target.getMonth(),
    target.getDate()
  ).getTime();
  const diffDays = Math.round((startTarget - startToday) / 86_400_000);
  if (diffDays === 0) return "Today";
  if (diffDays === 1) return "Tomorrow";
  if (diffDays === -1) return "Yesterday";
  if (diffDays > 1) return `In ${diffDays}d`;
  return `${Math.abs(diffDays)}d ago`;
}

function formatAirDate(rawIso: string, epochMs: number): string {
  const d = new Date(epochMs);
  if (Number.isNaN(d.getTime())) return rawIso.slice(0, 10);
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" });
}

function CalendarSection({
  title,
  items,
  onOpenDetail,
}: {
  title: string;
  items: CalendarEpisodeItem[];
  onOpenDetail: (mediaType: string, id: string) => void;
}) {
  if (items.length === 0) return null;
  return (
    <section className="space-y-3">
      <h2 className="text-lg font-semibold tracking-tight text-white">{title}</h2>
      <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
        {items.map((ep) => {
          const thumb = optimizeImageUrl(ep.thumbnail ?? ep.series_poster, "still");
          const poster = optimizeImageUrl(ep.series_poster, "poster");
          return (
            <button
              key={`${ep.content_id}:${ep.video_id}`}
              type="button"
              data-focusable="true"
              onClick={() => onOpenDetail(ep.content_type, ep.content_id)}
              className="group flex overflow-hidden rounded-2xl bg-white/[0.04] text-left ring-1 ring-white/[0.08] transition hover:bg-white/[0.09] focus:outline-none focus-visible:ring-2 focus-visible:ring-white"
            >
              <div className="relative aspect-video w-36 shrink-0 overflow-hidden bg-white/[0.06]">
                {thumb ? (
                  <img
                    src={thumb}
                    alt={ep.series_title}
                    loading="lazy"
                    decoding="async"
                    className="h-full w-full object-cover transition duration-300 group-hover:scale-105"
                  />
                ) : poster ? (
                  <img
                    src={poster}
                    alt={ep.series_title}
                    loading="lazy"
                    decoding="async"
                    className="h-full w-full object-cover"
                  />
                ) : null}
                <span className="absolute top-2 left-2 rounded-full bg-black/75 px-2 py-0.5 text-[10px] font-semibold text-white backdrop-blur-md">
                  {formatDayBadge(ep.released_epoch_ms)}
                </span>
              </div>
              <div className="flex min-w-0 flex-1 flex-col justify-between p-3.5">
                <div className="min-w-0">
                  <p className="truncate text-xs font-semibold text-white">
                    {ep.series_title}
                  </p>
                  <p className="mt-0.5 truncate text-[11px] font-medium text-[#8CC8FF]">
                    S{ep.season_number}E{ep.episode_number} · {ep.episode_title}
                  </p>
                </div>
                <p className="mt-2 text-[11px] text-white/50">
                  {formatAirDate(ep.released_iso, ep.released_epoch_ms)}
                </p>
              </div>
            </button>
          );
        })}
      </div>
    </section>
  );
}

export function CalendarView({ embedded = false, onOpenDetail }: CalendarViewProps) {
  const [items, setItems] = useState<CalendarEpisodeItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);

  useSpatialNav({ enabled: true, containerRef });

  const loadCalendar = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const res = await invoke<CalendarEpisodeItem[]>("calendar_upcoming");
      setItems(res);
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to load release calendar");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadCalendar();
  }, [loadCalendar]);

  const formatLocalIso = (d: Date) =>
    `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(
      d.getDate()
    ).padStart(2, "0")}`;

  const todayIso = formatLocalIso(new Date());

  const episodeIsoDate = (ep: CalendarEpisodeItem) => {
    const raw = ep.released_iso?.trim();
    if (raw && /^\d{4}-\d{2}-\d{2}$/.test(raw)) {
      return raw;
    }
    const parsed = new Date(raw || ep.released_epoch_ms);
    if (!Number.isNaN(parsed.getTime())) {
      return formatLocalIso(parsed);
    }
    return formatLocalIso(new Date(ep.released_epoch_ms));
  };

  const todayItems = items.filter((e) => episodeIsoDate(e) === todayIso);
  const upcomingItems = items.filter((e) => episodeIsoDate(e) > todayIso);
  const recentItems = [...items]
    .filter((e) => episodeIsoDate(e) < todayIso)
    .sort((a, b) => b.released_epoch_ms - a.released_epoch_ms);

  return (
    <div
      ref={containerRef}
      className={embedded ? "space-y-8" : "space-y-8 px-10 pt-16 pb-16"}
    >
      <div className="flex flex-wrap items-end justify-between gap-4">
        {embedded ? (
          <p className="text-xs text-white/55">
            Recently aired and upcoming episodes across series in your Library &amp; Continue Watching.
          </p>
        ) : (
          <div>
            <h1 className="text-3xl font-bold tracking-tight text-white">Upcoming Calendar</h1>
            <p className="mt-1 text-xs text-white/55">
              Recently aired and upcoming episodes across series in your Library &amp; Continue Watching.
            </p>
          </div>
        )}
        <button
          type="button"
          onClick={() => void loadCalendar()}
          disabled={loading}
          className="apple-glass rounded-full px-4 py-1.5 text-xs font-medium text-white/85 transition hover:bg-white/[0.16] disabled:opacity-50"
        >
          {loading ? "Refreshing..." : "Refresh Schedule"}
        </button>
      </div>

      {error && (
        <p className="rounded-2xl border border-red-500/30 bg-red-950/25 px-5 py-3 text-xs text-red-200">
          {error}
        </p>
      )}

      {loading ? (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 lg:grid-cols-3">
          {Array.from({ length: 6 }).map((_, i) => (
            <div key={i} className="h-24 animate-pulse rounded-2xl bg-white/[0.05]" />
          ))}
        </div>
      ) : items.length === 0 ? (
        <div className="apple-glass rounded-2xl p-10 text-center text-sm text-white/55">
          No upcoming or recently aired episodes found for your saved series yet. Add ongoing shows to your Library to populate your airing calendar.
        </div>
      ) : (
        <div className="space-y-8">
          <CalendarSection title="Airing Today" items={todayItems} onOpenDetail={onOpenDetail} />
          <CalendarSection
            title="Upcoming Episodes"
            items={upcomingItems}
            onOpenDetail={onOpenDetail}
          />
          <CalendarSection
            title="Recently Aired (Past 14 Days)"
            items={recentItems}
            onOpenDetail={onOpenDetail}
          />
        </div>
      )}
    </div>
  );
}
