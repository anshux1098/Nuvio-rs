import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CalendarView } from "./CalendarView";
import type {
  LibraryItem,
  LibraryItemInput,
  LibraryToggleResult,
  LocalMediaPlayResult,
  PlayerLaunchTarget,
  WatchProgressEntry,
} from "../types/stremio";
import { useParallaxTilt } from "../hooks/useParallaxTilt";
import { useSpatialNav } from "../hooks/useSpatialNav";
import { optimizeImageUrl } from "../utils/imageUrl";

function isLibraryItemWatched(item: LibraryItem, watchedKeys: string[]): boolean {
  const isSeries = ["series", "tv", "anime"].includes(item.content_type.toLowerCase());
  if (isSeries) {
    const prefix = `${item.content_id}_s`;
    return watchedKeys.some((k) => k === item.content_id || k.startsWith(prefix));
  }
  return watchedKeys.includes(item.content_id);
}

interface LibraryCardProps {
  item: LibraryItem;
  isWatched?: boolean;
  progressEntry?: WatchProgressEntry;
  onOpenDetail: (mediaType: string, id: string) => void;
  onRemove: (item: LibraryItem) => void;
}

function LibraryCard({
  item,
  isWatched = false,
  progressEntry,
  onOpenDetail,
  onRemove,
}: LibraryCardProps) {
  const { cardRef, onPointerEnter, onPointerMove, onPointerLeave } =
    useParallaxTilt<HTMLDivElement>();
  const posterUrl = optimizeImageUrl(item.poster, "poster");
  const showProgressBar = !isWatched && progressEntry && progressEntry.progress_percent > 0;

  return (
    <div className="flex flex-col">
      <button
        type="button"
        data-focusable="true"
        onClick={() => onOpenDetail(item.content_type, item.content_id)}
        onPointerEnter={onPointerEnter}
        onPointerMove={onPointerMove}
        onPointerLeave={onPointerLeave}
        className="group w-full text-left focus:outline-none"
      >
        <div
          ref={cardRef}
          className="tvos-card relative aspect-[2/3] w-full overflow-hidden rounded-2xl bg-white/[0.06] ring-1 ring-white/[0.1]"
        >
          {posterUrl ? (
            <img
              src={posterUrl}
              alt={item.name}
              loading="lazy"
              decoding="async"
              className="h-full w-full object-cover"
            />
          ) : (
            <div className="flex h-full items-center justify-center p-3 text-center text-xs text-white/45">
              {item.name}
            </div>
          )}
          <div className="tvos-card-glare pointer-events-none absolute inset-0 rounded-2xl" />
          {isWatched && (
            <span className="pointer-events-none absolute top-2 right-2 rounded-full bg-emerald-500/90 px-2 py-0.5 text-[10px] font-semibold text-white shadow">
              ✓ Watched
            </span>
          )}
          {showProgressBar && progressEntry && (
            <>
              <span className="pointer-events-none absolute top-2 right-2 rounded-full bg-black/75 px-2 py-0.5 font-mono text-[10px] font-medium text-white/95 backdrop-blur-md">
                {progressEntry.season_number != null && progressEntry.episode_number != null
                  ? `S${progressEntry.season_number}E${progressEntry.episode_number}`
                  : `${Math.round(progressEntry.progress_percent)}%`}
              </span>
              <div className="absolute inset-x-0 bottom-0 h-[3px] bg-white/20">
                <div
                  className="h-full bg-[#0A84FF]"
                  style={{ width: `${Math.min(100, Math.max(4, progressEntry.progress_percent))}%` }}
                />
              </div>
            </>
          )}
        </div>
      </button>
      <div className="mt-2.5 flex items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="truncate text-[13px] font-medium text-[#F5F5F7]">{item.name}</p>
          <p className="truncate text-[12px] text-white/50">
            {[item.release_info, item.content_type].filter(Boolean).join(" · ")}
          </p>
        </div>
        <button
          type="button"
          onClick={() => onRemove(item)}
          className="shrink-0 rounded-full bg-white/[0.07] px-2 py-0.5 text-[10px] text-white/55 transition hover:bg-red-500/20 hover:text-red-300"
        >
          Remove
        </button>
      </div>
    </div>
  );
}

export type LibraryFilterType = "all" | "movie" | "series" | "unwatched" | "watched";
type LibrarySortMode = "recent" | "title" | "rating";
type LibrarySubTab = "watchlist" | "calendar";

interface LibraryViewProps {
  items: LibraryItem[];
  watchedKeys?: string[];
  continueWatching?: WatchProgressEntry[];
  initialSubTab?: LibrarySubTab;
  initialFilter?: LibraryFilterType;
  filterNonce?: number;
  onSubTabChange?: (tab: LibrarySubTab) => void;
  onOpenDetail: (mediaType: string, id: string) => void;
  onLibraryChanged: () => void;
  onPlayTarget?: (target: PlayerLaunchTarget) => void;
}

export function LibraryView({
  items,
  watchedKeys = [],
  continueWatching = [],
  initialSubTab = "watchlist",
  initialFilter = "all",
  filterNonce = 0,
  onSubTabChange,
  onOpenDetail,
  onLibraryChanged,
  onPlayTarget,
}: LibraryViewProps) {
  const [subTab, setSubTab] = useState<LibrarySubTab>(initialSubTab);
  const [filterType, setFilterType] = useState<LibraryFilterType>(initialFilter);
  const [sortBy, setSortBy] = useState<LibrarySortMode>("recent");
  const [showOpenMedia, setShowOpenMedia] = useState(false);
  const [openInput, setOpenInput] = useState("");
  const [openAuthUser, setOpenAuthUser] = useState("");
  const [openAuthPass, setOpenAuthPass] = useState("");
  const [openingMedia, setOpeningMedia] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const libraryContainerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);

  useEffect(() => {
    if (filterNonce > 0) {
      setFilterType(initialFilter);
      setSubTab("watchlist");
    }
  }, [initialFilter, filterNonce]);

  const selectSubTab = (next: LibrarySubTab) => {
    setSubTab(next);
    onSubTabChange?.(next);
  };

  useSpatialNav({ enabled: subTab === "watchlist", containerRef: libraryContainerRef });

  const filtered = items
    .filter((item) => {
      if (filterType === "all") return true;
      if (filterType === "unwatched") {
        return !isLibraryItemWatched(item, watchedKeys);
      }
      if (filterType === "watched") {
        return isLibraryItemWatched(item, watchedKeys);
      }
      if (filterType === "series") {
        return ["series", "tv", "anime"].includes(item.content_type.toLowerCase());
      }
      return item.content_type.toLowerCase() === filterType;
    })
    .sort((a, b) => {
      if (sortBy === "title") {
        return a.name.localeCompare(b.name);
      }
      if (sortBy === "rating") {
        const ra = Number.parseFloat(a.imdb_rating ?? "0") || 0;
        const rb = Number.parseFloat(b.imdb_rating ?? "0") || 0;
        return rb - ra || a.name.localeCompare(b.name);
      }
      return b.saved_at_epoch_ms - a.saved_at_epoch_ms;
    });

  const handleRemove = async (item: LibraryItem) => {
    setError(null);
    const payload: LibraryItemInput = {
      content_id: item.content_id,
      content_type: item.content_type,
      name: item.name,
      poster: item.poster,
      banner: item.banner,
      logo: item.logo,
      description: item.description,
      release_info: item.release_info,
      imdb_rating: item.imdb_rating,
      genres: item.genres,
      addon_base_url: item.addon_base_url,
      saved_at_epoch_ms: null,
    };
    try {
      await invoke<LibraryToggleResult>("library_toggle", { item: payload });
      onLibraryChanged();
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to update library");
    }
  };

  const handleOpenExternalSource = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!onPlayTarget) return;
    const raw = openInput.trim().replace(/^"(.*)"$/, "$1");
    if (!raw) return;
    setError(null);
    setOpeningMedia(true);
    try {
      if (/^https?:\/\//i.test(raw)) {
        let headers: Record<string, string> | null = null;
        if (openAuthUser.trim() || openAuthPass.trim()) {
          const rawCreds = `${openAuthUser}:${openAuthPass}`;
          const bytes = new TextEncoder().encode(rawCreds);
          let binary = "";
          bytes.forEach((b) => {
            binary += String.fromCharCode(b);
          });
          const token = btoa(binary);
          headers = { Authorization: `Basic ${token}` };
        }
        const fileName = raw.split("/").pop()?.split("?")[0] || "Network Stream";
        let decodedTitle = fileName;
        try {
          decodedTitle = decodeURIComponent(fileName);
        } catch {
          decodedTitle = fileName;
        }
        onPlayTarget({
          url: raw,
          headers,
          title: decodedTitle,
          subtitle: "Network / WebDAV Stream",
          contentId: "",
          contentType: "movie",
          videoId: "",
          poster: null,
          backdrop: null,
          seasonNumber: null,
          episodeNumber: null,
          episodeTitle: null,
          resumePositionMs: 0,
        });
      } else {
        const res = await invoke<LocalMediaPlayResult>("local_media_register_file", {
          path: raw,
        });
        onPlayTarget({
          url: res.stream_url,
          title: res.parsed_title || res.file_name,
          subtitle:
            res.season_number != null && res.episode_number != null
              ? `S${res.season_number}E${res.episode_number} · Local File`
              : res.file_name,
          contentId: "",
          contentType: res.season_number != null ? "series" : "movie",
          videoId: "",
          localSessionId: res.session_id,
          poster: null,
          backdrop: null,
          seasonNumber: res.season_number,
          episodeNumber: res.episode_number,
          episodeTitle: null,
          resumePositionMs: 0,
        });
      }
      setShowOpenMedia(false);
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to open local file or network URL");
    } finally {
      setOpeningMedia(false);
    }
  };

  return (
    <div ref={libraryContainerRef} className="space-y-8 px-10 pt-16 pb-16">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div className="space-y-3">
          <div>
            <h1 className="text-3xl font-bold tracking-tight text-white">Library</h1>
            <p className="mt-1 text-xs text-white/55">
              {subTab === "watchlist"
                ? "Saved movies and series for the active profile."
                : "Upcoming airing episodes for your saved shows."}
            </p>
          </div>
          <div className="inline-flex gap-1 rounded-full border border-white/[0.1] bg-white/[0.05] p-1">
            {(
              [
                { id: "watchlist", label: "Watchlist" },
                { id: "calendar", label: "Airing Schedule" },
              ] as const
            ).map((tab) => (
              <button
                key={tab.id}
                type="button"
                aria-pressed={subTab === tab.id}
                onClick={() => selectSubTab(tab.id)}
                className={`rounded-full px-4 py-1 text-xs font-medium transition ${
                  subTab === tab.id
                    ? "bg-white text-[#08090C]"
                    : "text-white/65 hover:text-white"
                }`}
              >
                {tab.label}
              </button>
            ))}
          </div>
        </div>
        {subTab === "watchlist" && (
        <div className="flex flex-wrap items-center gap-3">
          <div className="flex gap-1 rounded-full border border-white/[0.1] bg-white/[0.05] p-1">
            {(["all", "movie", "series", "unwatched", "watched"] as const).map((tab) => (
              <button
                key={tab}
                type="button"
                onClick={() => setFilterType(tab)}
                className={`rounded-full px-3.5 py-1 text-xs font-medium capitalize transition ${
                  filterType === tab
                    ? "bg-white text-[#08090C]"
                    : "text-white/65 hover:text-white"
                }`}
              >
                {tab}
              </button>
            ))}
          </div>

          <div className="flex gap-1 rounded-full border border-white/[0.1] bg-white/[0.05] p-1">
            {(
              [
                { id: "recent", label: "Recent" },
                { id: "title", label: "A–Z" },
                { id: "rating", label: "Rating" },
              ] as const
            ).map((opt) => (
              <button
                key={opt.id}
                type="button"
                onClick={() => setSortBy(opt.id)}
                className={`rounded-full px-3 py-1 text-xs font-medium transition ${
                  sortBy === opt.id
                    ? "bg-[#0A84FF] text-white"
                    : "text-white/65 hover:text-white"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>

          {onPlayTarget && (
            <button
              type="button"
              onClick={() => setShowOpenMedia((prev) => !prev)}
              className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                showOpenMedia
                  ? "bg-white text-[#08090C]"
                  : "apple-glass text-white/85 hover:bg-white/[0.16]"
              }`}
            >
              Open File / WebDAV
            </button>
          )}
        </div>
        )}
      </div>

      {subTab === "calendar" ? (
        <CalendarView embedded onOpenDetail={onOpenDetail} />
      ) : (
        <>

      {showOpenMedia && onPlayTarget && (
        <form
          onSubmit={(e) => void handleOpenExternalSource(e)}
          className="apple-glass space-y-3 rounded-2xl p-5"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <p className="text-xs font-semibold text-white">
                Play Local File or WebDAV / HTTP Stream
              </p>
              <p className="text-[11px] text-white/55">
                Paste a local file path, paste an HTTP/WebDAV video link, or drag &amp; drop a video anywhere onto Nuvio.
              </p>
            </div>
          </div>
          <div className="flex flex-wrap gap-2.5">
            <input
              type="text"
              value={openInput}
              onChange={(e) => setOpenInput(e.target.value)}
              placeholder="C:\Videos\Movie.mkv  or  https://webdav.example.com/movie.mkv"
              className="min-w-[280px] flex-1 rounded-xl border border-white/[0.12] bg-[#08090C] px-3.5 py-2 font-mono text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
            />
            <button
              type="submit"
              disabled={openingMedia || !openInput.trim()}
              className="apple-pill-cta rounded-full px-5 py-2 text-xs font-semibold disabled:opacity-50"
            >
              {openingMedia ? "Opening..." : "Play"}
            </button>
          </div>
          {/^https?:\/\//i.test(openInput.trim()) && (
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <input
                type="text"
                value={openAuthUser}
                onChange={(e) => setOpenAuthUser(e.target.value)}
                placeholder="WebDAV Username (optional)"
                className="rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-1.5 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
              />
              <input
                type="password"
                value={openAuthPass}
                onChange={(e) => setOpenAuthPass(e.target.value)}
                placeholder="WebDAV Password (optional)"
                className="rounded-xl border border-white/[0.1] bg-[#08090C] px-3 py-1.5 text-xs text-white placeholder-white/35 outline-none focus:border-[#0A84FF]"
              />
            </div>
          )}
        </form>
      )}

      {error && (
        <p className="rounded-2xl border border-red-500/30 bg-red-950/25 px-5 py-3 text-xs text-red-200">
          {error}
        </p>
      )}

      {filtered.length === 0 ? (
        <div className="apple-glass rounded-2xl p-10 text-center text-sm text-white/55">
          {items.length === 0
            ? 'Your library is empty. Open any title and click "Add to Library", or finish watching a movie/show to auto-add it under Watched.'
            : filterType === "watched"
              ? "Nothing marked as watched yet. Titles reaching 90% completion or marked watched appear here."
              : "No saved items match the active filter."}
        </div>
      ) : (
        <div className="grid grid-cols-2 gap-6 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6">
          {filtered.map((item) => {
            const watched = isLibraryItemWatched(item, watchedKeys);
            const progressEntry = continueWatching.find(
              (cw) => cw.content_id === item.content_id
            );
            return (
              <LibraryCard
                key={item.item_key}
                item={item}
                isWatched={watched}
                progressEntry={progressEntry}
                onOpenDetail={onOpenDetail}
                onRemove={(entry) => void handleRemove(entry)}
              />
            );
          })}
        </div>
      )}
        </>
      )}
    </div>
  );
}
