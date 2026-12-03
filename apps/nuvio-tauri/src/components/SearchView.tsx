import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { SearchAddonGroup } from "../types/stremio";
import { PosterCard } from "./PosterCard";

interface SearchViewProps {
  onOpenDetail: (mediaType: string, id: string) => void;
}

export function SearchView({ onOpenDetail }: SearchViewProps) {
  const [query, setQuery] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [groups, setGroups] = useState<SearchAddonGroup[]>([]);

  useEffect(() => {
    const trimmed = query.trim();
    if (!trimmed) {
      setGroups([]);
      setLoading(false);
      setError(null);
      return;
    }

    let cancelled = false;
    setLoading(true);
    const timer = window.setTimeout(() => {
      invoke<SearchAddonGroup[]>("search_addons", { query: trimmed })
        .then((res) => {
          if (cancelled) return;
          setGroups(res);
          setError(null);
        })
        .catch((err) => {
          if (cancelled) return;
          setError(typeof err === "string" ? err : "Search failed");
        })
        .finally(() => {
          if (!cancelled) setLoading(false);
        });
    }, 350);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [query]);

  return (
    <div className="space-y-6 pb-12">
      <div>
        <h1 className="text-2xl font-bold text-white">Search</h1>
        <p className="mt-1 text-xs text-neutral-400">
          Queries all enabled Stremio search catalogs in parallel.
        </p>
        <input
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Search movies, series, anime..."
          autoFocus
          className="mt-4 w-full max-w-xl rounded-xl border border-white/15 bg-white/[0.04] px-4 py-2.5 text-sm text-white placeholder-neutral-500 outline-none focus:border-sky-400"
        />
      </div>

      {error && (
        <p className="rounded-lg border border-red-500/40 bg-red-950/40 px-4 py-2 text-xs text-red-200">
          {error}
        </p>
      )}

      {loading && (
        <div className="grid grid-cols-2 gap-4 sm:grid-cols-4 md:grid-cols-6">
          {Array.from({ length: 6 }).map((_, idx) => (
            <div
              key={idx}
              className="aspect-[2/3] animate-pulse rounded-xl bg-white/[0.05]"
            />
          ))}
        </div>
      )}

      {!loading && query.trim() !== "" && groups.length === 0 && !error && (
        <p className="text-sm text-neutral-400">No results found for "{query.trim()}".</p>
      )}

      {groups.map((group) => (
        <section key={`${group.addon_id}:${group.media_type}:${group.catalog_id}`}>
          <div className="mb-3 flex items-baseline justify-between">
            <h2 className="text-base font-semibold text-white">
              {group.catalog_name}{" "}
              <span className="ml-1.5 text-xs font-normal uppercase text-neutral-500">
                {group.media_type}
              </span>
            </h2>
            <span className="text-xs text-neutral-500">{group.addon_name}</span>
          </div>
          <div className="grid grid-cols-2 gap-4 sm:grid-cols-4 md:grid-cols-5 lg:grid-cols-6">
            {group.metas.map((item) => (
              <PosterCard
                key={`${item.type}:${item.id}`}
                item={item}
                onSelect={onOpenDetail}
              />
            ))}
          </div>
        </section>
      ))}
    </div>
  );
}
