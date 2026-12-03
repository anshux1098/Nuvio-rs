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
  onRetry: () => void;
  onOpenAddons: () => void;
}

export function HomeView({
  addons,
  continueWatching,
  onOpenDetail,
  onResumeProgress,
  onRetry,
  onOpenAddons,
}: HomeViewProps) {
  const catalogDefs = useMemo<HomeCatalogDef[]>(() => {
    const defs: HomeCatalogDef[] = [];
    for (const entry of addons) {
      if (!entry.addon.enabled || !entry.manifest) continue;
      if (Array.isArray(entry.home_catalogs)) {
        for (const cat of entry.home_catalogs) {
          if (!cat.isHomeCatalog) continue;
          defs.push({
            key: `${entry.manifest.id}:${cat.mediaType}:${cat.catalogId}`,
            addonName: entry.manifest.name,
            manifestUrl: entry.addon.manifest_url,
            mediaType: cat.mediaType,
            catalogId: cat.catalogId,
            title: cat.name && cat.name.trim() ? cat.name : cat.catalogId,
          });
        }
      } else {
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
    }
    return defs;
  }, [addons]);

  const failedEnabledAddons = useMemo(
    () => addons.filter((entry) => entry.addon.enabled && !entry.manifest && entry.error),
    [addons]
  );

  const allAddonsDisabled = useMemo(
    () => addons.length > 0 && addons.every((entry) => !entry.addon.enabled),
    [addons]
  );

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

  const isAnyCatalogLoading = useMemo(
    () =>
      catalogDefs.length > 0 &&
      catalogDefs.some((def) => catalogData[def.key]?.loading ?? true),
    [catalogData, catalogDefs]
  );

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
      {/* Hero Banner: render only when a hero item exists or catalogs are actively loading */}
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
      ) : isAnyCatalogLoading ? (
        <section className="h-[260px] animate-pulse rounded-2xl border border-white/10 bg-white/[0.03]" />
      ) : null}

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

      {/* Manifest Error Banner when enabled addons failed alongside other catalogs */}
      {catalogDefs.length > 0 && failedEnabledAddons.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-amber-500/40 bg-amber-950/30 px-4 py-3 text-xs text-amber-200">
          <div className="space-y-1">
            <p className="font-semibold">Some enabled addons failed to load their manifest:</p>
            {failedEnabledAddons.map((entry) => (
              <p key={entry.addon.manifest_url} className="font-mono text-[11px] text-amber-200/90">
                {entry.addon.manifest_url}: {entry.error}
              </p>
            ))}
          </div>
          <button
            type="button"
            onClick={onRetry}
            className="rounded-lg border border-amber-400/40 bg-amber-500/20 px-3 py-1.5 text-xs font-semibold text-amber-100 hover:bg-amber-500/30"
          >
            Retry
          </button>
        </div>
      )}

      {/* Home Catalog Rows */}
      {catalogDefs.length === 0 ? (
        failedEnabledAddons.length > 0 ? (
          <div className="space-y-3 rounded-xl border border-red-500/40 bg-red-950/30 p-6 text-sm text-red-100">
            <p className="font-semibold text-red-200">
              Failed to load enabled catalog addon manifest{failedEnabledAddons.length > 1 ? "s" : ""}
            </p>
            <div className="space-y-1.5">
              {failedEnabledAddons.map((entry) => (
                <p
                  key={entry.addon.manifest_url}
                  className="rounded-lg border border-red-500/20 bg-black/30 px-3 py-2 font-mono text-xs text-red-200"
                >
                  {entry.addon.manifest_url} — {entry.error}
                </p>
              ))}
            </div>
            <div className="flex flex-wrap gap-3 pt-1">
              <button
                type="button"
                onClick={onRetry}
                className="rounded-lg bg-sky-500 px-4 py-2 text-xs font-semibold text-neutral-950 transition hover:bg-sky-400"
              >
                Retry
              </button>
              <button
                type="button"
                onClick={onOpenAddons}
                className="rounded-lg border border-white/15 bg-white/5 px-4 py-2 text-xs font-medium text-neutral-200 transition hover:bg-white/10"
              >
                Open Addons
              </button>
            </div>
          </div>
        ) : allAddonsDisabled ? (
          <div className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-white/10 bg-white/[0.03] p-6 text-sm text-neutral-300">
            <div>
              <p className="font-medium text-white">All installed addons are currently disabled.</p>
              <p className="mt-1 text-xs text-neutral-400">
                Enable a catalog addon such as Cinemeta in the Addons tab to populate Home.
              </p>
            </div>
            <button
              type="button"
              onClick={onOpenAddons}
              className="rounded-lg bg-sky-500 px-4 py-2 text-xs font-semibold text-neutral-950 transition hover:bg-sky-400"
            >
              Open Addons
            </button>
          </div>
        ) : (
          <div className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-white/10 bg-white/[0.03] p-6 text-sm text-neutral-400">
            <span>
              No enabled home catalogs found. Install or enable a catalog addon in the Addons tab.
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={onRetry}
                className="rounded-lg border border-white/15 bg-white/5 px-3.5 py-2 text-xs font-medium text-neutral-200 hover:bg-white/10"
              >
                Retry
              </button>
              <button
                type="button"
                onClick={onOpenAddons}
                className="rounded-lg bg-sky-500 px-3.5 py-2 text-xs font-semibold text-neutral-950 hover:bg-sky-400"
              >
                Open Addons
              </button>
            </div>
          </div>
        )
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
