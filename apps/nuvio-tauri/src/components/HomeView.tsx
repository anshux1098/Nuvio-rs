import { useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type {
  AddonWithManifest,
  CatalogResponse,
  MetaPreview,
  WatchProgressEntry,
} from "../types/stremio";
import { PosterCard } from "./PosterCard";

interface HomeCatalogDef {
  key: string;
  addonName: string;
  manifestUrl: string;
  mediaType: string;
  catalogId: string;
  title: string;
}

interface HomeViewProps {
  addons: AddonWithManifest[];
  continueWatching: WatchProgressEntry[];
  onOpenDetail: (mediaType: string, id: string) => void;
  onResumeProgress: (entry: WatchProgressEntry) => void;
}

export function HomeView({
  addons,
  continueWatching,
  onOpenDetail,
  onResumeProgress,
}: HomeViewProps) {
  const catalogDefs = useMemo<HomeCatalogDef[]>(() => {
    const defs: HomeCatalogDef[] = [];
    for (const entry of addons) {
      if (!entry.addon.enabled || !entry.manifest) continue;
      for (const cat of entry.manifest.catalogs) {
        const isHome = cat.extra.every((e) => !e.isRequired);
        if (!isHome) continue;
        defs.push({
          key: `${entry.manifest.id}:${cat.type}:${cat.id}`,
          addonName: entry.manifest.name,
          manifestUrl: entry.addon.manifest_url,
          mediaType: cat.type,
          catalogId: cat.id,
          title: cat.name && cat.name.trim() ? cat.name : cat.id,
        });
      }
    }
    return defs;
  }, [addons]);

  const [catalogData, setCatalogData] = useState<
    Record<string, { loading: boolean; metas: MetaPreview[]; error?: string }>
  >({});

  useEffect(() => {
    let cancelled = false;
    const initial: Record<string, { loading: boolean; metas: MetaPreview[] }> = {};
    for (const def of catalogDefs) {
      initial[def.key] = { loading: true, metas: [] };
    }
    setCatalogData(initial);

    for (const def of catalogDefs) {
      invoke<CatalogResponse>("catalog_fetch", {
        manifestUrl: def.manifestUrl,
        mediaType: def.mediaType,
        catalogId: def.catalogId,
        search: null,
        genre: null,
        skip: null,
      })
        .then((res) => {
          if (cancelled) return;
          setCatalogData((prev) => ({
            ...prev,
            [def.key]: { loading: false, metas: res.metas },
          }));
        })
        .catch((err) => {
          if (cancelled) return;
          setCatalogData((prev) => ({
            ...prev,
            [def.key]: {
              loading: false,
              metas: [],
              error: typeof err === "string" ? err : "Failed to load catalog",
            },
          }));
        });
    }

    return () => {
      cancelled = true;
    };
  }, [catalogDefs]);

  const heroItem = useMemo<MetaPreview | null>(() => {
    for (const def of catalogDefs) {
      const items = catalogData[def.key]?.metas;
      if (items && items.length > 0) {
        return items.find((m) => m.background || m.banner || m.poster) ?? items[0];
      }
    }
    return null;
  }, [catalogData, catalogDefs]);

  return (
    <div className="space-y-8 pb-12">
      {/* Hero Banner */}
      {heroItem ? (
        <section className="relative overflow-hidden rounded-2xl border border-white/10 bg-white/[0.03]">
          {(heroItem.background ?? heroItem.banner ?? heroItem.poster) && (
            <img
              src={heroItem.background ?? heroItem.banner ?? heroItem.poster ?? ""}
              alt={heroItem.name}
              className="absolute inset-0 h-full w-full object-cover opacity-40"
            />
          )}
          <div className="absolute inset-0 bg-gradient-to-r from-[#0B0D12] via-[#0B0D12]/80 to-transparent" />
          <div className="relative z-10 flex min-h-[260px] max-w-2xl flex-col justify-end p-8">
            <div className="mb-2 flex items-center gap-2 text-xs font-medium text-sky-300">
              <span className="uppercase tracking-wider">{heroItem.type}</span>
              {heroItem.releaseInfo && <span>· {heroItem.releaseInfo}</span>}
              {heroItem.imdbRating && (
                <span className="text-amber-300">· ★ {heroItem.imdbRating}</span>
              )}
            </div>
            <h1 className="text-3xl font-bold tracking-tight text-white">
              {heroItem.name}
            </h1>
            {heroItem.description && (
              <p className="mt-2 line-clamp-3 text-sm text-neutral-300">
                {heroItem.description}
              </p>
            )}
            <div className="mt-5 flex items-center gap-3">
              <button
                type="button"
                onClick={() => onOpenDetail(heroItem.type, heroItem.id)}
                className="rounded-lg bg-sky-500 px-5 py-2 text-sm font-semibold text-neutral-950 transition hover:bg-sky-400"
              >
                View Details
              </button>
            </div>
          </div>
        </section>
      ) : (
        <section className="h-[260px] animate-pulse rounded-2xl border border-white/10 bg-white/[0.03]" />
      )}

      {/* Continue Watching */}
      {continueWatching.length > 0 && (
        <section>
          <h2 className="mb-3 text-lg font-semibold text-white">Continue Watching</h2>
          <div className="flex gap-4 overflow-x-auto pb-2">
            {continueWatching.map((entry) => (
              <button
                key={entry.progress_key}
                type="button"
                onClick={() => onResumeProgress(entry)}
                className="group w-60 shrink-0 overflow-hidden rounded-xl border border-white/10 bg-white/[0.04] text-left transition hover:border-sky-400/60"
              >
                <div className="relative aspect-video w-full bg-neutral-900">
                  {entry.poster ? (
                    <img
                      src={entry.poster}
                      alt={entry.title}
                      className="h-full w-full object-cover opacity-80 transition group-hover:opacity-100"
                    />
                  ) : (
                    <div className="flex h-full items-center justify-center text-xs text-neutral-500">
                      Resume
                    </div>
                  )}
                  <div className="absolute inset-x-0 bottom-0 h-1 bg-white/20">
                    <div
                      className="h-full bg-sky-400"
                      style={{ width: `${Math.min(100, Math.max(2, entry.progress_percent))}%` }}
                    />
                  </div>
                </div>
                <div className="p-3">
                  <p className="truncate text-sm font-medium text-white">{entry.title}</p>
                  <p className="mt-0.5 truncate text-xs text-neutral-400">
                    {entry.season_number != null && entry.episode_number != null
                      ? `S${entry.season_number}E${entry.episode_number}${
                          entry.episode_title ? ` · ${entry.episode_title}` : ""
                        }`
                      : `${Math.round(entry.progress_percent)}% watched`}
                  </p>
                </div>
              </button>
            ))}
          </div>
        </section>
      )}

      {/* Home Catalog Rows */}
      {catalogDefs.length === 0 ? (
        <p className="rounded-xl border border-white/10 bg-white/[0.03] p-6 text-sm text-neutral-400">
          No enabled home catalogs found. Install or enable a catalog addon in the Addons tab.
        </p>
      ) : (
        catalogDefs.map((def) => {
          const state = catalogData[def.key];
          return (
            <section key={def.key}>
              <div className="mb-3 flex items-baseline justify-between">
                <h2 className="text-lg font-semibold text-white">
                  {def.title}{" "}
                  <span className="ml-1.5 text-xs font-normal uppercase tracking-wider text-neutral-500">
                    {def.mediaType}
                  </span>
                </h2>
                <span className="text-xs text-neutral-500">{def.addonName}</span>
              </div>

              {state?.loading ? (
                <div className="flex gap-4 overflow-hidden">
                  {Array.from({ length: 7 }).map((_, i) => (
                    <div
                      key={i}
                      className="aspect-[2/3] w-40 shrink-0 animate-pulse rounded-xl bg-white/[0.05]"
                    />
                  ))}
                </div>
              ) : state?.error ? (
                <p className="text-xs text-red-400">{state.error}</p>
              ) : (
                <div className="flex gap-4 overflow-x-auto pb-2">
                  {(state?.metas ?? []).map((item) => (
                    <PosterCard
                      key={`${item.type}:${item.id}`}
                      item={item}
                      onSelect={onOpenDetail}
                    />
                  ))}
                </div>
              )}
            </section>
          );
        })
      )}
    </div>
  );
}
