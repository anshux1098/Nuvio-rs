import { useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LibraryItem, LibraryItemInput, LibraryToggleResult } from "../types/stremio";
import { useParallaxTilt } from "../hooks/useParallaxTilt";
import { useSpatialNav } from "../hooks/useSpatialNav";
import { optimizeImageUrl } from "../utils/imageUrl";

interface LibraryCardProps {
  item: LibraryItem;
  onOpenDetail: (mediaType: string, id: string) => void;
  onRemove: (item: LibraryItem) => void;
}

function LibraryCard({ item, onOpenDetail, onRemove }: LibraryCardProps) {
  const { cardRef, onPointerEnter, onPointerMove, onPointerLeave } =
    useParallaxTilt<HTMLDivElement>();
  const posterUrl = optimizeImageUrl(item.poster, "poster");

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

type LibraryFilterType = "all" | "movie" | "series" | "unwatched";
type LibrarySortMode = "recent" | "title" | "rating";

interface LibraryViewProps {
  items: LibraryItem[];
  watchedKeys?: string[];
  onOpenDetail: (mediaType: string, id: string) => void;
  onLibraryChanged: () => void;
}

export function LibraryView({
  items,
  watchedKeys = [],
  onOpenDetail,
  onLibraryChanged,
}: LibraryViewProps) {
  const [filterType, setFilterType] = useState<LibraryFilterType>("all");
  const [sortBy, setSortBy] = useState<LibrarySortMode>("recent");
  const [error, setError] = useState<string | null>(null);
  const libraryContainerRef = useRef<HTMLDivElement | null>(null);

  useSpatialNav({ enabled: true, containerRef: libraryContainerRef });

  const filtered = items
    .filter((item) => {
      if (filterType === "all") return true;
      if (filterType === "unwatched") {
        const prefix = `${item.content_id}_`;
        return !watchedKeys.some((k) => k === item.content_id || k.startsWith(prefix));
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

  return (
    <div ref={libraryContainerRef} className="space-y-8 px-10 pt-16 pb-16">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold tracking-tight text-white">Library</h1>
          <p className="mt-1 text-xs text-white/55">
            Saved movies and series for the active profile.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <div className="flex gap-1 rounded-full border border-white/[0.1] bg-white/[0.05] p-1">
            {(["all", "movie", "series", "unwatched"] as const).map((tab) => (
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
        </div>
      </div>

      {error && (
        <p className="rounded-2xl border border-red-500/30 bg-red-950/25 px-5 py-3 text-xs text-red-200">
          {error}
        </p>
      )}

      {filtered.length === 0 ? (
        <div className="apple-glass rounded-2xl p-10 text-center text-sm text-white/55">
          Your library is empty. Open any title and click &ldquo;Add to Library&rdquo;.
        </div>
      ) : (
        <div className="grid grid-cols-2 gap-6 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6">
          {filtered.map((item) => (
            <LibraryCard
              key={item.item_key}
              item={item}
              onOpenDetail={onOpenDetail}
              onRemove={(entry) => void handleRemove(entry)}
            />
          ))}
        </div>
      )}
    </div>
  );
}
