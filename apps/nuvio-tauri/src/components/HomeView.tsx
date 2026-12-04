import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type {
  AddonWithManifest,
  CatalogResponse,
  LibraryItem,
  LibraryItemInput,
  LibraryToggleResult,
  MarkWatchedInput,
  MetaPreview,
  PlayerSettings,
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
  libraryItems: LibraryItem[];
  settings: PlayerSettings;
  onOpenDetail: (mediaType: string, id: string) => void;
  onResumeProgress: (entry: WatchProgressEntry) => void;
  onLibraryChanged: () => void;
  onProgressChanged: () => void;
  onRetry: () => void;
  onOpenAddons: () => void;
}

const INITIAL_ROW_LIMIT = 24;
const HERO_CAROUSEL_COUNT = 5;
const HERO_INTERVAL_MS = 10000;

interface ShelfRowProps {
  title: string;
  subtitle?: string;
  children: React.ReactNode;
  trailing?: React.ReactNode;
}

function ShelfRow({ title, subtitle, children, trailing }: ShelfRowProps) {
  const scrollerRef = useRef<HTMLDivElement | null>(null);

  const scrollBy = (direction: -1 | 1) => {
    const el = scrollerRef.current;
    if (!el) return;
    el.scrollBy({ left: direction * Math.max(480, el.clientWidth * 0.72), behavior: "smooth" });
  };

  return (
    <section className="group/shelf relative">
      <div className="mb-4 flex items-baseline justify-between px-10">
        <div className="flex items-baseline gap-2.5">
          <h2 className="text-[20px] font-semibold tracking-[-0.015em] text-[#F5F5F7]">
            {title}
          </h2>
          {subtitle && (
            <span className="text-xs font-medium uppercase tracking-wider text-white/40">
              {subtitle}
            </span>
          )}
        </div>
        {trailing}
      </div>

      <div className="relative">
        <button
          type="button"
          onClick={() => scrollBy(-1)}
          aria-label={`Scroll ${title} left`}
          className="apple-glass absolute top-1/2 left-3 z-20 hidden h-10 w-10 -translate-y-1/2 items-center justify-center rounded-full text-lg text-white opacity-0 shadow-xl transition duration-200 group-hover/shelf:opacity-100 hover:bg-white/20 md:flex"
        >
          ‹
        </button>

        <div
          ref={scrollerRef}
          className="no-scrollbar flex gap-5 overflow-x-auto px-10 pt-2 pb-4"
        >
          {children}
        </div>

        <button
          type="button"
          onClick={() => scrollBy(1)}
          aria-label={`Scroll ${title} right`}
          className="apple-glass absolute top-1/2 right-3 z-20 hidden h-10 w-10 -translate-y-1/2 items-center justify-center rounded-full text-lg text-white opacity-0 shadow-xl transition duration-200 group-hover/shelf:opacity-100 hover:bg-white/20 md:flex"
        >
          ›
        </button>
      </div>
    </section>
  );
}

export function HomeView({
  addons,
  continueWatching,
  libraryItems,
  settings,
  onOpenDetail,
  onResumeProgress,
  onLibraryChanged,
  onProgressChanged,
  onRetry,
  onOpenAddons,
}: HomeViewProps) {
  const catalogDefs = useMemo<HomeCatalogDef[]>(() => {
    const hiddenSet = new Set(settings.hidden_home_catalogs ?? []);
    const customOrder = settings.custom_home_catalog_order ?? [];
    const defs: HomeCatalogDef[] = [];
    for (const entry of addons) {
      if (!entry.addon.enabled || !entry.manifest) continue;
      if (Array.isArray(entry.home_catalogs)) {
        for (const cat of entry.home_catalogs) {
          if (!cat.isHomeCatalog) continue;
          const key = `${entry.manifest.id}:${cat.mediaType}:${cat.catalogId}`;
          if (hiddenSet.has(key)) continue;
          defs.push({
            key,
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
          const key = `${entry.manifest.id}:${cat.type}:${cat.id}`;
          if (hiddenSet.has(key)) continue;
          defs.push({
            key,
            addonName: entry.manifest.name,
            manifestUrl: entry.addon.manifest_url,
            mediaType: cat.type,
            catalogId: cat.id,
            title: cat.name && cat.name.trim() ? cat.name : cat.id,
          });
        }
      }
    }
    if (customOrder.length > 0) {
      const rank = new Map(customOrder.map((k, idx) => [k, idx]));
      defs.sort((a, b) => {
        const ra = rank.get(a.key);
        const rb = rank.get(b.key);
        if (ra !== undefined && rb !== undefined) return ra - rb;
        if (ra !== undefined) return -1;
        if (rb !== undefined) return 1;
        return 0;
      });
    }
    return defs;
  }, [addons, settings.custom_home_catalog_order, settings.hidden_home_catalogs]);

  const hasStreamAddon = useMemo(
    () =>
      addons.some(
        (entry) =>
          entry.addon.enabled &&
          entry.manifest?.resources.some((r) => r.name.toLowerCase() === "stream")
      ),
    [addons]
  );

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
  const [expandedRows, setExpandedRows] = useState<Record<string, boolean>>({});
  const [heroIndex, setHeroIndex] = useState(0);
  const [heroPaused, setHeroPaused] = useState(false);
  const [onboardingDismissed, setOnboardingDismissed] = useState(false);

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

  const heroItems = useMemo<MetaPreview[]>(() => {
    const picked: MetaPreview[] = [];
    const seen = new Set<string>();
    for (const def of catalogDefs) {
      const items = catalogData[def.key]?.metas ?? [];
      for (const m of items) {
        const key = `${m.type}:${m.id}`;
        if (seen.has(key)) continue;
        if (m.background || m.banner || m.poster) {
          seen.add(key);
          picked.push(m);
        }
        if (picked.length >= HERO_CAROUSEL_COUNT) return picked;
      }
    }
    return picked;
  }, [catalogData, catalogDefs]);

  useEffect(() => {
    if (heroItems.length <= 1 || heroPaused) return;
    const timer = window.setInterval(() => {
      setHeroIndex((idx) => (idx + 1) % heroItems.length);
    }, HERO_INTERVAL_MS);
    return () => window.clearInterval(timer);
  }, [heroItems.length, heroPaused]);

  const activeHero = heroItems[heroIndex % Math.max(1, heroItems.length)] ?? null;
  const heroProgress = useMemo(
    () =>
      activeHero
        ? continueWatching.find(
            (cw) => cw.content_id === activeHero.id && cw.content_type === activeHero.type
          ) ?? null
        : null,
    [activeHero, continueWatching]
  );
  const isHeroSaved = useMemo(
    () =>
      activeHero
        ? libraryItems.some(
            (item) =>
              item.content_id === activeHero.id &&
              item.content_type.toLowerCase() === activeHero.type.toLowerCase()
          )
        : false,
    [activeHero, libraryItems]
  );

  const handleToggleHeroLibrary = async () => {
    if (!activeHero) return;
    const payload: LibraryItemInput = {
      content_id: activeHero.id,
      content_type: activeHero.type,
      name: activeHero.name,
      poster: activeHero.poster,
      banner: activeHero.background ?? activeHero.banner,
      logo: activeHero.logo,
      description: activeHero.description,
      release_info: activeHero.releaseInfo,
      imdb_rating: activeHero.imdbRating,
      genres: activeHero.genres,
      addon_base_url: null,
      saved_at_epoch_ms: null,
    };
    await invoke<LibraryToggleResult>("library_toggle", { item: payload });
    onLibraryChanged();
  };

  return (
    <div className="space-y-10 pb-16">
      {/* Full-Bleed Cinematic Hero Carousel */}
      {activeHero ? (
        <section
          onMouseEnter={() => setHeroPaused(true)}
          onMouseLeave={() => setHeroPaused(false)}
          className="relative flex min-h-[440px] h-[56vh] w-full items-end overflow-hidden bg-[#08090C]"
        >
          {(activeHero.background ?? activeHero.banner ?? activeHero.poster) && (
            <img
              key={`${activeHero.type}:${activeHero.id}`}
              src={activeHero.background ?? activeHero.banner ?? activeHero.poster ?? ""}
              alt={activeHero.name}
              className="absolute inset-0 h-full w-full object-cover object-center transition-opacity duration-700"
            />
          )}
          {/* Multi-stop bottom + left vignette scrims */}
          <div
            className="absolute inset-0"
            style={{
              background:
                "linear-gradient(to top, #08090C 0%, rgba(8, 9, 12, 0.72) 34%, rgba(8, 9, 12, 0.18) 68%, rgba(8, 9, 12, 0.4) 100%)",
            }}
          />
          <div
            className="absolute inset-0"
            style={{
              background:
                "linear-gradient(to right, rgba(8, 9, 12, 0.85) 0%, rgba(8, 9, 12, 0.45) 42%, transparent 78%)",
            }}
          />

          <div className="relative z-10 flex w-full items-end justify-between gap-6 px-10 pb-10">
            <div className="max-w-2xl">
              {activeHero.logo ? (
                <img
                  src={activeHero.logo}
                  alt={activeHero.name}
                  className="mb-4 max-h-24 max-w-md object-contain drop-shadow-2xl"
                />
              ) : (
                <h1 className="text-[44px] leading-[1.08] font-bold tracking-[-0.025em] text-white drop-shadow-lg">
                  {activeHero.name}
                </h1>
              )}

              <div className="mt-2.5 flex flex-wrap items-center gap-2 text-[13px] font-medium text-white/75">
                <span className="uppercase tracking-wider">{activeHero.type}</span>
                {activeHero.releaseInfo && <span>· {activeHero.releaseInfo}</span>}
                {activeHero.runtime && <span>· {activeHero.runtime}</span>}
                {activeHero.imdbRating && <span>· ★ {activeHero.imdbRating}</span>}
              </div>

              {activeHero.description && (
                <p className="mt-3 line-clamp-2 max-w-xl text-sm leading-relaxed text-white/75">
                  {activeHero.description}
                </p>
              )}

              <div className="mt-6 flex flex-wrap items-center gap-3">
                <button
                  type="button"
                  onClick={() =>
                    heroProgress
                      ? onResumeProgress(heroProgress)
                      : onOpenDetail(activeHero.type, activeHero.id)
                  }
                  className="apple-pill-cta flex items-center gap-2 rounded-full px-6 py-2.5 text-sm font-semibold shadow-xl"
                >
                  <span aria-hidden="true">▶</span>
                  <span>{heroProgress ? "Resume" : "Play"}</span>
                </button>

                <button
                  type="button"
                  onClick={() => void handleToggleHeroLibrary()}
                  className="rounded-full border border-white/15 bg-white/[0.14] px-5 py-2.5 text-sm font-medium text-white backdrop-blur-xl transition hover:bg-white/[0.22]"
                >
                  {isHeroSaved ? "✓ In Up Next" : "+ Up Next"}
                </button>
              </div>
            </div>

            {heroItems.length > 1 && (
              <div className="flex items-center gap-2 pb-1">
                {heroItems.map((item, idx) => {
                  const active = idx === heroIndex % heroItems.length;
                  return (
                    <button
                      key={`${item.type}:${item.id}`}
                      type="button"
                      onClick={() => setHeroIndex(idx)}
                      aria-label={`Show featured title ${item.name}`}
                      className={`h-1.5 rounded-full transition-all duration-300 ${
                        active ? "w-6 bg-white" : "w-1.5 bg-white/35 hover:bg-white/60"
                      }`}
                    />
                  );
                })}
              </div>
            )}
          </div>
        </section>
      ) : isAnyCatalogLoading ? (
        <section className="h-[56vh] min-h-[440px] w-full animate-pulse bg-white/[0.03]" />
      ) : (
        <div className="h-14" />
      )}

      {/* First-Run Onboarding Banner when zero stream addons are installed */}
      {!hasStreamAddon && !onboardingDismissed && (
        <div className="px-10">
          <div className="apple-glass flex flex-wrap items-center justify-between gap-4 rounded-2xl px-6 py-4">
            <div className="space-y-0.5">
              <p className="text-sm font-semibold text-white">
                Add a stream provider to start watching
              </p>
              <p className="text-xs text-white/60">
                Cinemeta powers discovery and metadata. Install a Stremio-compatible stream addon in Addons to unlock playable sources.
              </p>
            </div>
            <div className="flex items-center gap-2.5">
              <button
                type="button"
                onClick={onOpenAddons}
                className="apple-pill-cta rounded-full px-4 py-1.5 text-xs font-semibold"
              >
                Open Addons
              </button>
              <button
                type="button"
                onClick={() => setOnboardingDismissed(true)}
                className="rounded-full px-3 py-1.5 text-xs text-white/55 transition hover:bg-white/10 hover:text-white"
              >
                Dismiss
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Up Next / Continue Watching (16:9 widescreen cards) */}
      {continueWatching.length > 0 && (
        <ShelfRow title="Up Next" subtitle="Continue Watching">
          {continueWatching.map((entry) => {
            const imgSrc = entry.backdrop ?? entry.poster;
            const handleMarkWatched = async (e: React.MouseEvent) => {
              e.stopPropagation();
              const payload: MarkWatchedInput = {
                content_id: entry.content_id,
                content_type: entry.content_type,
                video_id: entry.video_id,
                title: entry.title,
                poster: entry.poster,
                backdrop: entry.backdrop,
                season_number: entry.season_number,
                episode_number: entry.episode_number,
                episode_title: entry.episode_title,
                duration_ms: entry.duration_ms > 0 ? entry.duration_ms : null,
              };
              await invoke("watch_progress_mark_watched", { entry: payload });
              onProgressChanged();
            };

            const handleRemove = async (e: React.MouseEvent) => {
              e.stopPropagation();
              await invoke("watch_progress_remove", { progressKey: entry.progress_key });
              onProgressChanged();
            };

            return (
              <div
                key={entry.progress_key}
                role="button"
                tabIndex={0}
                onClick={() => onResumeProgress(entry)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    onResumeProgress(entry);
                  }
                }}
                className="group flex w-[288px] shrink-0 cursor-pointer flex-col text-left focus:outline-none"
              >
                <div className="apple-card-hover relative aspect-video w-full overflow-hidden rounded-2xl bg-white/[0.06] ring-1 ring-white/[0.1] group-hover:ring-white/25 group-focus-visible:ring-2 group-focus-visible:ring-[#0A84FF]">
                  {imgSrc ? (
                    <img
                      src={imgSrc}
                      alt={entry.title}
                      loading="lazy"
                      decoding="async"
                      className="h-full w-full object-cover"
                    />
                  ) : (
                    <div className="flex h-full items-center justify-center text-xs text-white/45">
                      Resume Playback
                    </div>
                  )}
                  <div className="absolute inset-0 bg-gradient-to-t from-black/80 via-black/15 to-transparent" />

                  {/* Hover Quick Actions */}
                  <div className="absolute top-2.5 right-2.5 z-10 flex items-center gap-1 opacity-0 transition duration-200 group-hover:opacity-100 group-focus-within:opacity-100">
                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        onResumeProgress(entry);
                      }}
                      title="Resume"
                      className="rounded-full bg-white/90 px-2.5 py-1 text-[10px] font-semibold text-[#08090C] shadow hover:bg-white"
                    >
                      ▶ Resume
                    </button>
                    <button
                      type="button"
                      onClick={(e) => void handleMarkWatched(e)}
                      title="Mark Watched"
                      className="rounded-full bg-black/70 px-2 py-1 text-[10px] font-medium text-white backdrop-blur-md hover:bg-emerald-500/80"
                    >
                      ✓
                    </button>
                    <button
                      type="button"
                      onClick={(e) => void handleRemove(e)}
                      title="Remove from Continue Watching"
                      className="rounded-full bg-black/70 px-2 py-1 text-[10px] font-medium text-white backdrop-blur-md hover:bg-red-500/80"
                    >
                      ×
                    </button>
                  </div>

                  <div className="absolute inset-x-3 bottom-3.5 flex items-end justify-between gap-2">
                    <div className="min-w-0">
                      <p className="truncate text-[13px] font-semibold text-white drop-shadow">
                        {entry.title}
                      </p>
                      <p className="truncate text-[11px] text-white/70">
                        {entry.season_number != null && entry.episode_number != null
                          ? `S${entry.season_number}E${entry.episode_number}${
                              entry.episode_title ? ` · ${entry.episode_title}` : ""
                            }`
                          : `${Math.round(entry.progress_percent)}% watched`}
                      </p>
                    </div>
                  </div>
                  <div className="absolute inset-x-0 bottom-0 h-[3px] bg-white/20">
                    <div
                      className="h-full bg-[#0A84FF]"
                      style={{ width: `${Math.min(100, Math.max(3, entry.progress_percent))}%` }}
                    />
                  </div>
                </div>
              </div>
            );
          })}
        </ShelfRow>
      )}

      {/* Manifest Error Banner */}
      {catalogDefs.length > 0 && failedEnabledAddons.length > 0 && (
        <div className="px-10">
          <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-amber-400/25 bg-amber-950/25 px-5 py-3.5 text-xs text-amber-200">
            <div className="space-y-1">
              <p className="font-semibold">Some enabled addons failed to load their manifest:</p>
              {failedEnabledAddons.map((entry) => (
                <p key={entry.addon.manifest_url} className="font-mono text-[11px] text-amber-200/80">
                  {entry.addon.manifest_url}: {entry.error}
                </p>
              ))}
            </div>
            <button
              type="button"
              onClick={onRetry}
              className="rounded-full border border-amber-400/35 bg-amber-500/20 px-4 py-1.5 text-xs font-semibold text-amber-100 hover:bg-amber-500/30"
            >
              Retry
            </button>
          </div>
        </div>
      )}

      {/* Home Catalog Shelves */}
      {catalogDefs.length === 0 ? (
        <div className="px-10">
          {failedEnabledAddons.length > 0 ? (
            <div className="space-y-3 rounded-2xl border border-red-500/30 bg-red-950/25 p-6 text-sm text-red-100">
              <p className="font-semibold text-red-200">
                Failed to load enabled catalog addon manifest{failedEnabledAddons.length > 1 ? "s" : ""}
              </p>
              <div className="space-y-1.5">
                {failedEnabledAddons.map((entry) => (
                  <p
                    key={entry.addon.manifest_url}
                    className="rounded-xl border border-red-500/20 bg-black/30 px-3 py-2 font-mono text-xs text-red-200"
                  >
                    {entry.addon.manifest_url} — {entry.error}
                  </p>
                ))}
              </div>
              <div className="flex flex-wrap gap-3 pt-1">
                <button
                  type="button"
                  onClick={onRetry}
                  className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold"
                >
                  Retry
                </button>
                <button
                  type="button"
                  onClick={onOpenAddons}
                  className="rounded-full border border-white/15 bg-white/10 px-4 py-2 text-xs font-medium text-white hover:bg-white/15"
                >
                  Open Addons
                </button>
              </div>
            </div>
          ) : allAddonsDisabled ? (
            <div className="apple-glass flex flex-wrap items-center justify-between gap-4 rounded-2xl p-6 text-sm text-white/80">
              <div>
                <p className="font-semibold text-white">All installed addons are currently disabled.</p>
                <p className="mt-1 text-xs text-white/55">
                  Enable a catalog addon such as Cinemeta in Addons to populate Home.
                </p>
              </div>
              <button
                type="button"
                onClick={onOpenAddons}
                className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold"
              >
                Open Addons
              </button>
            </div>
          ) : (
            <div className="apple-glass flex flex-wrap items-center justify-between gap-4 rounded-2xl p-6 text-sm text-white/65">
              <span>
                No enabled home catalogs found. Install or enable a catalog addon in Addons.
              </span>
              <div className="flex items-center gap-2.5">
                <button
                  type="button"
                  onClick={onRetry}
                  className="rounded-full border border-white/15 bg-white/10 px-4 py-2 text-xs font-medium text-white hover:bg-white/15"
                >
                  Retry
                </button>
                <button
                  type="button"
                  onClick={onOpenAddons}
                  className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold"
                >
                  Open Addons
                </button>
              </div>
            </div>
          )}
        </div>
      ) : (
        catalogDefs.map((def) => {
          const state = catalogData[def.key];
          const allMetas = state?.metas ?? [];
          const expanded = Boolean(expandedRows[def.key]);
          const visibleMetas = expanded ? allMetas : allMetas.slice(0, INITIAL_ROW_LIMIT);
          const hasMore = !expanded && allMetas.length > INITIAL_ROW_LIMIT;

          return (
            <ShelfRow
              key={def.key}
              title={def.title}
              subtitle={def.mediaType}
              trailing={
                <div className="flex items-center gap-3">
                  <span className="text-xs text-white/40">{def.addonName}</span>
                  {hasMore && (
                    <button
                      type="button"
                      onClick={() =>
                        setExpandedRows((prev) => ({ ...prev, [def.key]: true }))
                      }
                      className="rounded-full border border-white/12 bg-white/[0.06] px-3 py-1 text-[11px] font-medium text-white/80 transition hover:bg-white/[0.14] hover:text-white"
                    >
                      Show more ({allMetas.length - INITIAL_ROW_LIMIT})
                    </button>
                  )}
                </div>
              }
            >
              {state?.loading ? (
                Array.from({ length: 7 }).map((_, i) => (
                  <div
                    key={i}
                    className="aspect-[2/3] w-[168px] shrink-0 animate-pulse rounded-2xl bg-white/[0.06]"
                  />
                ))
              ) : state?.error ? (
                <p className="text-xs text-red-400">{state.error}</p>
              ) : (
                visibleMetas.map((item) => (
                  <PosterCard
                    key={`${item.type}:${item.id}`}
                    item={item}
                    onSelect={onOpenDetail}
                  />
                ))
              )}
            </ShelfRow>
          );
        })
      )}
    </div>
  );
}
