import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type {
  AddonWithManifest,
  CatalogResponse,
  HomeDiscoveryFeed,
  LibraryItem,
  LibraryItemInput,
  LibraryToggleResult,
  MarkWatchedInput,
  MetaPreview,
  PlayerSettings,
  SurprisePick,
  WatchProgressEntry,
} from "../types/stremio";
import { useParallaxTilt } from "../hooks/useParallaxTilt";
import { useSpatialNav } from "../hooks/useSpatialNav";
import { optimizeImageUrl } from "../utils/imageUrl";
import { PosterCard } from "./PosterCard";
import { SurpriseMeModal } from "./SurpriseMeModal";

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
  watchedKeys?: string[];
  settings: PlayerSettings;
  onOpenDetail: (mediaType: string, id: string) => void;
  onResumeProgress: (entry: WatchProgressEntry) => void;
  onLibraryChanged: () => void;
  onProgressChanged: () => void;
  onSettingsChanged?: (next: PlayerSettings) => void;
  onRetry: () => void;
  onOpenAddons: () => void;
  onOpenWatched?: () => void;
  onFeaturedItemsChange?: (items: MetaPreview[]) => void;
}

const INITIAL_ROW_LIMIT = 24;
const HERO_CAROUSEL_COUNT = 5;
const HERO_INTERVAL_MS = 10000;
const POSTER_CARD_STRIDE_PX = 188; // 168px card + 20px gap
const HORIZONTAL_OVERSCAN = 4;

function formatRemainingTime(positionMs: number, durationMs: number): string | null {
  if (!Number.isFinite(durationMs) || durationMs <= 0) return null;
  const remainingMs = Math.max(0, durationMs - Math.max(0, positionMs));
  const totalMinutes = Math.max(1, Math.round(remainingMs / 60000));
  if (totalMinutes < 60) return `${totalMinutes}m left`;
  const hrs = Math.floor(totalMinutes / 60);
  const mins = totalMinutes % 60;
  return mins > 0 ? `${hrs}h ${mins}m left` : `${hrs}h left`;
}

interface UpNextCardProps {
  entry: WatchProgressEntry;
  onResume: (entry: WatchProgressEntry) => void;
  onProgressChanged: () => void;
}

function UpNextCard({ entry, onResume, onProgressChanged }: UpNextCardProps) {
  const { cardRef, onPointerEnter, onPointerMove, onPointerLeave } =
    useParallaxTilt<HTMLDivElement>();
  const imgSrc = optimizeImageUrl(entry.backdrop ?? entry.poster, "still");
  const remainingLabel = formatRemainingTime(entry.position_ms, entry.duration_ms);

  const [actionError, setActionError] = useState<string | null>(null);

  const handleMarkWatched = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setActionError(null);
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
    try {
      await invoke("watch_progress_mark_watched", { entry: payload });
      onProgressChanged();
    } catch (err) {
      setActionError(typeof err === "string" ? err : "Failed to mark watched");
    }
  };

  const handleRemove = async (e: React.MouseEvent) => {
    e.stopPropagation();
    setActionError(null);
    try {
      await invoke("watch_progress_remove", { progressKey: entry.progress_key });
      onProgressChanged();
    } catch (err) {
      setActionError(typeof err === "string" ? err : "Failed to remove item");
    }
  };

  return (
    <div
      role="button"
      tabIndex={0}
      data-focusable="true"
      onClick={() => onResume(entry)}
      onPointerEnter={onPointerEnter}
      onPointerMove={onPointerMove}
      onPointerLeave={onPointerLeave}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          e.stopPropagation();
          onResume(entry);
        }
      }}
      className="group flex w-[288px] shrink-0 cursor-pointer flex-col text-left focus:outline-none"
    >
      <div
        ref={cardRef}
        className="tvos-card relative aspect-video w-full overflow-hidden rounded-2xl bg-white/[0.06] ring-1 ring-white/[0.1]"
      >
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
        <div className="tvos-card-glare pointer-events-none absolute inset-0 rounded-2xl" />
        <div className="absolute inset-0 bg-gradient-to-t from-black/85 via-black/15 to-transparent" />

        {/* Hover Quick Actions */}
        <div className="absolute top-2.5 right-2.5 z-10 flex items-center gap-1 opacity-0 transition duration-200 group-hover:opacity-100 group-focus-within:opacity-100">
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              onResume(entry);
            }}
            title="Resume"
            className="rounded-full bg-white/95 px-2.5 py-1 text-[10px] font-semibold text-[#08090C] shadow hover:bg-white"
          >
            ▶ Resume
          </button>
          <button
            type="button"
            onClick={(e) => void handleMarkWatched(e)}
            title="Mark Watched"
            className="rounded-full bg-black/80 px-2 py-1 text-[10px] font-medium text-white hover:bg-emerald-500/85"
          >
            ✓
          </button>
          <button
            type="button"
            onClick={(e) => void handleRemove(e)}
            title="Remove from Continue Watching"
            className="rounded-full bg-black/80 px-2 py-1 text-[10px] font-medium text-white hover:bg-red-500/85"
          >
            ×
          </button>
        </div>

        <div className="absolute inset-x-3 bottom-3.5 flex items-end justify-between gap-2">
          <div className="min-w-0">
            <p className="truncate text-[13px] font-semibold text-white drop-shadow">
              {entry.title}
            </p>
            <p className="truncate text-[11px] text-white/75">
              {entry.season_number != null && entry.episode_number != null
                ? `S${entry.season_number}E${entry.episode_number}${
                    entry.episode_title ? ` · ${entry.episode_title}` : ""
                  }`
                : `${Math.round(entry.progress_percent)}% watched`}
            </p>
          </div>
          {remainingLabel && (
            <span className="shrink-0 rounded-full bg-black/80 px-2 py-0.5 text-[10px] font-medium text-white/90">
              {remainingLabel}
            </span>
          )}
        </div>
        <div className="absolute inset-x-0 bottom-0 h-[3px] bg-white/20">
          <div
            className="h-full bg-[#0A84FF]"
            style={{ width: `${Math.min(100, Math.max(3, entry.progress_percent))}%` }}
          />
        </div>
      </div>
      {actionError && (
        <p className="mt-1 truncate text-[11px] text-red-300">{actionError}</p>
      )}
    </div>
  );
}

interface VirtualizedPosterShelfProps {
  title: string;
  subtitle?: string;
  trailing?: React.ReactNode;
  items: MetaPreview[];
  loading?: boolean;
  error?: string;
  onSelect: (mediaType: string, id: string) => void;
  variant?: "poster" | "landscape";
  watchedSet?: Set<string>;
  librarySet?: Set<string>;
  onFocusOrHover?: (item: MetaPreview) => void;
  onQuickToggleWatchlist?: (item: MetaPreview) => void;
}

function VirtualizedPosterShelf({
  title,
  subtitle,
  trailing,
  items,
  loading,
  error,
  onSelect,
  variant = "poster",
  watchedSet,
  librarySet,
  onFocusOrHover,
  onQuickToggleWatchlist,
}: VirtualizedPosterShelfProps) {
  const sectionRef = useRef<HTMLElement | null>(null);
  const scrollerRef = useRef<HTMLDivElement | null>(null);
  const scrollLeftRef = useRef(0);
  const [isNearViewport, setIsNearViewport] = useState(false);
  const [range, setRange] = useState<{ start: number; end: number }>({
    start: 0,
    end: 14,
  });

  useEffect(() => {
    const el = sectionRef.current;
    if (!el || typeof IntersectionObserver === "undefined") return;
    const observer = new IntersectionObserver(
      (entries) => {
        const visible = entries.some((entry) => entry.isIntersecting);
        setIsNearViewport(visible);
      },
      { rootMargin: "320px 0px" }
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const el = scrollerRef.current;
    if (!el) return;
    if (isNearViewport && scrollLeftRef.current > 0 && Math.abs(el.scrollLeft - scrollLeftRef.current) > 4) {
      el.scrollLeft = scrollLeftRef.current;
    }

    const cardStridePx = variant === "landscape" ? 312 : POSTER_CARD_STRIDE_PX;
    const updateRange = () => {
      const scrollLeft = el.scrollLeft;
      scrollLeftRef.current = scrollLeft;
      const viewportW = el.clientWidth || 1280;
      const start = Math.max(0, Math.floor(scrollLeft / cardStridePx) - HORIZONTAL_OVERSCAN);
      const visibleCount = Math.ceil(viewportW / cardStridePx) + HORIZONTAL_OVERSCAN * 2;
      const end = Math.min(items.length, start + Math.max(10, visibleCount));
      setRange((prev) => (prev.start === start && prev.end === end ? prev : { start, end }));
    };

    updateRange();
    el.addEventListener("scroll", updateRange, { passive: true });
    window.addEventListener("resize", updateRange);
    return () => {
      el.removeEventListener("scroll", updateRange);
      window.removeEventListener("resize", updateRange);
    };
  }, [isNearViewport, items.length, variant]);

  const scrollBy = (direction: -1 | 1) => {
    const el = scrollerRef.current;
    if (!el) return;
    el.scrollBy({ left: direction * Math.max(480, el.clientWidth * 0.72), behavior: "smooth" });
  };

  const cardStridePx = variant === "landscape" ? 312 : POSTER_CARD_STRIDE_PX;
  const clampedStart = Math.min(range.start, items.length);
  const clampedEnd = Math.min(range.end, items.length);
  const leftSpacerPx = clampedStart * cardStridePx;
  const rightSpacerPx = Math.max(0, (items.length - clampedEnd) * cardStridePx);
  const windowedItems = isNearViewport ? items.slice(clampedStart, clampedEnd) : [];

  return (
    <section
      ref={sectionRef}
      className="group/shelf relative"
      style={{ contentVisibility: "auto", containIntrinsicSize: "auto 320px" }}
    >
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
          className="no-scrollbar flex gap-5 overflow-x-auto px-10 pt-3 pb-6"
        >
          {loading ? (
            Array.from({ length: 7 }).map((_, i) => (
              <div
                key={i}
                className="aspect-[2/3] w-[168px] shrink-0 animate-pulse rounded-2xl bg-white/[0.06]"
              />
            ))
          ) : error ? (
            <p className="text-xs text-red-400">{error}</p>
          ) : !isNearViewport ? (
            <div
              className={variant === "landscape" ? "h-[234px] shrink-0" : "h-[304px] shrink-0"}
              style={{ width: `${Math.max(1, items.length) * cardStridePx}px` }}
              aria-hidden="true"
            />
          ) : (
            <>
              {leftSpacerPx > 0 && (
                <div
                  className="shrink-0"
                  style={{ width: `${Math.max(0, leftSpacerPx - 20)}px` }}
                  aria-hidden="true"
                />
              )}
              {windowedItems.map((item) => (
                <PosterCard
                  key={`${item.type}:${item.id}`}
                  item={item}
                  variant={variant}
                  isWatched={watchedSet?.has(`${item.type}:${item.id}`) || watchedSet?.has(item.id)}
                  isInLibrary={librarySet?.has(`${item.type}:${item.id}`)}
                  onFocusOrHover={onFocusOrHover}
                  onQuickToggleWatchlist={onQuickToggleWatchlist}
                  onSelect={onSelect}
                />
              ))}
              {rightSpacerPx > 0 && (
                <div
                  className="shrink-0"
                  style={{ width: `${Math.max(0, rightSpacerPx - 20)}px` }}
                  aria-hidden="true"
                />
              )}
            </>
          )}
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
    <section
      className="group/shelf relative"
      style={{ contentVisibility: "auto", containIntrinsicSize: "auto 320px" }}
    >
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
  watchedKeys = [],
  settings,
  onOpenDetail,
  onResumeProgress,
  onLibraryChanged,
  onProgressChanged,
  onRetry,
  onOpenAddons,
  onOpenWatched,
  onFeaturedItemsChange,
}: HomeViewProps) {
  const prevCatalogRef = useRef<{ sig: string; defs: HomeCatalogDef[] }>({
    sig: "",
    defs: [],
  });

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
          if (!cat.extra.every((e) => !e.isRequired)) continue;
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
    const sig = defs
      .map((d) => `${d.key}\0${d.manifestUrl}\0${d.title}`)
      .join("\n");
    if (sig === prevCatalogRef.current.sig) {
      return prevCatalogRef.current.defs;
    }
    prevCatalogRef.current = { sig, defs };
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
  const [failedHeroLogos, setFailedHeroLogos] = useState<Record<string, boolean>>({});
  const [homeFilter, setHomeFilter] = useState<"all" | "movie" | "series">("all");
  const [discoveryFeed, setDiscoveryFeed] = useState<HomeDiscoveryFeed | null>(null);
  const [becauseYouWatched, setBecauseYouWatched] = useState<{
    seedTitle: string;
    items: MetaPreview[];
  } | null>(null);
  const [surpriseModalPick, setSurpriseModalPick] = useState<SurprisePick | null>(null);
  const surpriseSeedRef = useRef(0);
  const homeContainerRef = useRef<HTMLDivElement | null>(null);

  const watchedSet = useMemo(() => new Set(watchedKeys), [watchedKeys]);
  const librarySet = useMemo(
    () => new Set(libraryItems.map((it) => `${it.content_type}:${it.content_id}`)),
    [libraryItems],
  );

  const matchesHomeFilter = useCallback(
    (mediaType: string) => {
      if (homeFilter === "all") return true;
      const lower = mediaType.toLowerCase();
      if (homeFilter === "series") {
        return lower === "series" || lower === "tv" || lower === "anime";
      }
      return lower === "movie";
    },
    [homeFilter]
  );

  const filteredContinueWatching = useMemo(
    () => continueWatching.filter((cw) => matchesHomeFilter(cw.content_type)),
    [continueWatching, matchesHomeFilter]
  );

  const watchedLibraryMetas = useMemo<MetaPreview[]>(() => {
    return libraryItems
      .filter((item) => {
        if (!matchesHomeFilter(item.content_type)) return false;
        const isSeries = ["series", "tv", "anime"].includes(item.content_type.toLowerCase());
        return isSeries
          ? watchedKeys.some((k) => k === item.content_id || k.startsWith(`${item.content_id}_s`))
          : watchedKeys.includes(item.content_id);
      })
      .sort((a, b) => b.saved_at_epoch_ms - a.saved_at_epoch_ms)
      .slice(0, 12)
      .map((item) => ({
        id: item.content_id,
        type: item.content_type,
        name: item.name,
        poster: item.poster,
        banner: item.banner,
        background: item.banner,
        landscapePoster: item.banner,
        logo: item.logo,
        posterShape: "poster" as const,
        description: item.description,
        releaseInfo: item.release_info,
        released: null,
        imdbRating: item.imdb_rating,
        genres: item.genres ?? [],
        runtime: null,
        status: null,
      }));
  }, [libraryItems, matchesHomeFilter, watchedKeys]);

  const filteredCatalogDefs = useMemo(
    () => catalogDefs.filter((def) => matchesHomeFilter(def.mediaType)),
    [catalogDefs, matchesHomeFilter]
  );

  const allLoadedMetas = useMemo(() => {
    const out: MetaPreview[] = [];
    for (const def of catalogDefs) {
      const list = catalogData[def.key]?.metas;
      if (list) out.push(...list);
    }
    return out;
  }, [catalogDefs, catalogData]);

  // Debounce home_discovery_feed so multiple parallel catalog loads coalesce cleanly into 1 Rust call
  useEffect(() => {
    if (allLoadedMetas.length === 0) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      const preferredGenres = Array.from(
        new Set(libraryItems.flatMap((it) => it.genres ?? [])),
      ).slice(0, 6);
      void invoke<HomeDiscoveryFeed>("home_discovery_feed", {
        items: allLoadedMetas.slice(0, 140),
        watchedKeys,
        preferredGenres,
        seed: surpriseSeedRef.current,
      })
        .then((feed) => {
          if (!cancelled) setDiscoveryFeed(feed);
        })
        .catch(() => {});
    }, 300);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [allLoadedMetas, watchedKeys, libraryItems]);

  const seedHistoryItem = continueWatching[0] ?? null;
  useEffect(() => {
    if (!seedHistoryItem) {
      setBecauseYouWatched(null);
      return;
    }
    let cancelled = false;
    void invoke<MetaPreview[]>("meta_related", {
      mediaType: seedHistoryItem.content_type,
      id: seedHistoryItem.content_id,
      title: seedHistoryItem.title,
      genres: [],
    })
      .then((items) => {
        if (!cancelled && items.length > 0) {
          setBecauseYouWatched({ seedTitle: seedHistoryItem.title, items });
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [seedHistoryItem?.content_id, seedHistoryItem?.content_type, seedHistoryItem?.title]);

  const handleQuickToggleWatchlist = useCallback(async (item: MetaPreview) => {
    const payload: LibraryItemInput = {
      content_id: item.id,
      content_type: item.type,
      name: item.name,
      poster: item.poster,
      banner: item.background ?? item.landscapePoster,
      logo: item.logo,
      description: item.description,
      release_info: item.releaseInfo,
      imdb_rating: item.imdbRating,
      genres: item.genres ?? [],
      addon_base_url: null,
      saved_at_epoch_ms: null,
    };
    try {
      await invoke<LibraryToggleResult>("library_toggle", { item: payload });
      onLibraryChanged();
    } catch {
      // ignore transient toggle error
    }
  }, [onLibraryChanged]);

  const handleOpenSurpriseMe = useCallback(async () => {
    surpriseSeedRef.current += 1;
    if (allLoadedMetas.length === 0) return;
    const preferredGenres = Array.from(
      new Set(libraryItems.flatMap((it) => it.genres ?? [])),
    ).slice(0, 6);
    try {
      const feed = await invoke<HomeDiscoveryFeed>("home_discovery_feed", {
        items: allLoadedMetas.slice(0, 140),
        watchedKeys,
        preferredGenres,
        seed: surpriseSeedRef.current,
      });
      setDiscoveryFeed(feed);
      if (feed.surprisePick) setSurpriseModalPick(feed.surprisePick);
    } catch {
      // ignore
    }
  }, [allLoadedMetas, libraryItems, watchedKeys]);

  useSpatialNav({ enabled: true, containerRef: homeContainerRef });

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
    if (heroItems.length > 0 && onFeaturedItemsChange) {
      onFeaturedItemsChange(heroItems);
    }
  }, [heroItems, onFeaturedItemsChange]);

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
  const heroResumeLabel = useMemo(() => {
    if (!heroProgress) return "Play";
    const remaining = formatRemainingTime(heroProgress.position_ms, heroProgress.duration_ms);
    const epTag =
      heroProgress.season_number != null && heroProgress.episode_number != null
        ? ` S${heroProgress.season_number}E${heroProgress.episode_number}`
        : "";
    return `Resume${epTag}${remaining ? ` · ${remaining}` : ""}`;
  }, [heroProgress]);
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
    try {
      await invoke<LibraryToggleResult>("library_toggle", { item: payload });
      onLibraryChanged();
    } catch {
      // Ignore transient storage errors on hero shortcut button
    }
  };

  const activeHeroKey = activeHero ? `${activeHero.type}:${activeHero.id}` : "";
  const activeHeroLogo =
    activeHero && !failedHeroLogos[activeHeroKey]
      ? optimizeImageUrl(activeHero.logo, "logo")
      : null;

  return (
    <div ref={homeContainerRef} className="relative space-y-10 pb-16">
      {/* Full-Bleed Cinematic Hero Carousel */}
      {activeHero ? (
        <section
          onMouseEnter={() => setHeroPaused(true)}
          onMouseLeave={() => setHeroPaused(false)}
          className="relative flex min-h-[440px] h-[56vh] w-full items-end overflow-hidden bg-[#08090C]"
        >
          {/* Cross-fading backdrop layers with subtle Ken Burns drift */}
          {heroItems.map((hero, idx) => {
            const isCurrent = idx === heroIndex % heroItems.length;
            const backdropSrc = optimizeImageUrl(
              hero.background ?? hero.banner ?? hero.poster,
              "backdrop"
            );
            if (!backdropSrc) return null;
            return (
              <img
                key={`${hero.type}:${hero.id}`}
                src={backdropSrc}
                alt={hero.name}
                decoding="async"
                className={`absolute inset-0 h-full w-full object-cover object-center transition-opacity duration-500 ${
                  isCurrent
                    ? `opacity-100 hero-ken-burns ${heroPaused ? "is-paused" : ""}`
                    : "pointer-events-none opacity-0"
                }`}
              />
            );
          })}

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
              {activeHeroLogo ? (
                <img
                  src={activeHeroLogo}
                  alt={activeHero.name}
                  decoding="async"
                  onError={() =>
                    setFailedHeroLogos((prev) => ({ ...prev, [activeHeroKey]: true }))
                  }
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
                  data-focusable="true"
                  onClick={() =>
                    heroProgress
                      ? onResumeProgress(heroProgress)
                      : onOpenDetail(activeHero.type, activeHero.id)
                  }
                  className="apple-pill-cta flex items-center gap-2 rounded-full px-6 py-2.5 text-sm font-semibold shadow-xl focus:outline-none focus-visible:ring-2 focus-visible:ring-[#0A84FF]"
                >
                  <span aria-hidden="true">▶</span>
                  <span>{heroResumeLabel}</span>
                </button>

                <button
                  type="button"
                  data-focusable="true"
                  onClick={() => void handleToggleHeroLibrary()}
                  className="apple-glass rounded-full px-5 py-2.5 text-sm font-medium text-white transition hover:bg-white hover:text-[#08090C] focus:outline-none focus-visible:ring-2 focus-visible:ring-white"
                >
                  {isHeroSaved ? "✓ In Up Next" : "+ Up Next"}
                </button>

                <button
                  type="button"
                  data-focusable="true"
                  onClick={() => void handleOpenSurpriseMe()}
                  className="apple-glass rounded-full px-5 py-2.5 text-sm font-medium text-white transition hover:bg-white hover:text-[#08090C] focus:outline-none focus-visible:ring-2 focus-visible:ring-white"
                >
                  🎲 Surprise Me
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

      {/* Quick Home Filter Pills & Watched Jump Chip */}
      <div className="flex flex-wrap items-center justify-between gap-3 px-10">
        <div className="inline-flex items-center gap-1 rounded-full border border-white/[0.1] bg-white/[0.05] p-1">
          {(
            [
              { id: "all", label: "All" },
              { id: "movie", label: "Movies" },
              { id: "series", label: "Series" },
            ] as const
          ).map((pill) => (
            <button
              key={pill.id}
              type="button"
              onClick={() => setHomeFilter(pill.id)}
              className={`rounded-full px-4 py-1 text-xs font-medium transition ${
                homeFilter === pill.id
                  ? "bg-white text-[#08090C] font-semibold"
                  : "text-white/70 hover:text-white"
              }`}
            >
              {pill.label}
            </button>
          ))}
        </div>

        {watchedLibraryMetas.length > 0 && onOpenWatched && (
          <button
            type="button"
            onClick={onOpenWatched}
            className="apple-glass rounded-full px-3.5 py-1.5 text-xs font-medium text-emerald-300 transition hover:bg-emerald-500/20"
          >
            ✓ {watchedLibraryMetas.length} Watched →
          </button>
        )}
      </div>

      {/* Up Next / Continue Watching (16:9 widescreen 3D parallax cards) */}
      {filteredContinueWatching.length > 0 && (
        <ShelfRow title="Up Next" subtitle="Continue Watching">
          {filteredContinueWatching.map((entry) => (
            <UpNextCard
              key={entry.progress_key}
              entry={entry}
              onResume={onResumeProgress}
              onProgressChanged={onProgressChanged}
            />
          ))}
        </ShelfRow>
      )}

      {/* Recently Watched Shelf */}
      {watchedLibraryMetas.length > 0 && (
        <VirtualizedPosterShelf
          title="Recently Watched"
          subtitle="Completed"
          items={watchedLibraryMetas}
          watchedSet={watchedSet}
          librarySet={librarySet}
          onQuickToggleWatchlist={handleQuickToggleWatchlist}
          onSelect={onOpenDetail}
          trailing={
            onOpenWatched ? (
              <button
                type="button"
                onClick={onOpenWatched}
                className="text-xs font-medium text-white/60 transition hover:text-white"
              >
                View all in Library →
              </button>
            ) : undefined
          }
        />
      )}

      {/* Top 10 Today Ranked Shelf */}
      {discoveryFeed &&
        discoveryFeed.topTen.filter((p) => matchesHomeFilter(p.item.type)).length > 0 && (
        <ShelfRow title="Top 10 Today" subtitle="Charts">
          {discoveryFeed.topTen
            .filter((p) => matchesHomeFilter(p.item.type))
            .map((pick) => (
            <PosterCard
              key={`top10:${pick.item.type}:${pick.item.id}`}
              item={pick.item}
              rank={pick.rank}
              reasonLabel={pick.reasonLabel}
              isWatched={
                watchedSet.has(`${pick.item.type}:${pick.item.id}`) ||
                watchedSet.has(pick.item.id)
              }
              isInLibrary={librarySet.has(`${pick.item.type}:${pick.item.id}`)}
              onQuickToggleWatchlist={handleQuickToggleWatchlist}
              onSelect={onOpenDetail}
            />
          ))}
        </ShelfRow>
      )}

      {/* Because You Watched Row */}
      {becauseYouWatched &&
        becauseYouWatched.items.filter((i) => matchesHomeFilter(i.type)).length > 0 && (
        <VirtualizedPosterShelf
          title={`Because You Watched ${becauseYouWatched.seedTitle}`}
          subtitle="For You"
          variant="landscape"
          items={becauseYouWatched.items.filter((i) => matchesHomeFilter(i.type))}
          watchedSet={watchedSet}
          librarySet={librarySet}
          onQuickToggleWatchlist={handleQuickToggleWatchlist}
          onSelect={onOpenDetail}
        />
      )}

      {/* Genius Browse Mood Shelves */}
      {discoveryFeed &&
        discoveryFeed.moodRows.map((shelf, idx) => {
          const shelfItems = shelf.items.filter((i) => matchesHomeFilter(i.type));
          if (shelfItems.length === 0) return null;
          return (
            <VirtualizedPosterShelf
              key={`mood:${shelf.id}`}
              title={shelf.title}
              subtitle={shelf.subtitle}
              variant={idx % 2 === 0 ? "landscape" : "poster"}
              items={shelfItems}
              watchedSet={watchedSet}
              librarySet={librarySet}
              onQuickToggleWatchlist={handleQuickToggleWatchlist}
              onSelect={onOpenDetail}
            />
          );
        })}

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
        filteredCatalogDefs.map((def, defIdx) => {
          const state = catalogData[def.key];
          const allMetas = state?.metas ?? [];
          const expanded = Boolean(expandedRows[def.key]);
          const visibleMetas = expanded ? allMetas : allMetas.slice(0, INITIAL_ROW_LIMIT);
          const hasMore = !expanded && allMetas.length > INITIAL_ROW_LIMIT;

          return (
            <VirtualizedPosterShelf
              key={def.key}
              title={def.title}
              subtitle={def.mediaType}
              variant={defIdx % 3 === 1 ? "landscape" : "poster"}
              items={visibleMetas}
              loading={state?.loading}
              error={state?.error}
              watchedSet={watchedSet}
              librarySet={librarySet}
              onQuickToggleWatchlist={handleQuickToggleWatchlist}
              onSelect={onOpenDetail}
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
            />
          );
        })
      )}

      <SurpriseMeModal
        pick={surpriseModalPick}
        muted={!settings.hover_preview_sound}
        isInLibrary={
          surpriseModalPick
            ? librarySet.has(`${surpriseModalPick.item.type}:${surpriseModalPick.item.id}`)
            : false
        }
        onClose={() => setSurpriseModalPick(null)}
        onNextPick={() => void handleOpenSurpriseMe()}
        onOpenDetail={onOpenDetail}
        onToggleWatchlist={() => {
          if (surpriseModalPick) void handleQuickToggleWatchlist(surpriseModalPick.item);
        }}
      />
    </div>
  );
}
