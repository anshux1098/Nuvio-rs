import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LibraryItem, LibraryItemInput, LibraryToggleResult } from "../types/stremio";

interface LibraryViewProps {
  items: LibraryItem[];
  onOpenDetail: (mediaType: string, id: string) => void;
  onLibraryChanged: () => void;
}

export function LibraryView({ items, onOpenDetail, onLibraryChanged }: LibraryViewProps) {
  const [filterType, setFilterType] = useState<"all" | "movie" | "series">("all");

  const filtered = items.filter((item) =>
    filterType === "all" ? true : item.content_type.toLowerCase() === filterType
  );

  const handleRemove = async (item: LibraryItem) => {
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
    await invoke<LibraryToggleResult>("library_toggle", { item: payload });
    onLibraryChanged();
  };

  return (
    <div className="space-y-6 pb-12">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-2xl font-bold text-white">Library</h1>
          <p className="mt-1 text-xs text-neutral-400">
            Bookmarked movies and series for the active profile.
          </p>
        </div>
        <div className="flex gap-2">
          {(["all", "movie", "series"] as const).map((tab) => (
            <button
              key={tab}
              type="button"
              onClick={() => setFilterType(tab)}
              className={`rounded-lg px-3 py-1.5 text-xs font-medium capitalize transition ${
                filterType === tab
                  ? "bg-sky-500 text-neutral-950"
                  : "border border-white/10 bg-white/[0.04] text-neutral-300 hover:bg-white/10"
              }`}
            >
              {tab}
            </button>
          ))}
        </div>
      </div>

      {filtered.length === 0 ? (
        <div className="rounded-xl border border-white/10 bg-white/[0.03] p-8 text-center text-sm text-neutral-400">
          Your library is empty. Open any title and click "Add to Library".
        </div>
      ) : (
        <div className="grid grid-cols-2 gap-4 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6">
          {filtered.map((item) => (
            <div key={item.item_key} className="group flex flex-col">
              <button
                type="button"
                onClick={() => onOpenDetail(item.content_type, item.content_id)}
                className="relative aspect-[2/3] w-full overflow-hidden rounded-xl border border-white/10 bg-white/5 text-left transition hover:border-sky-400/60"
              >
                {item.poster ? (
                  <img
                    src={item.poster}
                    alt={item.name}
                    className="h-full w-full object-cover"
                  />
                ) : (
                  <div className="flex h-full items-center justify-center p-3 text-center text-xs text-neutral-500">
                    {item.name}
                  </div>
                )}
              </button>
              <div className="mt-2 flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <p className="truncate text-xs font-medium text-white">{item.name}</p>
                  <p className="truncate text-[11px] text-neutral-500">
                    {[item.release_info, item.content_type].filter(Boolean).join(" · ")}
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => void handleRemove(item)}
                  className="shrink-0 rounded border border-white/10 px-1.5 py-0.5 text-[10px] text-neutral-400 hover:border-red-400/50 hover:text-red-300"
                >
                  Remove
                </button>
              </div>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
