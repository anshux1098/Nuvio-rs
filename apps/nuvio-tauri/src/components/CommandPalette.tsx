import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { LocalSearchEntry, MetaPreview, SearchAddonGroup } from "../types/stremio";
import { optimizeImageUrl } from "../utils/imageUrl";

export type CommandPaletteActionId =
  | "nav_home"
  | "nav_discover"
  | "nav_calendar"
  | "nav_search"
  | "nav_library"
  | "nav_downloads"
  | "nav_addons"
  | "nav_settings"
  | "action_clear_cache"
  | "nav_diagnostics";

interface QuickAction {
  id: CommandPaletteActionId;
  label: string;
  subtitle: string;
  keywords: string;
  badge: string;
}

const QUICK_ACTIONS: QuickAction[] = [
  {
    id: "nav_home",
    label: "Home",
    subtitle: "Featured hero & home catalogs",
    keywords: "home browse featured",
    badge: "View",
  },
  {
    id: "nav_discover",
    label: "Discover",
    subtitle: "Browse catalogs by type, genre, and year",
    keywords: "discover genres catalog browse filter movies series",
    badge: "View",
  },
  {
    id: "nav_calendar",
    label: "Upcoming Calendar",
    subtitle: "Episode airing schedule from your saved & watched series",
    keywords: "calendar upcoming schedule airing episodes shows",
    badge: "View",
  },
  {
    id: "nav_search",
    label: "Search",
    subtitle: "Search movies, series & anime across all addons",
    keywords: "search find movies series anime query",
    badge: "View",
  },
  {
    id: "nav_library",
    label: "Library",
    subtitle: "Saved movies and series",
    keywords: "library watchlist saved favorites",
    badge: "View",
  },
  {
    id: "nav_downloads",
    label: "Offline Downloads",
    subtitle: "Manage offline saved movies, episodes, pause/resume & play",
    keywords: "downloads offline saved mp4 mkv pause resume",
    badge: "View",
  },
  {
    id: "nav_addons",
    label: "Addons",
    subtitle: "Manage Stremio addons & catalog order",
    keywords: "addons plugins manifests stremio",
    badge: "View",
  },
  {
    id: "nav_settings",
    label: "Settings",
    subtitle: "Playback, subtitles, P2P, Trakt & profiles",
    keywords: "settings preferences audio subtitle trakt",
    badge: "View",
  },
  {
    id: "action_clear_cache",
    label: "Clear Torrent Cache",
    subtitle: "Reclaim disk space from local P2P cache",
    keywords: "clear torrent cache disk storage p2p clean",
    badge: "Action",
  },
  {
    id: "nav_diagnostics",
    label: "Diagnostics",
    subtitle: "App version, GPU profile, logs & updates",
    keywords: "diagnostics logs version update gpu hwdec",
    badge: "Settings",
  },
];

type PaletteEntry =
  | { kind: "action"; key: string; action: QuickAction }
  | { kind: "meta"; key: string; meta: MetaPreview; addonName: string };

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  onAction: (action: CommandPaletteActionId) => void | Promise<void>;
  onOpenDetail: (mediaType: string, id: string) => void;
}

export function CommandPalette({
  open,
  onClose,
  onAction,
  onOpenDetail,
}: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [searching, setSearching] = useState(false);
  const [localResults, setLocalResults] = useState<{ meta: MetaPreview; addonName: string }[]>(
    []
  );
  const [searchResults, setSearchResults] = useState<{ meta: MetaPreview; addonName: string }[]>(
    []
  );
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [actionBusy, setActionBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const listContainerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) {
      setQuery("");
      setLocalResults([]);
      setSearchResults([]);
      setSearching(false);
      setSelectedIndex(0);
      setActionBusy(false);
      return;
    }
    const timer = window.setTimeout(() => {
      inputRef.current?.focus();
    }, 10);
    return () => window.clearTimeout(timer);
  }, [open]);

  // Instant <5ms SQLite FTS5 local search + 250ms debounced network catalog search
  useEffect(() => {
    if (!open) return;
    const trimmed = query.trim();
    if (trimmed.length < 2) {
      setLocalResults([]);
      setSearchResults([]);
      setSearching(false);
      return;
    }

    let cancelled = false;
    invoke<LocalSearchEntry[]>("local_search_query", { query: trimmed, limit: 6 })
      .then((hits) => {
        if (cancelled) return;
        setLocalResults(
          hits.map((h) => ({
            addonName: h.source_kind === "library" ? "Library" : h.source_kind === "history" ? "History" : "Cached",
            meta: {
              id: h.content_id,
              type: h.media_type,
              name: h.name,
              poster: h.poster,
              banner: null,
              background: null,
              landscapePoster: null,
              logo: null,
              posterShape: "poster",
              description: null,
              releaseInfo: h.release_info,
              released: null,
              imdbRating: null,
              genres: [],
              runtime: null,
              status: null,
            },
          }))
        );
      })
      .catch(() => {
        if (!cancelled) setLocalResults([]);
      });

    setSearching(true);
    const timer = window.setTimeout(() => {
      invoke<SearchAddonGroup[]>("search_addons", { query: trimmed })
        .then((groups) => {
          if (cancelled) return;
          const seen = new Set<string>();
          const deduped: { meta: MetaPreview; addonName: string }[] = [];
          for (const g of groups) {
            for (const m of g.metas) {
              const k = `${m.type}:${m.id}`;
              if (seen.has(k)) continue;
              seen.add(k);
              deduped.push({ meta: m, addonName: g.addon_name });
              if (deduped.length >= 8) break;
            }
            if (deduped.length >= 8) break;
          }
          setSearchResults(deduped);
        })
        .catch(() => {
          if (!cancelled) setSearchResults([]);
        })
        .finally(() => {
          if (!cancelled) setSearching(false);
        });
    }, 250);

    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [open, query]);

  const entries = useMemo<PaletteEntry[]>(() => {
    const q = query.trim().toLowerCase();
    const matchedActions = QUICK_ACTIONS.filter((a) => {
      if (!q) return true;
      return (
        a.label.toLowerCase().includes(q) ||
        a.subtitle.toLowerCase().includes(q) ||
        a.keywords.includes(q)
      );
    }).map<PaletteEntry>((action) => ({
      kind: "action",
      key: `action:${action.id}`,
      action,
    }));

    const seenMeta = new Set<string>();
    const matchedMetas: PaletteEntry[] = [];
    for (const item of [...localResults, ...searchResults]) {
      const k = `${item.meta.type}:${item.meta.id}`;
      if (seenMeta.has(k)) continue;
      seenMeta.add(k);
      matchedMetas.push({
        kind: "meta",
        key: `meta:${k}`,
        meta: item.meta,
        addonName: item.addonName,
      });
      if (matchedMetas.length >= 10) break;
    }

    return [...matchedActions, ...matchedMetas];
  }, [localResults, query, searchResults]);

  useEffect(() => {
    setSelectedIndex((prev) => {
      if (entries.length === 0) return 0;
      return Math.min(prev, entries.length - 1);
    });
  }, [entries.length]);

  const executeEntry = useCallback(
    async (entry: PaletteEntry) => {
      if (actionBusy) return;
      if (entry.kind === "meta") {
        onClose();
        onOpenDetail(entry.meta.type, entry.meta.id);
        return;
      }
      setActionBusy(true);
      try {
        await onAction(entry.action.id);
      } finally {
        setActionBusy(false);
        onClose();
      }
    },
    [actionBusy, onAction, onClose, onOpenDetail]
  );

  useEffect(() => {
    if (!open) return;
    const container = listContainerRef.current;
    const target = container?.querySelector<HTMLElement>(
      `[data-palette-index="${selectedIndex}"]`
    );
    target?.scrollIntoView({ block: "nearest" });
  }, [open, selectedIndex, entries.length]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onClose();
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        event.stopPropagation();
        setSelectedIndex((prev) =>
          entries.length === 0 ? 0 : (prev + 1) % entries.length
        );
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        event.stopPropagation();
        setSelectedIndex((prev) =>
          entries.length === 0 ? 0 : (prev - 1 + entries.length) % entries.length
        );
      } else if (event.key === "Enter") {
        const chosen = entries[selectedIndex];
        if (chosen) {
          event.preventDefault();
          event.stopPropagation();
          void executeEntry(chosen);
        }
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [entries, executeEntry, onClose, open, selectedIndex]);

  if (!open) return null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Command Palette"
      onClick={onClose}
      className="fixed inset-0 z-[60] flex items-start justify-center bg-black/60 px-4 pt-[14vh] backdrop-blur-sm"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="apple-glass w-full max-w-xl overflow-hidden rounded-2xl shadow-2xl"
      >
        <div className="flex items-center gap-3 border-b border-white/[0.1] px-4 py-3.5">
          <span aria-hidden="true" className="text-sm text-white/45">
            ⌘
          </span>
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setSelectedIndex(0);
            }}
            placeholder="Jump to a view, action, movie, or series..."
            className="flex-1 bg-transparent text-sm text-white placeholder-white/40 outline-none"
          />
          {searching && (
            <span className="text-[11px] font-medium text-[#8CC8FF]">Searching...</span>
          )}
          <kbd className="rounded-md bg-white/[0.08] px-1.5 py-0.5 font-mono text-[10px] text-white/55">
            ESC
          </kbd>
        </div>

        <div ref={listContainerRef} className="max-h-[55vh] overflow-y-auto p-2">
          {entries.length === 0 ? (
            <div className="px-4 py-8 text-center text-xs text-white/50">
              {searching ? "Searching addons..." : "No matching commands or titles."}
            </div>
          ) : (
            <div className="space-y-1">
              {entries.map((entry, idx) => {
                const selected = idx === selectedIndex;
                if (entry.kind === "action") {
                  return (
                    <button
                      key={entry.key}
                      data-palette-index={idx}
                      type="button"
                      disabled={actionBusy}
                      onMouseEnter={() => setSelectedIndex(idx)}
                      onClick={() => void executeEntry(entry)}
                      className={`flex w-full items-center justify-between gap-3 rounded-xl px-3.5 py-2.5 text-left transition ${
                        selected
                          ? "bg-white text-[#08090C]"
                          : "text-white/85 hover:bg-white/[0.08]"
                      }`}
                    >
                      <div className="min-w-0">
                        <p className="truncate text-xs font-semibold">{entry.action.label}</p>
                        <p
                          className={`truncate text-[11px] ${
                            selected ? "text-black/65" : "text-white/50"
                          }`}
                        >
                          {entry.action.subtitle}
                        </p>
                      </div>
                      <span
                        className={`shrink-0 rounded-full px-2 py-0.5 text-[10px] font-semibold ${
                          selected
                            ? "bg-black/10 text-[#08090C]"
                            : "bg-white/[0.08] text-white/60"
                        }`}
                      >
                        {entry.action.badge}
                      </span>
                    </button>
                  );
                }

                const posterSrc = optimizeImageUrl(entry.meta.poster, "poster");
                return (
                  <button
                    key={entry.key}
                    data-palette-index={idx}
                    type="button"
                    onMouseEnter={() => setSelectedIndex(idx)}
                    onClick={() => void executeEntry(entry)}
                    className={`flex w-full items-center gap-3 rounded-xl px-3 py-2 text-left transition ${
                      selected
                        ? "bg-white text-[#08090C]"
                        : "text-white/85 hover:bg-white/[0.08]"
                    }`}
                  >
                    <div className="h-11 w-8 shrink-0 overflow-hidden rounded-md bg-white/[0.08]">
                      {posterSrc ? (
                        <img
                          src={posterSrc}
                          alt={entry.meta.name}
                          loading="lazy"
                          decoding="async"
                          className="h-full w-full object-cover"
                        />
                      ) : null}
                    </div>
                    <div className="min-w-0 flex-1">
                      <p className="truncate text-xs font-semibold">{entry.meta.name}</p>
                      <p
                        className={`truncate text-[11px] ${
                          selected ? "text-black/65" : "text-white/50"
                        }`}
                      >
                        {[entry.meta.releaseInfo, entry.addonName].filter(Boolean).join(" · ")}
                      </p>
                    </div>
                    <span
                      className={`shrink-0 rounded-full px-2 py-0.5 text-[10px] font-semibold uppercase ${
                        selected
                          ? "bg-black/10 text-[#08090C]"
                          : "bg-white/[0.08] text-white/60"
                      }`}
                    >
                      {entry.meta.type}
                    </span>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between border-t border-white/[0.08] px-4 py-2 text-[10px] text-white/45">
          <div className="flex items-center gap-2.5">
            <span>↑↓ Navigate</span>
            <span className="flex items-center gap-1">
              <kbd className="rounded bg-white/[0.08] px-1.5 py-0.5 font-mono text-[9px] text-white/65">
                Enter
              </kbd>
              <span>Open</span>
            </span>
            <span className="flex items-center gap-1">
              <kbd className="rounded bg-white/[0.08] px-1.5 py-0.5 font-mono text-[9px] text-white/65">
                Esc
              </kbd>
              <span>Close</span>
            </span>
          </div>
          <span>Ctrl+K to toggle</span>
        </div>
      </div>
    </div>
  );
}

export default CommandPalette;
