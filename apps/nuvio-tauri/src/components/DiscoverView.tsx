import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type {
  AddonWithManifest,
  CatalogResponse,
  ManifestCatalog,
  MetaPreview,
  PlayerSettings,
} from "../types/stremio";
import { useSpatialNav } from "../hooks/useSpatialNav";
import { PosterCard } from "./PosterCard";

interface DiscoverCatalogOption {
  key: string;
  addonName: string;
  manifestUrl: string;
  mediaType: string;
  catalogId: string;
  title: string;
  genres: string[];
  genreRequired: boolean;
  supportsSkip: boolean;
}

interface DiscoverViewProps {
  addons: AddonWithManifest[];
  profileIndex: number;
  settings: PlayerSettings;
  onSettingsChanged: (next: PlayerSettings) => void;
  onOpenDetail: (mediaType: string, id: string) => void;
  onOpenAddons: () => void;
}

function isDiscoverCatalog(cat: ManifestCatalog): boolean {
  for (const extra of cat.extra ?? []) {
    if (!extra.isRequired) continue;
    const name = extra.name.trim().toLowerCase();
    if (name === "search") return false;
    if (name === "genre") {
      if (!extra.options || extra.options.length === 0) return false;
      continue;
    }
    if (name === "skip") continue;
    return false;
  }
  return true;
}

function formatTypeLabel(raw: string): string {
  const lower = raw.trim().toLowerCase();
  if (lower === "movie") return "Movies";
  if (lower === "series") return "Series";
  if (lower === "tv") return "TV";
  if (lower === "anime") return "Anime";
  return raw.charAt(0).toUpperCase() + raw.slice(1);
}

export function DiscoverView({
  addons,
  profileIndex,
  settings,
  onSettingsChanged,
  onOpenDetail,
  onOpenAddons,
}: DiscoverViewProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  useSpatialNav({ enabled: true, containerRef });

  const catalogOptions = useMemo<DiscoverCatalogOption[]>(() => {
    const out: DiscoverCatalogOption[] = [];
    for (const entry of addons) {
      if (!entry.addon.enabled || !entry.manifest) continue;
      for (const cat of entry.manifest.catalogs ?? []) {
        if (!isDiscoverCatalog(cat)) continue;
        const genreExtra = (cat.extra ?? []).find(
          (e) => e.name.trim().toLowerCase() === "genre"
        );
        const supportsSkip = (cat.extra ?? []).some(
          (e) => e.name.trim().toLowerCase() === "skip"
        );
        out.push({
          key: `${entry.addon.manifest_url}|${cat.type}|${cat.id}`,
          addonName: entry.manifest.name,
          manifestUrl: entry.addon.manifest_url,
          mediaType: cat.type,
          catalogId: cat.id,
          title: cat.name?.trim() || cat.id,
          genres: genreExtra?.options ?? [],
          genreRequired: Boolean(genreExtra?.isRequired),
          supportsSkip,
        });
      }
    }
    return out;
  }, [addons]);

  const mediaTypes = useMemo(() => {
    const seen = new Set<string>();
    const list: string[] = [];
    for (const c of catalogOptions) {
      const normalized = c.mediaType.trim().toLowerCase();
      if (normalized && !seen.has(normalized)) {
        seen.add(normalized);
        list.push(normalized);
      }
    }
    return list;
  }, [catalogOptions]);

  const storageKey = `nuvio_discover_filters_p${profileIndex}`;

  const [selectedType, setSelectedType] = useState<string>(() => {
    if (settings.discover_last_type) return settings.discover_last_type;
    try {
      const saved = window.localStorage.getItem(storageKey);
      if (saved) return (JSON.parse(saved) as { type?: string }).type || "all";
    } catch {
      // Ignore storage failures
    }
    return "all";
  });
  const [selectedCatalogKey, setSelectedCatalogKey] = useState<string>(() => {
    if (settings.discover_last_catalog_key) return settings.discover_last_catalog_key;
    try {
      const saved = window.localStorage.getItem(storageKey);
      if (saved) return (JSON.parse(saved) as { catalogKey?: string }).catalogKey || "";
    } catch {
      // Ignore storage failures
    }
    return "";
  });
  const [selectedGenre, setSelectedGenre] = useState<string | null>(() => {
    if (settings.discover_last_genre) return settings.discover_last_genre;
    try {
      const saved = window.localStorage.getItem(storageKey);
      if (saved) return (JSON.parse(saved) as { genre?: string | null }).genre ?? null;
    } catch {
      // Ignore storage failures
    }
    return null;
  });

  const persistTimerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (persistTimerRef.current !== null) {
        window.clearTimeout(persistTimerRef.current);
      }
    };
  }, []);

  useEffect(() => {
    setSelectedType(settings.discover_last_type ?? "all");
    setSelectedCatalogKey(settings.discover_last_catalog_key ?? "");
    setSelectedGenre(settings.discover_last_genre ?? null);
  }, [profileIndex, settings.discover_last_catalog_key, settings.discover_last_genre, settings.discover_last_type]);

  const persistFilters = (nextType: string, nextCatalog: string, nextGenre: string | null) => {
    try {
      window.localStorage.setItem(
        storageKey,
        JSON.stringify({ type: nextType, catalogKey: nextCatalog, genre: nextGenre })
      );
    } catch {
      // Ignore storage failures
    }
    const nextSettings: PlayerSettings = {
      ...settings,
      discover_last_type: nextType === "all" ? null : nextType,
      discover_last_catalog_key: nextCatalog || null,
      discover_last_genre: nextGenre,
    };
    onSettingsChanged(nextSettings);
    if (persistTimerRef.current !== null) {
      window.clearTimeout(persistTimerRef.current);
    }
    persistTimerRef.current = window.setTimeout(() => {
      void invoke<PlayerSettings>("settings_save", { settings: nextSettings }).catch(() => {});
    }, 300);
  };

  const filteredCatalogs = useMemo(() => {
    if (selectedType === "all") return catalogOptions;
    return catalogOptions.filter(
      (c) => c.mediaType.trim().toLowerCase() === selectedType
    );
  }, [catalogOptions, selectedType]);

  const activeCatalog = useMemo(() => {
    return (
      filteredCatalogs.find((c) => c.key === selectedCatalogKey) ??
      filteredCatalogs[0] ??
      null
    );
  }, [filteredCatalogs, selectedCatalogKey]);

  // Ensure genre stays valid whenever active catalog changes
  const effectiveGenre = useMemo(() => {
    if (!activeCatalog) return null;
    if (selectedGenre && activeCatalog.genres.includes(selectedGenre)) {
      return selectedGenre;
    }
    if (activeCatalog.genreRequired) {
      return activeCatalog.genres[0] ?? null;
    }
    return null;
  }, [activeCatalog, selectedGenre]);

  const [items, setItems] = useState<MetaPreview[]>([]);
  const [nextSkip, setNextSkip] = useState<number | null>(null);
  const [loading, setLoading] = useState<boolean>(false);
  const [loadingMore, setLoadingMore] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);

  const filterGenRef = useRef(0);

  useEffect(() => {
    filterGenRef.current += 1;
    setLoadingMore(false);

    if (!activeCatalog) {
      setItems([]);
      setNextSkip(null);
      setLoading(false);
      setError(null);
      return;
    }

    const gen = filterGenRef.current;
    let cancelled = false;
    setLoading(true);
    setError(null);

    invoke<CatalogResponse>("catalog_fetch", {
      manifestUrl: activeCatalog.manifestUrl,
      mediaType: activeCatalog.mediaType,
      catalogId: activeCatalog.catalogId,
      search: null,
      genre: effectiveGenre,
      skip: null,
    })
      .then((res) => {
        if (cancelled || filterGenRef.current !== gen) return;
        setItems(res.metas);
        setNextSkip(res.next_skip);
      })
      .catch((err) => {
        if (cancelled || filterGenRef.current !== gen) return;
        setItems([]);
        setNextSkip(null);
        setError(typeof err === "string" ? err : "Failed to load catalog");
      })
      .finally(() => {
        if (!cancelled && filterGenRef.current === gen) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [activeCatalog, effectiveGenre]);

  const handleLoadMore = async () => {
    if (!activeCatalog || nextSkip === null || loadingMore) return;
    const gen = filterGenRef.current;
    setLoadingMore(true);
    try {
      const res = await invoke<CatalogResponse>("catalog_fetch", {
        manifestUrl: activeCatalog.manifestUrl,
        mediaType: activeCatalog.mediaType,
        catalogId: activeCatalog.catalogId,
        search: null,
        genre: effectiveGenre,
        skip: nextSkip,
      });
      if (filterGenRef.current !== gen) return;
      setItems((prev) => {
        const seen = new Set(prev.map((m) => `${m.type}:${m.id}`));
        const appended = res.metas.filter((m) => !seen.has(`${m.type}:${m.id}`));
        return [...prev, ...appended];
      });
      setNextSkip(res.next_skip);
    } catch (err) {
      if (filterGenRef.current === gen) {
        setError(typeof err === "string" ? err : "Failed to load more items");
      }
    } finally {
      if (filterGenRef.current === gen) {
        setLoadingMore(false);
      }
    }
  };

  return (
    <div ref={containerRef} className="space-y-6 px-10 pt-16 pb-16">
      <div className="flex flex-wrap items-end justify-between gap-4">
        <div>
          <h1 className="text-3xl font-bold tracking-tight text-white">Discover</h1>
          <p className="mt-1 text-xs text-white/55">
            Browse genres, years, and extra addon catalogs with pagination.
          </p>
        </div>

        {/* Media Type Filter Pills */}
        {mediaTypes.length > 0 && (
          <div className="apple-glass flex flex-wrap items-center gap-1 rounded-full p-1">
            <button
              type="button"
              onClick={() => {
                setSelectedType("all");
                persistFilters("all", selectedCatalogKey, selectedGenre);
              }}
              className={`rounded-full px-3.5 py-1 text-xs font-medium transition ${
                selectedType === "all"
                  ? "bg-white text-[#08090C] font-semibold"
                  : "text-white/70 hover:text-white"
              }`}
            >
              All
            </button>
            {mediaTypes.map((mt) => (
              <button
                key={mt}
                type="button"
                onClick={() => {
                  setSelectedType(mt);
                  setSelectedCatalogKey("");
                  setSelectedGenre(null);
                  persistFilters(mt, "", null);
                }}
                className={`rounded-full px-3.5 py-1 text-xs font-medium transition ${
                  selectedType === mt
                    ? "bg-white text-[#08090C] font-semibold"
                    : "text-white/70 hover:text-white"
                }`}
              >
                {formatTypeLabel(mt)}
              </button>
            ))}
          </div>
        )}
      </div>

      {catalogOptions.length === 0 ? (
        <div className="apple-glass max-w-xl space-y-4 rounded-2xl p-8">
          <p className="text-sm font-medium text-white/85">
            No discoverable addon catalogs found.
          </p>
          <p className="text-xs text-white/55">
            Install or enable a Stremio catalog addon to browse movies, series, and genres.
          </p>
          <button
            type="button"
            onClick={onOpenAddons}
            className="apple-pill-cta rounded-full px-5 py-2 text-xs font-semibold"
          >
            Manage Addons
          </button>
        </div>
      ) : (
        <>
          {/* Catalog Selector Bar */}
          <div className="space-y-3">
            <div className="flex flex-wrap items-center gap-2">
              {filteredCatalogs.map((cat) => {
                const active = activeCatalog?.key === cat.key;
                return (
                  <button
                    key={cat.key}
                    type="button"
                    data-focusable="true"
                    onClick={() => {
                      setSelectedCatalogKey(cat.key);
                      setSelectedGenre(null);
                      persistFilters(selectedType, cat.key, null);
                    }}
                    className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                      active
                        ? "bg-white text-[#08090C] font-semibold shadow-sm"
                        : "bg-white/[0.07] text-white/75 hover:bg-white/[0.14] hover:text-white"
                    }`}
                  >
                    <span>{cat.title}</span>
                    <span className="ml-1.5 text-[10px] uppercase opacity-65">
                      {cat.mediaType}
                    </span>
                  </button>
                );
              })}
            </div>

            {/* Genre / Year Filter Pills */}
            {activeCatalog && activeCatalog.genres.length > 0 && (
              <div className="flex flex-wrap items-center gap-1.5">
                {!activeCatalog.genreRequired && (
                  <button
                    type="button"
                    onClick={() => {
                      setSelectedGenre(null);
                      persistFilters(selectedType, activeCatalog.key, null);
                    }}
                    className={`rounded-full px-3 py-1 text-[11px] font-medium transition ${
                      effectiveGenre === null
                        ? "bg-[#0A84FF] text-white font-semibold"
                        : "bg-white/[0.06] text-white/65 hover:bg-white/[0.12] hover:text-white"
                    }`}
                  >
                    All Genres
                  </button>
                )}
                {activeCatalog.genres.map((genre) => {
                  const selected = effectiveGenre === genre;
                  return (
                    <button
                      key={genre}
                      type="button"
                      onClick={() => {
                        setSelectedGenre(genre);
                        persistFilters(selectedType, activeCatalog.key, genre);
                      }}
                      className={`rounded-full px-3 py-1 text-[11px] font-medium transition ${
                        selected
                          ? "bg-[#0A84FF] text-white font-semibold"
                          : "bg-white/[0.06] text-white/65 hover:bg-white/[0.12] hover:text-white"
                      }`}
                    >
                      {genre}
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {error && (
            <div className="rounded-2xl border border-red-500/30 bg-red-950/25 px-5 py-3 text-xs text-red-200">
              {error}
            </div>
          )}

          {loading ? (
            <div className="flex flex-wrap gap-5">
              {Array.from({ length: 12 }).map((_, i) => (
                <div
                  key={i}
                  className="aspect-[2/3] w-[168px] shrink-0 animate-pulse rounded-2xl bg-white/[0.05]"
                />
              ))}
            </div>
          ) : items.length === 0 && !error ? (
            <div className="apple-glass rounded-2xl p-10 text-center text-sm text-white/55">
              No titles returned for this catalog filter.
            </div>
          ) : (
            <>
              <div className="flex flex-wrap gap-5">
                {items.map((meta) => (
                  <PosterCard
                    key={`${meta.type}:${meta.id}`}
                    item={meta}
                    onSelect={onOpenDetail}
                  />
                ))}
              </div>

              {nextSkip !== null && activeCatalog?.supportsSkip && (
                <div className="flex justify-center pt-4">
                  <button
                    type="button"
                    disabled={loadingMore}
                    onClick={() => void handleLoadMore()}
                    className="apple-glass rounded-full px-6 py-2 text-xs font-semibold text-white transition hover:bg-white/[0.18] disabled:opacity-50"
                  >
                    {loadingMore ? "Loading more..." : "Load More"}
                  </button>
                </div>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}
