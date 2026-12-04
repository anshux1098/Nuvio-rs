import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { SearchAddonGroup } from "../types/stremio";
import { useSpatialNav } from "../hooks/useSpatialNav";
import { PosterCard } from "./PosterCard";

interface SearchViewProps {
  onOpenDetail: (mediaType: string, id: string) => void;
}

export function SearchView({ onOpenDetail }: SearchViewProps) {
  const [query, setQuery] = useState("");
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [groups, setGroups] = useState<SearchAddonGroup[]>([]);
  const searchContainerRef = useRef<HTMLDivElement | null>(null);

  useSpatialNav({ enabled: true, containerRef: searchContainerRef });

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
    <div ref={searchContainerRef} className="space-y-8 px-10 pt-16 pb-16">
      <div>
        <h1 className="text-3xl font-bold tracking-tight text-white">Search</h1>
        <p className="mt-1 text-xs text-white/55">
          Press <kbd className="rounded bg-white/10 px-1.5 py-0.5 font-mono text-[10px]">/</kbd> anytime to search across enabled catalogs.
        </p>
        <input
          type="text"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder="Movies, TV shows, anime..."
          autoFocus
          className="mt-5 w-full max-w-2xl rounded-full border border-white/[0.12] bg-white/[0.06] px-5 py-3 text-sm text-white placeholder-white/40 backdrop-blur-xl outline-none transition focus:border-[#0A84FF] focus:bg-white/[0.09]"
        />
      </div>

      {error && (
        <p className="rounded-2xl border border-red-500/30 bg-red-950/25 px-5 py-3 text-xs text-red-200">
          {error}
        </p>
      )}

      {loading && (
        <div className="grid grid-cols-2 gap-6 sm:grid-cols-4 md:grid-cols-6">
          {Array.from({ length: 6 }).map((_, idx) => (
            <div
              key={idx}
              className="aspect-[2/3] animate-pulse rounded-2xl bg-white/[0.06]"
            />
          ))}
        </div>
      )}

      {!loading && query.trim() !== "" && groups.length === 0 && !error && (
        <div className="apple-glass rounded-2xl p-10 text-center text-sm text-white/55">
          No results found for &ldquo;{query.trim()}&rdquo;.
        </div>
      )}

      {groups.map((group) => (
        <section key={`${group.addon_id}:${group.media_type}:${group.catalog_id}`} className="space-y-4">
          <div className="flex items-baseline justify-between">
            <h2 className="text-[20px] font-semibold tracking-[-0.015em] text-[#F5F5F7]">
              {group.catalog_name}{" "}
              <span className="ml-1.5 text-xs font-medium uppercase tracking-wider text-white/40">
                {group.media_type}
              </span>
            </h2>
            <span className="text-xs text-white/40">{group.addon_name}</span>
          </div>
          <div className="flex flex-wrap gap-5">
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
