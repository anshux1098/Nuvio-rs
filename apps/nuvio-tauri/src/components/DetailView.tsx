import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AddonStreamGroup,
  LibraryItem,
  LibraryItemInput,
  LibraryToggleResult,
  MarkWatchedInput,
  MetaDetail,
  MetaPreview,
  MetaResponse,
  MetaTrailer,
  NextEpisodeTargetInfo,
  OfflineDownloadRecord,
  P2pStartResponse,
  PlayerLaunchTarget,
  PlayerSettings,
  StartDownloadInput,
  StreamItem,
  StreamsChunkPayload,
  VideoItem,
  WatchProgressEntry,
} from "../types/stremio";
import { useParallaxTilt } from "../hooks/useParallaxTilt";
import {
  isEphemeralLoopbackProxyUrl,
  prepareHttpStreamForPlayback,
} from "../utils/httpProxy";
import { useSpatialNav } from "../hooks/useSpatialNav";
import { buildOrderedEpisodesQueue, resolveEpisodeIdentity } from "../utils/episodes";
import { optimizeImageUrl } from "../utils/imageUrl";
import { PosterCard } from "./PosterCard";

interface EpisodeCardProps {
  ep: VideoItem;
  isSelected: boolean;
  isWatched: boolean;
  blurSpoiler?: boolean;
  epProgress: WatchProgressEntry | undefined;
  onSelect: () => void;
  onToggleWatched: (e: React.MouseEvent) => void;
}

function EpisodeCard({
  ep,
  isSelected,
  isWatched,
  blurSpoiler = false,
  epProgress,
  onSelect,
  onToggleWatched,
}: EpisodeCardProps) {
  const { cardRef, onPointerEnter, onPointerMove, onPointerLeave } =
    useParallaxTilt<HTMLDivElement>();
  const thumbUrl = optimizeImageUrl(ep.thumbnail, "still");
  const hideSpoiler = blurSpoiler && !isWatched;

  return (
    <div
      role="button"
      tabIndex={0}
      data-focusable="true"
      onClick={onSelect}
      onPointerEnter={onPointerEnter}
      onPointerMove={onPointerMove}
      onPointerLeave={onPointerLeave}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          e.stopPropagation();
          onSelect();
        }
      }}
      className="group flex w-[272px] shrink-0 cursor-pointer flex-col text-left focus:outline-none"
    >
      <div
        ref={cardRef}
        className={`tvos-card relative aspect-video w-full overflow-hidden rounded-2xl bg-white/[0.06] ${
          isSelected ? "ring-2 ring-white" : "ring-1 ring-white/[0.1]"
        }`}
      >
        {thumbUrl ? (
          <img
            src={thumbUrl}
            alt={ep.title}
            loading="lazy"
            decoding="async"
            className={`h-full w-full object-cover transition duration-300 ${
              hideSpoiler ? "scale-105 blur-lg brightness-75" : ""
            }`}
          />
        ) : (
          <div className="flex h-full items-center justify-center text-xs text-white/40">
            S{ep.season ?? 0}E{ep.episode ?? 0}
          </div>
        )}
        {hideSpoiler && (
          <span className="pointer-events-none absolute top-2.5 left-2.5 rounded-full bg-black/80 px-2.5 py-0.5 text-[10px] font-medium text-white/75">
            Spoiler Hidden
          </span>
        )}
        <div className="tvos-card-glare pointer-events-none absolute inset-0 rounded-2xl" />
        <div className="absolute inset-0 bg-gradient-to-t from-black/75 via-transparent to-transparent" />
        <button
          type="button"
          onClick={onToggleWatched}
          className={`absolute top-2.5 right-2.5 z-10 rounded-full px-2.5 py-0.5 text-[10px] font-semibold transition ${
            isWatched
              ? "bg-emerald-500/90 text-white"
              : "bg-black/80 text-white/80 opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 hover:bg-white hover:text-[#08090C]"
          }`}
        >
          {isWatched ? "✓ Watched" : "Mark Watched"}
        </button>
        <span className="absolute bottom-2.5 left-3 rounded-full bg-black/80 px-2 py-0.5 text-[10px] font-semibold text-white/90">
          EP {ep.episode ?? 0}
        </span>
        {ep.runtimeMinutes != null && (
          <span className="absolute right-3 bottom-2.5 text-[10px] font-medium text-white/75">
            {ep.runtimeMinutes}m
          </span>
        )}
        {epProgress && !isWatched && (
          <div className="absolute inset-x-0 bottom-0 h-[3px] bg-white/20">
            <div
              className="h-full bg-[#0A84FF]"
              style={{
                width: `${Math.min(100, Math.max(3, epProgress.progress_percent))}%`,
              }}
            />
          </div>
        )}
      </div>
      <p className="mt-2.5 truncate text-[13px] font-medium text-[#F5F5F7] group-hover:text-white group-focus-visible:text-white">
        {ep.title}
      </p>
      {ep.overview && (
        <p className="mt-0.5 line-clamp-2 text-[12px] text-white/50">
          {hideSpoiler ? "Episode synopsis hidden until watched." : ep.overview}
        </p>
      )}
    </div>
  );
}

interface DetailViewProps {
  mediaType: string;
  contentId: string;
  libraryItems: LibraryItem[];
  continueWatching: WatchProgressEntry[];
  watchedKeys: string[];
  settings?: PlayerSettings;
  p2pEnabled?: boolean;
  blurUnwatchedEpisodes?: boolean;
  onBack: () => void;
  onOpenDetail?: (mediaType: string, id: string) => void;
  onLibraryChanged: () => void;
  onProgressChanged: () => void;
  onPlayTarget: (target: PlayerLaunchTarget) => void;
}

type StreamKind = "http" | "p2p" | "other";
type StreamTabFilter = "all" | "4k_direct" | "direct" | "p2p";
type StreamChipFilter = "4k" | "1080p" | "hdr";

function addonGroupKey(group: AddonStreamGroup): string {
  return `${group.addon_id}:${group.manifest_url}`;
}

function buildEpisodeKey(
  contentId: string,
  season: number | null,
  episode: number | null
): string {
  return season != null && episode != null
    ? `${contentId}_s${season}e${episode}`
    : contentId;
}

function matchesStreamTab(stream: StreamItem, tab: StreamTabFilter): boolean {
  if (tab === "all") return true;
  const info = classifyStream(stream);
  const isDirectOrCached =
    info.kind === "http" || Boolean(stream.score?.is_direct || stream.score?.is_cached);
  if (tab === "4k_direct") return isDirectOrCached && matchesStreamChip(stream, "4k");
  if (tab === "direct") return isDirectOrCached;
  return info.kind === "p2p" && !stream.score?.is_cached;
}

function streamCombinedText(stream: StreamItem): string {
  return [
    stream.name ?? "",
    stream.title ?? "",
    stream.description ?? "",
    ...(stream.score?.badges ?? []),
  ]
    .join(" ")
    .toLowerCase();
}

function matchesStreamChip(stream: StreamItem, chip: StreamChipFilter): boolean {
  const res = stream.score?.resolution?.toLowerCase() ?? "";
  const badges = (stream.score?.badges ?? []).map((b) => b.toLowerCase());
  const text = streamCombinedText(stream);

  if (chip === "4k") {
    return res === "2160p" || badges.includes("4k") || /\b(2160p|4k|uhd)\b/.test(text);
  }
  if (chip === "1080p") {
    return res === "1080p" || badges.includes("1080p") || /\b1080p\b/.test(text);
  }
  return (
    badges.some((b) => b.includes("hdr") || b === "dv") ||
    /\b(hdr|hdr10|hdr10\+|dolby\s*vision|dovi|\bdv\b)\b/.test(text)
  );
}

function classifyStream(stream: StreamItem): {
  kind: StreamKind;
  badge: string;
  playableUrl: string | null;
} {
  const rawUrl = stream.url?.trim() ?? null;
  if (rawUrl) {
    const lower = rawUrl.toLowerCase();
    if (lower.startsWith("magnet:") || lower.startsWith("torrent://")) {
      return { kind: "p2p", badge: "P2P", playableUrl: null };
    }
    if (lower.startsWith("http://") || lower.startsWith("https://")) {
      const label =
        stream.type === "hls" || lower.includes(".m3u8") ? "HLS" : "Direct";
      return { kind: "http", badge: label, playableUrl: rawUrl };
    }
  }
  if (stream.infoHash && stream.infoHash.trim() !== "") {
    return { kind: "p2p", badge: "P2P", playableUrl: null };
  }
  if (stream.nzbUrl) {
    return { kind: "other", badge: "Usenet", playableUrl: null };
  }
  if (stream.ytId) {
    return { kind: "other", badge: "YouTube", playableUrl: null };
  }
  if (stream.externalUrl) {
    return { kind: "other", badge: "External", playableUrl: null };
  }
  return { kind: "other", badge: "Unavailable", playableUrl: null };
}

function resolutionRank(res: string | null | undefined): number {
  switch ((res ?? "").trim().toLowerCase()) {
    case "4k":
    case "2160p":
    case "uhd":
      return 4;
    case "1080p":
    case "fhd":
      return 3;
    case "720p":
    case "hd":
      return 2;
    case "480p":
    case "sd":
      return 1;
    default:
      return 0;
  }
}

function formatStreamSize(bytes: number | null | undefined): string | null {
  if (!bytes || !Number.isFinite(bytes) || bytes <= 0) return null;
  const gib = bytes / (1024 * 1024 * 1024);
  if (gib >= 1) return `${gib.toFixed(1)} GB`;
  const mib = bytes / (1024 * 1024);
  return `${Math.round(mib)} MB`;
}

interface PackReuseHint {
  infoHash?: string | null;
  bingeGroup?: string | null;
}

const SEASON_PACK_REGEX =
  /\b(s\d{1,2}(?!\s*e\d{1,3})\b|season\s*\d{1,2}|complete\s*(?:series|season|collection)|batch|pack)\b/i;

function readLastPackHint(contentId: string): PackReuseHint | null {
  try {
    const raw = window.localStorage.getItem(`nuvio_last_pack_${contentId}`);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as PackReuseHint;
    return parsed && typeof parsed === "object" ? parsed : null;
  } catch {
    return null;
  }
}

function saveLastPackHint(contentId: string, stream: StreamItem): void {
  const infoHash = stream.infoHash?.trim().toLowerCase() || null;
  const bingeGroup = stream.behaviorHints?.bingeGroup?.trim() || null;
  if (!infoHash && !bingeGroup) return;
  try {
    window.localStorage.setItem(
      `nuvio_last_pack_${contentId}`,
      JSON.stringify({ infoHash, bingeGroup })
    );
  } catch {
    // ignore storage quota errors
  }
}

function classifyPackReuse(
  stream: StreamItem,
  isEpisodic: boolean,
  lastPack: PackReuseHint | null
): "instant_pack" | "pack" | null {
  if (!isEpisodic) return null;
  const streamHash = stream.infoHash?.trim().toLowerCase() || null;
  const streamBinge = stream.behaviorHints?.bingeGroup?.trim() || null;
  if (
    lastPack &&
    ((lastPack.infoHash && streamHash && lastPack.infoHash === streamHash) ||
      (lastPack.bingeGroup && streamBinge && lastPack.bingeGroup === streamBinge))
  ) {
    return "instant_pack";
  }
  const combined = [
    stream.name ?? "",
    stream.title ?? "",
    stream.description ?? "",
    stream.behaviorHints?.filename ?? "",
  ].join(" ");
  if (
    (streamHash && stream.fileIdx != null) ||
    SEASON_PACK_REGEX.test(combined)
  ) {
    return "pack";
  }
  return null;
}

function selectAutoPlayStream(
  streams: StreamItem[],
  settings: PlayerSettings | undefined,
  allowP2p: boolean
): StreamItem | null {
  const maxCap = resolutionRank(settings?.auto_select_max_resolution) || 5;
  const maxBytes =
    settings?.auto_select_max_size_gb && settings.auto_select_max_size_gb > 0
      ? settings.auto_select_max_size_gb * 1024 * 1024 * 1024
      : null;

  const scored = streams
    .filter((s) => {
      const c = classifyStream(s);
      if (c.kind !== "http" && !(allowP2p && c.kind === "p2p")) return false;
      if (resolutionRank(s.score?.resolution) > maxCap) return false;
      const badges = s.score?.badges ?? [];
      if (settings?.auto_select_exclude_dv && badges.includes("DV")) return false;
      if (
        settings?.auto_select_exclude_hdr &&
        (badges.includes("HDR") || badges.includes("HDR10+"))
      ) {
        return false;
      }
      if (maxBytes !== null && s.score?.size_bytes && s.score.size_bytes > maxBytes) {
        return false;
      }
      return true;
    })
    .map((s) => {
      const cachedBonus =
        (settings?.auto_select_prefer_cached ?? true) &&
        (s.score?.is_direct || s.score?.is_cached)
          ? 500
          : 0;
      return { stream: s, weight: (s.score?.score ?? 0) + cachedBonus };
    });

  scored.sort((a, b) => b.weight - a.weight);
  return scored[0]?.stream ?? null;
}

export function DetailView({
  mediaType,
  contentId,
  libraryItems,
  continueWatching,
  watchedKeys,
  settings,
  p2pEnabled = true,
  blurUnwatchedEpisodes = false,
  onBack,
  onOpenDetail,
  onLibraryChanged,
  onProgressChanged,
  onPlayTarget,
}: DetailViewProps) {
  const [meta, setMeta] = useState<MetaDetail | null>(null);
  const [loadingMeta, setLoadingMeta] = useState(true);
  const [metaError, setMetaError] = useState<string | null>(null);

  const [selectedSeason, setSelectedSeason] = useState<number>(1);
  const [selectedEpisode, setSelectedEpisode] = useState<VideoItem | null>(null);

  const [streamGroups, setStreamGroups] = useState<AddonStreamGroup[]>([]);
  const [loadingStreams, setLoadingStreams] = useState(false);
  const [fetchingMoreStreams, setFetchingMoreStreams] = useState(false);
  const [streamError, setStreamError] = useState<string | null>(null);
  const [streamNotice, setStreamNotice] = useState<string | null>(null);
  const [p2pStartingTitle, setP2pStartingTitle] = useState<string | null>(null);
  const httpStartingRef = useRef(false);
  const [streamTab, setStreamTab] = useState<StreamTabFilter>("all");
  const [activeChips, setActiveChips] = useState<StreamChipFilter[]>([]);
  const [activeAddonFilter, setActiveAddonFilter] = useState<string>("all");
  const [logoFailed, setLogoFailed] = useState(false);
  const [activeTrailer, setActiveTrailer] = useState<MetaTrailer | null>(null);
  const [infoModalOpen, setInfoModalOpen] = useState(false);
  const [instantCurtainActive, setInstantCurtainActive] = useState(false);
  const [relatedItems, setRelatedItems] = useState<MetaPreview[]>([]);
  const [actionError, setActionError] = useState<string | null>(null);
  const [batchBusy, setBatchBusy] = useState<string | null>(null);
  const streamsSectionRef = useRef<HTMLElement | null>(null);
  const detailContainerRef = useRef<HTMLDivElement | null>(null);
  const continueWatchingRef = useRef(continueWatching);
  continueWatchingRef.current = continueWatching;

  useSpatialNav({
    enabled: true,
    containerRef: detailContainerRef,
    onEscape: () => {
      if (instantCurtainActive) {
        setInstantCurtainActive(false);
      } else if (infoModalOpen) {
        setInfoModalOpen(false);
      } else if (activeTrailer) {
        setActiveTrailer(null);
      } else {
        onBack();
      }
    },
  });

  const isSaved = useMemo(
    () =>
      libraryItems.some(
        (item) =>
          item.content_id === contentId &&
          item.content_type.toLowerCase() === mediaType.toLowerCase()
      ),
    [contentId, libraryItems, mediaType]
  );

  useEffect(() => {
    let cancelled = false;
    setLoadingMeta(true);
    setMetaError(null);
    setMeta(null);
    setLogoFailed(false);
    setActiveTrailer(null);
    setInfoModalOpen(false);
    setInstantCurtainActive(false);
    setRelatedItems([]);
    setSelectedEpisode(null);
    setStreamGroups([]);
    setStreamNotice(null);
    setActionError(null);
    setStreamTab("all");
    setActiveChips([]);
    setActiveAddonFilter("all");

    invoke<MetaResponse>("meta_fetch", { mediaType, id: contentId })
      .then((res) => {
        if (cancelled) return;
        setMeta(res.meta);
        void invoke<MetaPreview[]>("meta_related", {
          mediaType: res.meta.type,
          id: res.meta.id,
          title: res.meta.name,
          genres: res.meta.genres,
        })
          .then((related) => {
            if (!cancelled) setRelatedItems(related);
          })
          .catch(() => {});
        if (res.meta.videos.length > 0) {
          const grouped = new Map<number, VideoItem[]>();
          for (const v of res.meta.videos) {
            const seasonNum = v.season ?? 0;
            const arr = grouped.get(seasonNum) ?? [];
            arr.push(v);
            grouped.set(seasonNum, arr);
          }
          for (const arr of grouped.values()) {
            arr.sort((a, b) => (a.episode ?? 0) - (b.episode ?? 0));
          }
          const seasonsSorted = Array.from(grouped.keys()).sort((a, b) =>
            a === 0 ? 1 : b === 0 ? -1 : a - b
          );

          const cwMatch = continueWatchingRef.current.find(
            (cw) => cw.content_id === contentId
          );
          const cwEp = cwMatch
            ? res.meta.videos.find((v) => {
                const epIdentity = resolveEpisodeIdentity({
                  imdbId: res.meta.imdbId,
                  contentId: res.meta.id,
                  videoId: v.id,
                  seasonNumber: v.season ?? null,
                  episodeNumber: v.episode ?? null,
                });
                return (
                  v.id === cwMatch.video_id ||
                  (cwMatch.season_number != null &&
                    cwMatch.episode_number != null &&
                    epIdentity.season === cwMatch.season_number &&
                    epIdentity.episode === cwMatch.episode_number)
                );
              })
            : undefined;

          const initialSeason = cwEp
            ? (cwEp.season ?? 0)
            : seasonsSorted.includes(1)
              ? 1
              : (seasonsSorted[0] ?? 0);
          const sortedSeasonEps = grouped.get(initialSeason) ?? [];
          const firstEp = cwEp ?? sortedSeasonEps[0] ?? res.meta.videos[0] ?? null;
          setSelectedSeason(initialSeason);
          setSelectedEpisode(firstEp);
        }
      })
      .catch((err) => {
        if (cancelled) return;
        setMetaError(typeof err === "string" ? err : "Failed to load details");
      })
      .finally(() => {
        if (!cancelled) setLoadingMeta(false);
      });

    return () => {
      cancelled = true;
    };
  }, [contentId, mediaType]);

  const activeVideoId = useMemo(() => {
    if (!meta) return null;
    if (meta.videos.length > 0) {
      return selectedEpisode?.id ?? null;
    }
    return meta.id;
  }, [meta, selectedEpisode]);

  useEffect(() => {
    if (!meta || !activeVideoId) return;

    if (selectedEpisode && selectedEpisode.streams.length > 0) {
      setStreamGroups([
        {
          addon_id: "meta_embedded",
          addon_name: "Embedded Streams",
          manifest_url: "",
          streams: selectedEpisode.streams,
        },
      ]);
      setLoadingStreams(false);
      setFetchingMoreStreams(false);
      setStreamError(null);
      return;
    }

    let cancelled = false;
    let unlisten: (() => void) | undefined;
    const requestId = `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
    setStreamGroups([]);
    setLoadingStreams(true);
    setFetchingMoreStreams(true);
    setStreamError(null);
    setStreamNotice(null);

    const startFetch = async () => {
      try {
        const fn = await listen<StreamsChunkPayload>("nuvio://streams-chunk", (event) => {
          if (cancelled || event.payload.request_id !== requestId) return;
          const chunk = event.payload.group;
          setStreamGroups((prev) => {
            const withoutDup = prev.filter(
              (g) => !(g.addon_id === chunk.addon_id && g.manifest_url === chunk.manifest_url)
            );
            return [...withoutDup, chunk];
          });
          setLoadingStreams(false);
        });
        if (cancelled) {
          fn();
          return;
        }
        unlisten = fn;
      } catch {
        // Ignore event listener errors outside Tauri runtime
      }

      try {
        const finalGroups = await invoke<AddonStreamGroup[]>("streams_fetch_progressive", {
          requestId,
          mediaType: meta.type,
          videoId: activeVideoId,
        });
        if (!cancelled) {
          setStreamGroups(finalGroups);
        }
      } catch (err) {
        if (!cancelled) {
          setStreamError(typeof err === "string" ? err : "Failed to fetch streams");
        }
      } finally {
        if (!cancelled) {
          setLoadingStreams(false);
          setFetchingMoreStreams(false);
        }
      }
    };

    void startFetch();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [activeVideoId, meta, selectedEpisode]);

  const episodesBySeason = useMemo(() => {
    const grouped = new Map<number, VideoItem[]>();
    if (!meta) return grouped;
    for (const v of meta.videos) {
      const seasonNum = v.season ?? 0;
      let list = grouped.get(seasonNum);
      if (!list) {
        list = [];
        grouped.set(seasonNum, list);
      }
      list.push(v);
    }
    for (const list of grouped.values()) {
      list.sort((a, b) => (a.episode ?? 0) - (b.episode ?? 0));
    }
    return grouped;
  }, [meta]);

  const seasons = useMemo(() => {
    return Array.from(episodesBySeason.keys()).sort((a, b) =>
      a === 0 ? 1 : b === 0 ? -1 : a - b
    );
  }, [episodesBySeason]);

  const episodesForSeason = useMemo(() => {
    return episodesBySeason.get(selectedSeason) ?? [];
  }, [episodesBySeason, selectedSeason]);

  const orderedEpisodesQueue = useMemo<NextEpisodeTargetInfo[]>(() => {
    if (!meta || meta.videos.length === 0) return [];
    return buildOrderedEpisodesQueue(meta.videos, meta.background ?? null);
  }, [meta]);

  const streamFilterCounts = useMemo(() => {
    const all = streamGroups.flatMap((g) => g.streams);
    return {
      all: all.length,
      "4k_direct": all.filter((s) => matchesStreamTab(s, "4k_direct")).length,
      direct: all.filter((s) => matchesStreamTab(s, "direct")).length,
      p2p: all.filter((s) => matchesStreamTab(s, "p2p")).length,
      "4k": all.filter((s) => matchesStreamChip(s, "4k")).length,
      "1080p": all.filter((s) => matchesStreamChip(s, "1080p")).length,
      hdr: all.filter((s) => matchesStreamChip(s, "hdr")).length,
    };
  }, [streamGroups]);

  const direct4kPicks = useMemo(() => {
    const picks: Array<{ stream: StreamItem; addonName: string }> = [];
    for (const group of streamGroups) {
      for (const stream of group.streams) {
        if (matchesStreamTab(stream, "4k_direct")) {
          picks.push({ stream, addonName: group.addon_name });
        }
      }
    }
    picks.sort((a, b) => (b.stream.score?.score ?? 0) - (a.stream.score?.score ?? 0));
    return picks.slice(0, 6);
  }, [streamGroups]);

  const filteredStreamGroups = useMemo(() => {
    return streamGroups
      .filter((group) => activeAddonFilter === "all" || addonGroupKey(group) === activeAddonFilter)
      .map((group) => {
        const streams = group.streams
          .filter((s) => {
            if (!matchesStreamTab(s, streamTab)) return false;
            return activeChips.every((chip) => matchesStreamChip(s, chip));
          })
          .sort((a, b) => (b.score?.score ?? 0) - (a.score?.score ?? 0));
        return { ...group, streams };
      })
      .filter((group) => group.streams.length > 0);
  }, [activeAddonFilter, activeChips, streamGroups, streamTab]);

  const filteredStreamCount = useMemo(
    () => filteredStreamGroups.reduce((acc, g) => acc + g.streams.length, 0),
    [filteredStreamGroups]
  );

  const toggleStreamChip = (chip: StreamChipFilter) => {
    setActiveChips((prev) =>
      prev.includes(chip) ? prev.filter((c) => c !== chip) : [...prev, chip]
    );
  };

  const handleToggleEpisodeWatched = async (
    e: React.MouseEvent,
    ep: VideoItem,
    alreadyWatched: boolean
  ) => {
    e.stopPropagation();
    if (!meta) return;
    setActionError(null);
    const resolvedEp = resolveEpisodeIdentity({
      imdbId: meta.imdbId,
      contentId: meta.id,
      videoId: ep.id,
      seasonNumber: ep.season ?? null,
      episodeNumber: ep.episode ?? null,
    });
    const key = buildEpisodeKey(meta.id, resolvedEp.season, resolvedEp.episode);
    try {
      if (alreadyWatched) {
        await invoke("watch_progress_remove", { progressKey: key });
      } else {
        const payload: MarkWatchedInput = {
          content_id: meta.id,
          content_type: meta.type,
          video_id: ep.id,
          title: meta.name,
          poster: meta.poster,
          backdrop: ep.thumbnail ?? meta.background,
          season_number: resolvedEp.season,
          episode_number: resolvedEp.episode,
          episode_title: ep.title,
          duration_ms: ep.runtimeMinutes ? ep.runtimeMinutes * 60_000 : null,
        };
        await invoke("watch_progress_mark_watched", { entry: payload });
      }
      onProgressChanged();
    } catch (err) {
      setActionError(typeof err === "string" ? err : "Failed to update watched state");
    }
  };

  const isCurrentTitleWatched = useMemo(() => {
    if (!meta) return false;
    if (meta.videos.length === 0) {
      return (
        watchedKeys.includes(meta.id) ||
        (meta.imdbId ? watchedKeys.includes(meta.imdbId) : false)
      );
    }
    if (selectedEpisode) {
      const resolvedEp = resolveEpisodeIdentity({
        imdbId: meta.imdbId,
        contentId: meta.id,
        videoId: selectedEpisode.id,
        seasonNumber: selectedEpisode.season ?? null,
        episodeNumber: selectedEpisode.episode ?? null,
      });
      const epKey = buildEpisodeKey(meta.id, resolvedEp.season, resolvedEp.episode);
      const imdbEpKey = resolvedEp.imdbId
        ? buildEpisodeKey(resolvedEp.imdbId, resolvedEp.season, resolvedEp.episode)
        : null;
      return (
        watchedKeys.includes(epKey) ||
        (imdbEpKey !== null && watchedKeys.includes(imdbEpKey))
      );
    }
    return watchedKeys.some((k) => k === meta.id || k.startsWith(`${meta.id}_s`));
  }, [meta, selectedEpisode, watchedKeys]);

  const handleToggleHeroWatched = async () => {
    if (!meta) return;
    if (meta.videos.length > 0 && selectedEpisode) {
      const fakeEvent = { stopPropagation: () => {} } as React.MouseEvent;
      await handleToggleEpisodeWatched(fakeEvent, selectedEpisode, isCurrentTitleWatched);
      return;
    }
    setActionError(null);
    try {
      if (isCurrentTitleWatched) {
        await invoke("watch_progress_remove", { progressKey: meta.id });
        if (meta.imdbId && meta.imdbId !== meta.id) {
          await invoke("watch_progress_remove", { progressKey: meta.imdbId }).catch(() => {});
        }
      } else {
        const runtimeMins = meta.runtime ? Number.parseInt(meta.runtime, 10) : NaN;
        const payload: MarkWatchedInput = {
          content_id: meta.id,
          content_type: meta.type,
          video_id: meta.id,
          title: meta.name,
          poster: meta.poster,
          backdrop: meta.background,
          season_number: null,
          episode_number: null,
          episode_title: null,
          duration_ms: Number.isFinite(runtimeMins) && runtimeMins > 0 ? runtimeMins * 60_000 : null,
        };
        await invoke("watch_progress_mark_watched", { entry: payload });
      }
      onProgressChanged();
      onLibraryChanged();
    } catch (err) {
      setActionError(typeof err === "string" ? err : "Failed to update watched state");
    }
  };

  const allSeasonEpisodesWatched = useMemo(() => {
    if (!meta || episodesForSeason.length === 0) return false;
    return episodesForSeason.every((ep) => {
      const resolvedEp = resolveEpisodeIdentity({
        imdbId: meta.imdbId,
        contentId: meta.id,
        videoId: ep.id,
        seasonNumber: ep.season ?? null,
        episodeNumber: ep.episode ?? null,
      });
      const epKey = buildEpisodeKey(meta.id, resolvedEp.season, resolvedEp.episode);
      const imdbEpKey = resolvedEp.imdbId
        ? buildEpisodeKey(resolvedEp.imdbId, resolvedEp.season, resolvedEp.episode)
        : null;
      return (
        watchedKeys.includes(epKey) ||
        (imdbEpKey !== null && watchedKeys.includes(imdbEpKey))
      );
    });
  }, [episodesForSeason, meta, watchedKeys]);

  const handleToggleSeasonWatched = async () => {
    if (!meta || episodesForSeason.length === 0) return;
    setActionError(null);
    setBatchBusy("Marking season...");
    try {
      for (const ep of episodesForSeason) {
        const resolvedEp = resolveEpisodeIdentity({
          imdbId: meta.imdbId,
          contentId: meta.id,
          videoId: ep.id,
          seasonNumber: ep.season ?? null,
          episodeNumber: ep.episode ?? null,
        });
        const epKey = buildEpisodeKey(meta.id, resolvedEp.season, resolvedEp.episode);
        if (allSeasonEpisodesWatched) {
          await invoke("watch_progress_remove", { progressKey: epKey }).catch(() => {});
        } else {
          const payload: MarkWatchedInput = {
            content_id: meta.id,
            content_type: meta.type,
            video_id: ep.id,
            title: meta.name,
            poster: meta.poster,
            backdrop: ep.thumbnail ?? meta.background,
            season_number: resolvedEp.season,
            episode_number: resolvedEp.episode,
            episode_title: ep.title,
            duration_ms: ep.runtimeMinutes ? ep.runtimeMinutes * 60_000 : null,
          };
          await invoke("watch_progress_mark_watched", { entry: payload });
        }
      }
      onProgressChanged();
      onLibraryChanged();
    } catch (err) {
      setActionError(typeof err === "string" ? err : "Failed to update season watched state");
    } finally {
      setBatchBusy(null);
    }
  };

  const handleDownloadSeason = async () => {
    if (!meta || episodesForSeason.length === 0) return;
    setStreamNotice(null);
    setStreamError(null);
    let queued = 0;
    let skipped = 0;
    try {
      for (let i = 0; i < episodesForSeason.length; i += 1) {
        const ep = episodesForSeason[i];
        setBatchBusy(`Queueing ${i + 1}/${episodesForSeason.length}...`);
        let bestStream: StreamItem | null = null;
        if (ep.streams && ep.streams.length > 0) {
          bestStream = selectAutoPlayStream(ep.streams, settings, p2pEnabled !== false);
        } else {
          const groups = await invoke<AddonStreamGroup[]>("streams_fetch", {
            mediaType: meta.type,
            videoId: ep.id,
          }).catch(() => []);
          const all = groups.flatMap((g) => g.streams);
          bestStream = selectAutoPlayStream(all, settings, p2pEnabled !== false);
        }
        if (!bestStream) {
          skipped += 1;
          continue;
        }
        const classified = classifyStream(bestStream);
        const resolvedEp = resolveEpisodeIdentity({
          imdbId: meta.imdbId,
          contentId: meta.id,
          videoId: ep.id,
          seasonNumber: ep.season ?? null,
          episodeNumber: ep.episode ?? null,
        });
        const input: StartDownloadInput = {
          contentId: meta.id,
          contentType: meta.type,
          videoId: ep.id,
          title: meta.name,
          episodeTitle: ep.title,
          seasonNumber: resolvedEp.season ?? ep.season ?? null,
          episodeNumber: resolvedEp.episode ?? ep.episode ?? null,
          poster: meta.poster,
          backdrop: ep.thumbnail ?? meta.background,
          url: classified.playableUrl ?? bestStream.url ?? null,
          headers: bestStream.behaviorHints?.proxyHeaders?.request ?? null,
          infoHash: bestStream.infoHash ?? null,
          fileIdx: bestStream.fileIdx ?? null,
          fileMustInclude:
            bestStream.fileMustInclude ?? bestStream.behaviorHints?.filename ?? null,
          sources: bestStream.sources ?? null,
          suggestedFileName:
            bestStream.behaviorHints?.filename ??
            bestStream.title ??
            bestStream.name ??
            null,
          totalBytes: bestStream.score?.size_bytes ?? null,
        };
        await invoke<OfflineDownloadRecord>("downloads_start", { input });
        queued += 1;
      }
      setStreamNotice(
        `Queued ${queued} episode${queued === 1 ? "" : "s"} for offline download${
          skipped > 0 ? ` (${skipped} skipped — no matching stream)` : ""
        }.`
      );
    } catch (err) {
      setStreamError(typeof err === "string" ? err : "Failed to queue season downloads");
    } finally {
      setBatchBusy(null);
    }
  };

  const activeProgress = useMemo(() => {
    if (!meta || !activeVideoId) return null;
    const selectedIdentity = resolveEpisodeIdentity({
      imdbId: meta.imdbId,
      contentId: meta.id,
      videoId: activeVideoId,
      seasonNumber: selectedEpisode?.season ?? null,
      episodeNumber: selectedEpisode?.episode ?? null,
    });
    return (
      continueWatching.find(
        (entry) =>
          entry.video_id === activeVideoId ||
          (entry.content_id === meta.id &&
            entry.season_number === selectedIdentity.season &&
            entry.episode_number === selectedIdentity.episode)
      ) ?? null
    );
  }, [activeVideoId, continueWatching, meta, selectedEpisode]);

  const topPlayableStream = useMemo(() => {
    const all = streamGroups.flatMap((g) => g.streams);
    if (settings?.auto_select_enabled) {
      return selectAutoPlayStream(all, settings, p2pEnabled !== false);
    }
    const sorted = [...all].sort((a, b) => (b.score?.score ?? 0) - (a.score?.score ?? 0));
    return (
      sorted.find((s) => {
        const c = classifyStream(s);
        return c.kind === "http" || (c.kind === "p2p" && p2pEnabled !== false);
      }) ?? null
    );
  }, [p2pEnabled, settings, streamGroups]);

  const externalPlayerEnabled = Boolean(
    settings &&
      ((settings.external_player_preset && settings.external_player_preset !== "none") ||
        settings.external_player_path)
  );

  const handleQueueDownload = async (stream: StreamItem) => {
    if (!meta || !activeVideoId) return;
    const classified = classifyStream(stream);
    setStreamNotice(null);
    setStreamError(null);

    const isHttp = classified.kind === "http";
    const isP2p = classified.kind === "p2p";
    if (!isHttp && (!isP2p || p2pEnabled === false)) {
      setStreamNotice("Only HTTP(S) or enabled P2P streams can be saved offline.");
      return;
    }

    try {
      const resolvedEp = selectedEpisode
        ? resolveEpisodeIdentity({
            imdbId: meta.imdbId,
            contentId: meta.id,
            videoId: selectedEpisode.id,
            seasonNumber: selectedEpisode.season,
            episodeNumber: selectedEpisode.episode,
          })
        : null;
      const input: StartDownloadInput = {
        contentId: meta.id,
        contentType: meta.type,
        videoId: activeVideoId,
        title: meta.name,
        episodeTitle: selectedEpisode?.title ?? null,
        seasonNumber: resolvedEp?.season ?? selectedEpisode?.season ?? null,
        episodeNumber: resolvedEp?.episode ?? selectedEpisode?.episode ?? null,
        poster: meta.poster,
        backdrop: selectedEpisode?.thumbnail ?? meta.background,
        url: classified.playableUrl ?? stream.url ?? null,
        headers: stream.behaviorHints?.proxyHeaders?.request ?? null,
        infoHash: stream.infoHash ?? null,
        fileIdx: stream.fileIdx ?? null,
        fileMustInclude:
          stream.fileMustInclude ?? stream.behaviorHints?.filename ?? null,
        sources: stream.sources ?? null,
        suggestedFileName:
          stream.behaviorHints?.filename ??
          stream.title ??
          stream.name ??
          null,
        totalBytes: stream.score?.size_bytes ?? null,
      };
      const record = await invoke<OfflineDownloadRecord>("downloads_start", { input });
      setStreamNotice(`Queued offline download: ${record.file_name}`);
    } catch (err) {
      setStreamError(
        typeof err === "string" ? err : "Failed to queue offline download"
      );
    }
  };

  const handleLaunchExternalPlayer = async (stream: StreamItem) => {
    if (!meta) return;
    const classified = classifyStream(stream);
    setStreamNotice(null);
    setStreamError(null);

    let startedP2pSessionId: string | null = null;
    try {
      let launchUrl = classified.playableUrl;
      if (!launchUrl && classified.kind === "p2p") {
        if (p2pEnabled === false) {
          setStreamNotice("P2P torrent streaming is disabled in Settings.");
          return;
        }
        setP2pStartingTitle(stream.name ?? stream.title ?? meta.name);
        const magnetUri =
          stream.url && stream.url.toLowerCase().startsWith("magnet:")
            ? stream.url
            : null;
        const p2p = await invoke<P2pStartResponse>("engine_start_p2p", {
          infoHash: stream.infoHash,
          fileIdx: stream.fileIdx,
          magnetUri,
          sources: stream.sources ?? [],
          fileMustInclude:
            stream.fileMustInclude ?? stream.behaviorHints?.filename ?? null,
        });
        startedP2pSessionId = p2p.session_id;
        setP2pStartingTitle(null);
        launchUrl = p2p.stream_url;
      }

      if (!launchUrl) {
        setStreamNotice("This source cannot be sent to an external player.");
        return;
      }

      await invoke("open_in_external_player", {
        url: launchUrl,
        title: selectedEpisode
          ? `${meta.name} - S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0}`
          : meta.name,
      });
    } catch (err) {
      if (startedP2pSessionId) {
        void invoke("engine_stop_session", { sessionId: startedP2pSessionId }).catch(() => {});
      }
      setP2pStartingTitle(null);
      setStreamError(
        typeof err === "string" ? err : "Failed to launch external player"
      );
    }
  };

  const handleToggleLibrary = async () => {
    if (!meta) return;
    setActionError(null);
    const payload: LibraryItemInput = {
      content_id: meta.id,
      content_type: meta.type,
      name: meta.name,
      poster: meta.poster,
      banner: meta.background,
      logo: meta.logo,
      description: meta.description,
      release_info: meta.releaseInfo,
      imdb_rating: meta.imdbRating,
      genres: meta.genres,
      addon_base_url: null,
      saved_at_epoch_ms: null,
    };
    try {
      await invoke<LibraryToggleResult>("library_toggle", { item: payload });
      onLibraryChanged();
    } catch (err) {
      setActionError(typeof err === "string" ? err : "Failed to update library");
    }
  };

  const handleSelectStream = async (stream: StreamItem) => {
    if (!meta || !activeVideoId) return;
    const classified = classifyStream(stream);
    const resolvedIdentity = resolveEpisodeIdentity({
      imdbId: meta.imdbId,
      contentId: meta.id,
      videoId: activeVideoId,
      seasonNumber: selectedEpisode?.season ?? null,
      episodeNumber: selectedEpisode?.episode ?? null,
    });
    const imdbId = resolvedIdentity.imdbId;
    const backdropUrl = selectedEpisode?.thumbnail ?? meta.background ?? null;
    const linkCacheKey = buildEpisodeKey(
      meta.id,
      resolvedIdentity.season,
      resolvedIdentity.episode
    );
    const requestHeaders = stream.behaviorHints?.proxyHeaders?.request ?? null;
    const fallbackStreams = streamGroups
      .flatMap((g) => g.streams)
      .filter((s) => {
        if (s === stream) return false;
        const c = classifyStream(s);
        return c.kind === "http" || (c.kind === "p2p" && p2pEnabled !== false);
      })
      .sort((a, b) => (b.score?.score ?? 0) - (a.score?.score ?? 0))
      .slice(0, 6);

    if (classified.kind === "p2p") {
      if (meta.videos.length > 0) {
        saveLastPackHint(meta.id, stream);
      }
      if (p2pEnabled === false) {
        setInstantCurtainActive(false);
        setStreamNotice("P2P torrent streaming is disabled in Settings.");
        return;
      }
      setStreamNotice(null);
      setStreamError(null);
      setP2pStartingTitle(stream.name ?? stream.title ?? meta.name);
      try {
        const magnetUri =
          stream.url && stream.url.toLowerCase().startsWith("magnet:")
            ? stream.url
            : null;
        const p2p = await invoke<P2pStartResponse>("engine_start_p2p", {
          infoHash: stream.infoHash,
          fileIdx: stream.fileIdx,
          magnetUri,
          sources: stream.sources ?? [],
          fileMustInclude:
            stream.fileMustInclude ?? stream.behaviorHints?.filename ?? null,
        });
        setP2pStartingTitle(null);
        setInstantCurtainActive(false);
        onPlayTarget({
          url: p2p.stream_url,
          headers: null,
          linkCacheKey,
          fallbackStreams,
          title: meta.name,
          subtitle: selectedEpisode
            ? `S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0} · ${selectedEpisode.title}`
            : p2p.file_name,
          contentId: meta.id,
          contentType: meta.type,
          videoId: activeVideoId,
          imdbId,
          p2pSessionId: p2p.session_id,
          poster: meta.poster,
          backdrop: backdropUrl,
          logo: meta.logo,
          cast: meta.cast,
          plot: meta.description,
          seasonNumber: resolvedIdentity.season,
          episodeNumber: resolvedIdentity.episode,
          episodeTitle: selectedEpisode?.title ?? null,
          resumePositionMs: activeProgress ? activeProgress.position_ms : 0,
          episodesQueue: orderedEpisodesQueue.length > 0 ? orderedEpisodesQueue : undefined,
          preferredStreamHint: {
            preferP2p: true,
            resolution: stream.score?.resolution ?? null,
            bingeGroup: stream.behaviorHints?.bingeGroup ?? null,
          },
        });
      } catch (err) {
        setP2pStartingTitle(null);
        setInstantCurtainActive(false);
        setStreamError(
          typeof err === "string" ? err : "Failed to start P2P torrent stream"
        );
      }
      return;
    }

    if (!classified.playableUrl) {
      setInstantCurtainActive(false);
      setStreamNotice(
        `${classified.badge} streams cannot be played directly in the built-in player.`
      );
      return;
    }

    setStreamNotice(null);
    if (meta.videos.length > 0) {
      saveLastPackHint(meta.id, stream);
    }
    if (!isEphemeralLoopbackProxyUrl(classified.playableUrl)) {
      void invoke("stream_link_cache_set", {
        entry: {
          cache_key: linkCacheKey,
          url: classified.playableUrl,
          headers: requestHeaders ?? {},
          resolution: stream.score?.resolution ?? null,
        },
      }).catch(() => {});
    }

    if (httpStartingRef.current) return;
    httpStartingRef.current = true;
    let prepared: Awaited<ReturnType<typeof prepareHttpStreamForPlayback>>;
    try {
      const rawVideoSize =
        stream.behaviorHints?.videoSize ?? stream.score?.size_bytes ?? null;
      prepared = await prepareHttpStreamForPlayback(
        classified.playableUrl,
        requestHeaders,
        rawVideoSize
      );
    } finally {
      httpStartingRef.current = false;
    }

    setInstantCurtainActive(false);
    onPlayTarget({
      url: prepared.url,
      headers: prepared.headers,
      linkCacheKey,
      fallbackStreams,
      title: meta.name,
      subtitle: selectedEpisode
        ? `S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0} · ${selectedEpisode.title}`
        : stream.name ?? stream.title ?? undefined,
      contentId: meta.id,
      contentType: meta.type,
      videoId: activeVideoId,
      imdbId,
      p2pSessionId: null,
      localSessionId: prepared.localSessionId,
      videoSizeBytes: prepared.videoSizeBytes,
      poster: meta.poster,
      backdrop: backdropUrl,
      logo: meta.logo,
      cast: meta.cast,
      plot: meta.description,
      seasonNumber: resolvedIdentity.season,
      episodeNumber: resolvedIdentity.episode,
      episodeTitle: selectedEpisode?.title ?? null,
      resumePositionMs: activeProgress ? activeProgress.position_ms : 0,
      episodesQueue: orderedEpisodesQueue.length > 0 ? orderedEpisodesQueue : undefined,
      preferredStreamHint: {
        preferP2p: false,
        resolution: stream.score?.resolution ?? null,
        bingeGroup: stream.behaviorHints?.bingeGroup ?? null,
      },
    });
  };

  // Auto-launch once streams finish loading if user triggered Instant-Play Curtain during loading
  useEffect(() => {
    if (!instantCurtainActive || loadingStreams || p2pStartingTitle !== null) return;
    if (topPlayableStream) {
      void handleSelectStream(topPlayableStream);
    } else {
      setInstantCurtainActive(false);
      setStreamNotice("No playable stream matched automatically. Choose a source below.");
      streamsSectionRef.current?.scrollIntoView({ behavior: "smooth" });
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instantCurtainActive, loadingStreams, topPlayableStream]);

  if (loadingMeta) {
    return <div className="h-[62vh] min-h-[460px] w-full animate-pulse bg-white/[0.03]" />;
  }

  if (metaError || !meta) {
    return (
      <div className="px-10 pt-20 pb-16">
        <div className="apple-glass max-w-xl space-y-4 rounded-2xl p-6 text-sm text-red-200">
          <p>{metaError ?? "Metadata unavailable."}</p>
          <button
            type="button"
            onClick={onBack}
            className="apple-pill-cta rounded-full px-4 py-2 text-xs font-semibold"
          >
            Go Back
          </button>
        </div>
      </div>
    );
  }

  const backdropUrl = optimizeImageUrl(meta.background ?? meta.poster, "backdrop");
  const logoUrl = !logoFailed ? optimizeImageUrl(meta.logo, "logo") : null;

  return (
    <div ref={detailContainerRef} className="relative space-y-10 pb-16">
      {/* Full-Bleed 62vh Backdrop Header */}
      <section className="relative flex min-h-[460px] h-[62vh] w-full items-end overflow-hidden bg-[#08090C]">
        {backdropUrl && (
          <img
            src={backdropUrl}
            alt={meta.name}
            decoding="async"
            className="absolute inset-0 h-full w-full object-cover object-center"
          />
        )}
        <div
          className="absolute inset-0"
          style={{
            background:
              "linear-gradient(to top, #08090C 0%, rgba(8, 9, 12, 0.78) 38%, rgba(8, 9, 12, 0.25) 72%, rgba(8, 9, 12, 0.45) 100%)",
          }}
        />
        <div
          className="absolute inset-0"
          style={{
            background:
              "linear-gradient(to right, rgba(8, 9, 12, 0.88) 0%, rgba(8, 9, 12, 0.48) 46%, transparent 82%)",
          }}
        />

        <div className="relative z-10 max-w-3xl px-10 pb-10">
          {logoUrl ? (
            <img
              src={logoUrl}
              alt={meta.name}
              decoding="async"
              onError={() => setLogoFailed(true)}
              className="mb-4 max-h-24 max-w-md object-contain drop-shadow-2xl"
            />
          ) : (
            <h1 className="text-[44px] leading-[1.08] font-bold tracking-[-0.025em] text-white drop-shadow-lg">
              {meta.name}
            </h1>
          )}

          <div className="mt-2.5 flex flex-wrap items-center gap-2 text-[13px] font-medium text-white/75">
            <span className="uppercase tracking-wider">{meta.type}</span>
            {meta.releaseInfo && <span>· {meta.releaseInfo}</span>}
            {meta.runtime && <span>· {meta.runtime}</span>}
            {meta.imdbRating && <span>· ★ {meta.imdbRating}</span>}
            {meta.genres.slice(0, 3).map((g) => (
              <span key={g} className="text-white/55">
                · {g}
              </span>
            ))}
          </div>

          {meta.description && (
            <p className="mt-3.5 line-clamp-3 max-w-2xl text-sm leading-relaxed text-white/75">
              {meta.description}
            </p>
          )}

          {(meta.director.length > 0 || meta.cast.length > 0) && (
            <div className="mt-3 space-y-0.5 text-xs text-white/50">
              {meta.director.length > 0 && (
                <p>
                  <span className="text-white/75">Director:</span> {meta.director.join(", ")}
                </p>
              )}
              {meta.cast.length > 0 && (
                <p>
                  <span className="text-white/75">Starring:</span>{" "}
                  {meta.cast
                    .slice(0, 5)
                    .map((c) => c.name)
                    .join(", ")}
                </p>
              )}
            </div>
          )}

          <div className="mt-6 flex flex-wrap items-center gap-3">
            <button
              type="button"
              data-focusable="true"
              disabled={p2pStartingTitle !== null}
              onClick={() => {
                if (topPlayableStream) {
                  if (settings?.instant_play_mode) {
                    setInstantCurtainActive(true);
                  }
                  void handleSelectStream(topPlayableStream);
                } else if (loadingStreams && settings?.instant_play_mode) {
                  setInstantCurtainActive(true);
                } else {
                  if (settings?.auto_select_enabled && streamGroups.length > 0) {
                    setStreamNotice(
                      "No streams matched your Auto-Select rules. Pick a source manually below."
                    );
                  }
                  streamsSectionRef.current?.scrollIntoView({ behavior: "smooth" });
                }
              }}
              className="apple-pill-cta flex items-center gap-2 rounded-full px-6 py-2.5 text-sm font-semibold shadow-xl focus:outline-none focus-visible:ring-2 focus-visible:ring-white disabled:opacity-50"
            >
              <span aria-hidden="true">▶</span>
              <span>
                {activeProgress
                  ? selectedEpisode
                    ? `Resume S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0}${
                        settings?.auto_select_enabled ? " (Auto)" : ""
                      }`
                    : `Resume${settings?.auto_select_enabled ? " (Auto)" : ""}`
                  : selectedEpisode
                    ? `Play S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0}${
                        settings?.auto_select_enabled ? " (Auto)" : ""
                      }`
                    : `Play${settings?.auto_select_enabled ? " (Auto)" : ""}`}
              </span>
            </button>

            <button
              type="button"
              data-focusable="true"
              onClick={() => setInfoModalOpen(true)}
              className="apple-glass rounded-full px-5 py-2.5 text-sm font-medium text-white transition hover:bg-white hover:text-[#08090C] focus:outline-none focus-visible:ring-2 focus-visible:ring-white"
            >
              ⓘ Info
            </button>

            <button
              type="button"
              data-focusable="true"
              onClick={() => void handleToggleLibrary()}
              className="apple-glass rounded-full px-5 py-2.5 text-sm font-medium text-white transition hover:bg-white hover:text-[#08090C] focus:outline-none focus-visible:ring-2 focus-visible:ring-white"
            >
              {isSaved ? "✓ In Library" : "+ Add to Library"}
            </button>

            <button
              type="button"
              data-focusable="true"
              disabled={batchBusy !== null}
              onClick={() => void handleToggleHeroWatched()}
              className={`rounded-full px-5 py-2.5 text-sm font-medium transition focus:outline-none focus-visible:ring-2 focus-visible:ring-white disabled:opacity-50 ${
                isCurrentTitleWatched
                  ? "bg-emerald-500/85 text-white hover:bg-emerald-500"
                  : "apple-glass text-white hover:bg-white hover:text-[#08090C]"
              }`}
            >
              {isCurrentTitleWatched ? "✓ Watched" : "Mark as Watched"}
            </button>

            {meta.trailers.length > 0 && (
              <button
                type="button"
                data-focusable="true"
                onClick={() => setActiveTrailer(meta.trailers[0] ?? null)}
                className="apple-glass rounded-full px-5 py-2.5 text-sm font-medium text-white transition hover:bg-white/[0.18] focus:outline-none focus-visible:ring-2 focus-visible:ring-white"
              >
                ▶ Watch Trailer{meta.trailers.length > 1 ? ` (${meta.trailers.length})` : ""}
              </button>
            )}
          </div>
          {actionError && (
            <p className="mt-3 max-w-md rounded-xl border border-red-500/35 bg-red-950/40 px-3.5 py-2 text-xs text-red-200">
              {actionError}
            </p>
          )}
        </div>
      </section>

      {/* Horizontal Season & 16:9 Episode Shelf */}
      {meta.videos.length > 0 && (
        <section className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-4 px-10">
            <div className="flex flex-wrap items-center gap-3">
              <h2 className="text-[20px] font-semibold tracking-[-0.015em] text-[#F5F5F7]">
                Episodes
              </h2>
              {episodesForSeason.length > 0 && (
                <div className="flex flex-wrap items-center gap-1.5">
                  <button
                    type="button"
                    disabled={batchBusy !== null}
                    onClick={() => void handleToggleSeasonWatched()}
                    className={`rounded-full px-3 py-1 text-[11px] font-medium transition disabled:opacity-50 ${
                      allSeasonEpisodesWatched
                        ? "bg-emerald-500/25 text-emerald-300 hover:bg-emerald-500/35"
                        : "bg-white/[0.08] text-white/80 hover:bg-white/[0.16] hover:text-white"
                    }`}
                  >
                    {allSeasonEpisodesWatched ? "✓ Season Watched" : "Mark Season Watched"}
                  </button>
                  <button
                    type="button"
                    disabled={batchBusy !== null}
                    onClick={() => void handleDownloadSeason()}
                    className="rounded-full bg-white/[0.08] px-3 py-1 text-[11px] font-medium text-white/80 transition hover:bg-white/[0.16] hover:text-white disabled:opacity-50"
                  >
                    {batchBusy ?? `Download Season ↓`}
                  </button>
                </div>
              )}
            </div>
            <div className="flex flex-wrap gap-1.5">
              {seasons.map((seasonNum) => (
                <button
                  key={seasonNum}
                  type="button"
                  onClick={() => {
                    setSelectedSeason(seasonNum);
                    const seasonEps = episodesBySeason.get(seasonNum) ?? [];
                    if (seasonEps[0]) setSelectedEpisode(seasonEps[0]);
                  }}
                  className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                    selectedSeason === seasonNum
                      ? "bg-white text-[#08090C]"
                      : "bg-white/[0.07] text-white/70 hover:bg-white/[0.14] hover:text-white"
                  }`}
                >
                  {seasonNum === 0 ? "Specials" : `Season ${seasonNum}`}
                </button>
              ))}
            </div>
          </div>

          <div className="no-scrollbar flex gap-5 overflow-x-auto px-10 pt-3 pb-6">
            {episodesForSeason.map((ep) => {
              const isSelected = selectedEpisode?.id === ep.id;
              const resolvedEp = resolveEpisodeIdentity({
                imdbId: meta.imdbId,
                contentId: meta.id,
                videoId: ep.id,
                seasonNumber: ep.season ?? null,
                episodeNumber: ep.episode ?? null,
              });
              const epKey = buildEpisodeKey(meta.id, resolvedEp.season, resolvedEp.episode);
              const imdbEpKey = resolvedEp.imdbId
                ? buildEpisodeKey(resolvedEp.imdbId, resolvedEp.season, resolvedEp.episode)
                : null;
              const isWatched =
                watchedKeys.includes(epKey) ||
                (imdbEpKey !== null && watchedKeys.includes(imdbEpKey));
              const epProgress = continueWatching.find(
                (cw) =>
                  cw.video_id === ep.id ||
                  (cw.content_id === meta.id &&
                    cw.season_number === resolvedEp.season &&
                    cw.episode_number === resolvedEp.episode)
              );
              return (
                <EpisodeCard
                  key={ep.id}
                  ep={ep}
                  isSelected={isSelected}
                  isWatched={isWatched}
                  blurSpoiler={blurUnwatchedEpisodes}
                  epProgress={epProgress}
                  onSelect={() => setSelectedEpisode(ep)}
                  onToggleWatched={(e) => void handleToggleEpisodeWatched(e, ep, isWatched)}
                />
              );
            })}
          </div>
        </section>
      )}

      {/* Clean Glass Stream Picker */}
      <section ref={streamsSectionRef} className="space-y-4 px-10">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-[20px] font-semibold tracking-[-0.015em] text-[#F5F5F7]">
              Sources{" "}
              {streamGroups.length > 0 && (
                <span className="ml-1.5 text-xs font-normal text-white/45">
                  ({filteredStreamCount} of {streamFilterCounts.all})
                </span>
              )}
            </h2>
            {selectedEpisode && (
              <p className="mt-0.5 text-xs text-white/55">
                S{selectedEpisode.season ?? 0}E{selectedEpisode.episode ?? 0} · {selectedEpisode.title}
              </p>
            )}
          </div>

          {streamGroups.length > 0 && (
            <div className="flex flex-wrap items-center gap-2.5">
              {/* Segmented Source Type Tabs */}
              <div className="inline-flex rounded-full bg-white/[0.06] p-1 ring-1 ring-white/[0.08]">
                {(
                  [
                    { id: "all", label: "All", count: streamFilterCounts.all },
                    { id: "4k_direct", label: "4K Direct", count: streamFilterCounts["4k_direct"] },
                    { id: "direct", label: "Direct / Cached", count: streamFilterCounts.direct },
                    { id: "p2p", label: "P2P", count: streamFilterCounts.p2p },
                  ] as const
                ).map((tab) => {
                  const active = streamTab === tab.id;
                  return (
                    <button
                      key={tab.id}
                      type="button"
                      onClick={() => setStreamTab(tab.id)}
                      className={`rounded-full px-3 py-1 text-xs font-medium transition ${
                        active
                          ? "bg-white text-[#08090C] font-semibold"
                          : "text-white/65 hover:text-white"
                      }`}
                    >
                      {tab.label} ({tab.count})
                    </button>
                  );
                })}
              </div>

              {/* Quick Quality Filter Chips */}
              <div className="flex items-center gap-1.5">
                {(
                  [
                    { id: "4k", label: "4K", count: streamFilterCounts["4k"] },
                    { id: "1080p", label: "1080p", count: streamFilterCounts["1080p"] },
                    { id: "hdr", label: "HDR / DV", count: streamFilterCounts.hdr },
                  ] as const
                ).map((chip) => {
                  const active = activeChips.includes(chip.id);
                  return (
                    <button
                      key={chip.id}
                      type="button"
                      onClick={() => toggleStreamChip(chip.id)}
                      className={`rounded-full px-3 py-1 text-[11px] font-medium transition ${
                        active
                          ? "bg-[#0A84FF] text-white font-semibold"
                          : "bg-white/[0.06] text-white/70 ring-1 ring-white/[0.08] hover:bg-white/[0.12] hover:text-white"
                      }`}
                    >
                      {chip.label} ({chip.count})
                    </button>
                  );
                })}
              </div>
            </div>
          )}
        </div>

        {/* Per-Addon Quick Filter Pills (so users can jump straight to any installed addon without scrolling) */}
        {streamGroups.length > 1 && (
          <div className="flex flex-wrap items-center gap-1.5">
            <span className="mr-1 text-[10px] font-semibold uppercase tracking-wider text-white/40">
              Addons:
            </span>
            <button
              type="button"
              onClick={() => setActiveAddonFilter("all")}
              className={`rounded-full px-3 py-1 text-[11px] font-medium transition ${
                activeAddonFilter === "all"
                  ? "bg-white/20 text-white font-semibold ring-1 ring-white/30"
                  : "bg-white/[0.05] text-white/60 ring-1 ring-white/[0.07] hover:bg-white/[0.1] hover:text-white"
              }`}
            >
              All Addons ({streamFilterCounts.all})
            </button>
            {streamGroups.map((group) => {
              const key = addonGroupKey(group);
              const active = activeAddonFilter === key;
              const duplicateName =
                streamGroups.filter((g) => g.addon_name === group.addon_name).length > 1;
              let label = group.addon_name;
              if (duplicateName) {
                try {
                  label = `${group.addon_name} (${new URL(group.manifest_url).host})`;
                } catch {
                  label = group.addon_name;
                }
              }
              return (
                <button
                  key={key}
                  type="button"
                  onClick={() => setActiveAddonFilter(active ? "all" : key)}
                  className={`rounded-full px-3 py-1 text-[11px] font-medium transition ${
                    active
                      ? "bg-emerald-500/25 text-emerald-200 font-semibold ring-1 ring-emerald-400/40"
                      : "bg-white/[0.05] text-white/65 ring-1 ring-white/[0.07] hover:bg-white/[0.1] hover:text-white"
                  }`}
                >
                  {label} ({group.streams.length})
                </button>
              );
            })}
          </div>
        )}

        {p2pStartingTitle && (
          <div className="apple-glass flex items-center gap-3 rounded-2xl px-5 py-3.5 text-xs text-white">
            <div className="h-4 w-4 animate-spin rounded-full border-2 border-[#0A84FF] border-t-transparent" />
            <div className="min-w-0 flex-1">
              <p className="font-semibold">Starting P2P stream & resolving torrent metadata...</p>
              <p className="truncate text-[11px] text-white/60">{p2pStartingTitle}</p>
            </div>
          </div>
        )}

        {streamNotice && (
          <div className="rounded-2xl border border-amber-400/25 bg-amber-950/25 px-5 py-3 text-xs text-amber-200">
            {streamNotice}
          </div>
        )}

        {streamError && (
          <div className="rounded-2xl border border-red-500/30 bg-red-950/25 px-5 py-3 text-xs text-red-200">
            {streamError}
          </div>
        )}

        {fetchingMoreStreams && !loadingStreams && (
          <div className="flex items-center gap-2 px-1 text-[11px] text-[#8CC8FF]">
            <span className="h-2.5 w-2.5 animate-spin rounded-full border border-[#8CC8FF] border-t-transparent" />
            <span>Loading additional stream addons...</span>
          </div>
        )}

        {loadingStreams ? (
          <div className="space-y-2.5">
            {Array.from({ length: 3 }).map((_, i) => (
              <div key={i} className="h-16 animate-pulse rounded-2xl bg-white/[0.05]" />
            ))}
          </div>
        ) : streamGroups.length === 0 ? (
          <div className="apple-glass rounded-2xl p-6 text-xs text-white/55">
            No streams returned for this title. Install a stream addon in Addons to fetch playable sources.
          </div>
        ) : filteredStreamGroups.length === 0 ? (
          <div className="apple-glass flex flex-wrap items-center justify-between gap-3 rounded-2xl p-6 text-xs text-white/65">
            <span>No streams match the active filters.</span>
            <button
              type="button"
              onClick={() => {
                setStreamTab("all");
                setActiveChips([]);
                setActiveAddonFilter("all");
              }}
              className="rounded-full bg-white/15 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-white/25"
            >
              Clear Filters
            </button>
          </div>
        ) : (
          <div className="space-y-6">
            {/* Highlighted 4K Direct Picks pinned above Torrentio / P2P lists */}
            {streamTab === "all" &&
              activeAddonFilter === "all" &&
              activeChips.length === 0 &&
              direct4kPicks.length > 0 && (
                <div className="space-y-2">
                  <div className="flex items-center justify-between gap-2">
                    <p className="text-[11px] font-semibold uppercase tracking-wider text-emerald-300">
                      4K Direct Picks ({direct4kPicks.length})
                    </p>
                    <button
                      type="button"
                      onClick={() => setStreamTab("4k_direct")}
                      className="text-[11px] font-medium text-emerald-300/80 transition hover:text-emerald-200"
                    >
                      View all 4K Direct →
                    </button>
                  </div>
                  <div className="overflow-hidden rounded-2xl bg-emerald-500/[0.05] ring-1 ring-emerald-400/25 divide-y divide-white/[0.06]">
                    {direct4kPicks.map(({ stream, addonName }, idx) => {
                      const info = classifyStream(stream);
                      const badges = stream.score?.badges ?? [];
                      const sizeLabel = formatStreamSize(stream.score?.size_bytes);
                      const packKind = classifyPackReuse(
                        stream,
                        meta.videos.length > 0,
                        meta.videos.length > 0 ? readLastPackHint(meta.id) : null
                      );
                      const canDownload =
                        info.kind === "http" || (info.kind === "p2p" && p2pEnabled !== false);
                      const canExternal =
                        externalPlayerEnabled &&
                        (info.kind === "http" || (info.kind === "p2p" && p2pEnabled !== false));
                      return (
                        <div
                          key={`4k-direct-${idx}`}
                          className="flex w-full items-center justify-between gap-3 px-5 py-3 transition hover:bg-white/[0.07]"
                        >
                          <button
                            type="button"
                            data-focusable="true"
                            disabled={p2pStartingTitle !== null}
                            onClick={() => void handleSelectStream(stream)}
                            className="flex min-w-0 flex-1 items-center justify-between gap-4 text-left focus:outline-none focus-visible:ring-2 focus-visible:ring-emerald-300/80 disabled:opacity-50"
                          >
                            <div className="min-w-0 flex-1">
                              <div className="flex items-center gap-2">
                                <span className="truncate text-sm font-medium text-white">
                                  {stream.name ?? stream.title ?? `4K Direct #${idx + 1}`}
                                </span>
                                <span className="shrink-0 rounded-full bg-white/[0.08] px-2 py-0.5 text-[10px] font-medium text-white/70">
                                  {addonName}
                                </span>
                              </div>
                              {(stream.description ?? stream.title) && (
                                <p className="mt-0.5 line-clamp-1 text-xs text-white/55">
                                  {stream.description ?? stream.title}
                                </p>
                              )}
                              {(badges.length > 0 || sizeLabel || packKind) && (
                                <div className="mt-1.5 flex flex-wrap gap-1.5">
                                  {packKind === "instant_pack" && (
                                    <span className="rounded-full bg-emerald-500/20 px-2 py-0.5 text-[10px] font-semibold text-emerald-300 ring-1 ring-emerald-400/30">
                                      ⚡ Instant Pack
                                    </span>
                                  )}
                                  {packKind === "pack" && (
                                    <span className="rounded-full bg-sky-500/20 px-2 py-0.5 text-[10px] font-semibold text-sky-300 ring-1 ring-sky-400/30">
                                      Pack
                                    </span>
                                  )}
                                  {sizeLabel && (
                                    <span className="rounded-full bg-white/[0.1] px-2 py-0.5 font-mono text-[10px] font-medium text-white/85">
                                      {sizeLabel}
                                    </span>
                                  )}
                                  {badges.map((badge) => (
                                    <span
                                      key={badge}
                                      className="rounded-full bg-white/[0.08] px-2 py-0.5 text-[10px] font-medium text-white/80"
                                    >
                                      {badge}
                                    </span>
                                  ))}
                                </div>
                              )}
                            </div>
                            <span className="shrink-0 rounded-full bg-emerald-500/20 px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-emerald-300">
                              {info.badge}
                            </span>
                          </button>

                          {canDownload && (
                            <button
                              type="button"
                              data-focusable="true"
                              disabled={p2pStartingTitle !== null}
                              onClick={() => void handleQueueDownload(stream)}
                              title="Save stream for offline playback"
                              className="shrink-0 rounded-full bg-white/[0.08] px-3 py-1.5 text-[11px] font-medium text-white/85 transition hover:bg-white/[0.18] hover:text-white disabled:opacity-40"
                            >
                              Save ↓
                            </button>
                          )}

                          {canExternal && (
                            <button
                              type="button"
                              data-focusable="true"
                              disabled={p2pStartingTitle !== null}
                              onClick={() => void handleLaunchExternalPlayer(stream)}
                              title={`Open in ${settings?.external_player_preset ?? "External Player"}`}
                              className="shrink-0 rounded-full bg-white/[0.08] px-3 py-1.5 text-[11px] font-medium text-white/85 transition hover:bg-white/[0.18] hover:text-white disabled:opacity-40"
                            >
                              External ↗
                            </button>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}
            {filteredStreamGroups.map((group) => (
              <div key={`${group.addon_id}:${group.manifest_url}`} className="space-y-2">
                <p className="text-[11px] font-semibold uppercase tracking-wider text-white/45">
                  {group.addon_name} ({group.streams.length})
                </p>
                <div className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
                  {group.streams.map((stream, idx) => {
                      const info = classifyStream(stream);
                      const badges = stream.score?.badges ?? [];
                      const sizeLabel = formatStreamSize(stream.score?.size_bytes);
                      const packKind = classifyPackReuse(
                        stream,
                        meta.videos.length > 0,
                        meta.videos.length > 0 ? readLastPackHint(meta.id) : null
                      );
                      const canExternal =
                        externalPlayerEnabled &&
                        (info.kind === "http" || (info.kind === "p2p" && p2pEnabled !== false));
                      const canDownload =
                        info.kind === "http" || (info.kind === "p2p" && p2pEnabled !== false);
                      return (
                        <div
                          key={idx}
                          className="flex w-full items-center justify-between gap-3 px-5 py-3.5 transition hover:bg-white/[0.07]"
                        >
                          <button
                            type="button"
                            data-focusable="true"
                            disabled={p2pStartingTitle !== null}
                            onClick={() => void handleSelectStream(stream)}
                            className="flex min-w-0 flex-1 items-center justify-between gap-4 text-left focus:outline-none focus-visible:ring-2 focus-visible:ring-white/80 disabled:opacity-50"
                          >
                            <div className="min-w-0 flex-1">
                              <p className="truncate text-sm font-medium text-white">
                                {stream.name ?? stream.title ?? `Stream #${idx + 1}`}
                              </p>
                              {(stream.description ?? stream.title) && (
                                <p className="mt-0.5 line-clamp-2 whitespace-pre-line text-xs text-white/55">
                                  {stream.description ?? stream.title}
                                </p>
                              )}
                              {(badges.length > 0 || sizeLabel || packKind) && (
                                <div className="mt-2 flex flex-wrap gap-1.5">
                                  {packKind === "instant_pack" && (
                                    <span
                                      title="Matches your last-used pack or binge group for this series — fast reuse"
                                      className="rounded-full bg-emerald-500/20 px-2 py-0.5 text-[10px] font-semibold text-emerald-300 ring-1 ring-emerald-400/30"
                                    >
                                      ⚡ Instant Pack
                                    </span>
                                  )}
                                  {packKind === "pack" && (
                                    <span
                                      title="Multi-episode season pack — subsequent episodes may reuse this torrent"
                                      className="rounded-full bg-sky-500/20 px-2 py-0.5 text-[10px] font-semibold text-sky-300 ring-1 ring-sky-400/30"
                                    >
                                      Pack
                                    </span>
                                  )}
                                  {sizeLabel && (
                                    <span className="rounded-full bg-white/[0.1] px-2 py-0.5 font-mono text-[10px] font-medium text-white/85">
                                      {sizeLabel}
                                    </span>
                                  )}
                                  {badges.map((badge) => (
                                    <span
                                      key={badge}
                                      className="rounded-full bg-white/[0.08] px-2 py-0.5 text-[10px] font-medium text-white/80"
                                    >
                                      {badge}
                                    </span>
                                  ))}
                                </div>
                              )}
                            </div>
                            <span
                              className={`shrink-0 rounded-full px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider ${
                                info.kind === "http"
                                  ? "bg-emerald-500/20 text-emerald-300"
                                  : info.kind === "p2p"
                                    ? p2pEnabled === false
                                      ? "bg-amber-500/15 text-amber-300"
                                      : "bg-[#0A84FF]/20 text-[#64B5FF]"
                                    : "bg-white/10 text-white/60"
                              }`}
                            >
                              {info.kind === "p2p" && p2pEnabled === false
                                ? "P2P · Disabled"
                                : info.badge}
                            </span>
                          </button>

                          {canDownload && (
                            <button
                              type="button"
                              data-focusable="true"
                              disabled={p2pStartingTitle !== null}
                              onClick={() => void handleQueueDownload(stream)}
                              title="Save stream for offline playback"
                              className="shrink-0 rounded-full bg-white/[0.08] px-3 py-1.5 text-[11px] font-medium text-white/85 transition hover:bg-white/[0.18] hover:text-white disabled:opacity-40"
                            >
                              Save ↓
                            </button>
                          )}

                          {canExternal && (
                            <button
                              type="button"
                              data-focusable="true"
                              disabled={p2pStartingTitle !== null}
                              onClick={() => void handleLaunchExternalPlayer(stream)}
                              title={`Open in ${settings?.external_player_preset ?? "External Player"}`}
                              className="shrink-0 rounded-full bg-white/[0.08] px-3 py-1.5 text-[11px] font-medium text-white/85 transition hover:bg-white/[0.18] hover:text-white disabled:opacity-40"
                            >
                              External ↗
                            </button>
                          )}
                        </div>
                      );
                    })}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* More Like This / Franchise Recommendations */}
      {relatedItems.length > 0 && onOpenDetail && (
        <section className="space-y-4">
          <div className="px-10">
            <h2 className="text-[20px] font-semibold tracking-[-0.015em] text-[#F5F5F7]">
              More Like This
            </h2>
          </div>
          <div className="no-scrollbar flex gap-5 overflow-x-auto px-10 pt-2 pb-6">
            {relatedItems.map((rel) => (
              <PosterCard
                key={`${rel.type}:${rel.id}`}
                item={rel}
                onSelect={onOpenDetail}
              />
            ))}
          </div>
        </section>
      )}

      {/* In-App Stremio Meta Trailer Modal */}
      {activeTrailer && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label={`Trailer: ${activeTrailer.name}`}
          onClick={() => setActiveTrailer(null)}
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/85 p-6"
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="apple-glass w-full max-w-4xl overflow-hidden rounded-3xl p-4 shadow-2xl"
          >
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2 px-1">
              <div className="min-w-0">
                <p className="truncate text-sm font-semibold text-white">
                  {activeTrailer.name}
                </p>
                <p className="text-[11px] text-white/55">
                  {activeTrailer.type}
                  {activeTrailer.seasonNumber !== null
                    ? ` · Season ${activeTrailer.seasonNumber}`
                    : ""}
                </p>
              </div>
              <div className="flex items-center gap-2">
                {!/^https?:\/\//i.test(activeTrailer.key) && (
                  <button
                    type="button"
                    onClick={() =>
                      void invoke("open_external_url", {
                        url: `https://www.youtube.com/watch?v=${encodeURIComponent(activeTrailer.key)}`,
                      }).catch((err) =>
                        setActionError(
                          typeof err === "string"
                            ? err
                            : "Failed to open YouTube in browser"
                        )
                      )
                    }
                    className="rounded-full bg-white/10 px-3 py-1 text-[11px] font-medium text-white/85 transition hover:bg-white/20"
                  >
                    Open on YouTube
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => setActiveTrailer(null)}
                  className="rounded-full bg-white/10 px-3 py-1 text-xs font-medium text-white/80 hover:bg-white/20 hover:text-white"
                >
                  Close
                </button>
              </div>
            </div>

            {meta.trailers.length > 1 && (
              <div className="mb-3 flex flex-wrap gap-1.5 px-1">
                {meta.trailers.map((tr) => {
                  const selected = tr.key === activeTrailer.key;
                  return (
                    <button
                      key={`${tr.id}-${tr.key}`}
                      type="button"
                      onClick={() => setActiveTrailer(tr)}
                      className={`rounded-full px-3 py-1 text-[11px] font-medium transition ${
                        selected
                          ? "bg-white text-[#08090C] font-semibold"
                          : "bg-white/[0.08] text-white/75 hover:bg-white/[0.16] hover:text-white"
                      }`}
                    >
                      {tr.name}
                    </button>
                  );
                })}
              </div>
            )}

            <div className="aspect-video w-full overflow-hidden rounded-2xl bg-black">
              {/^https?:\/\//i.test(activeTrailer.key) ? (
                <video
                  key={activeTrailer.key}
                  src={activeTrailer.key}
                  controls
                  autoPlay
                  className="h-full w-full"
                />
              ) : (
                <iframe
                  key={activeTrailer.key}
                  title={activeTrailer.name}
                  src={`https://www.youtube-nocookie.com/embed/${encodeURIComponent(activeTrailer.key)}?autoplay=1&rel=0`}
                  allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture"
                  allowFullScreen
                  className="h-full w-full border-0"
                />
              )}
            </div>
          </div>
        </div>
      )}

      {/* Apple TV Instant-Play Curtain */}
      {instantCurtainActive && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Resolving Stream"
          className="fixed inset-0 z-50 flex flex-col items-center justify-center bg-[#08090C]/96 p-8 text-center"
        >
          {backdropUrl && (
            <>
              <img
                src={backdropUrl}
                alt=""
                className="pointer-events-none absolute inset-0 h-full w-full object-cover opacity-20"
              />
              <div className="pointer-events-none absolute inset-0 bg-[radial-gradient(circle_at_center,rgba(8,9,12,0.45)_0%,rgba(8,9,12,0.92)_75%,#08090C_100%)]" />
            </>
          )}
          <div className="relative z-10 flex max-w-lg flex-col items-center gap-5">
            {logoUrl ? (
              <img src={logoUrl} alt={meta.name} className="max-h-20 max-w-sm object-contain drop-shadow-2xl" />
            ) : (
              <h2 className="text-4xl font-bold text-white">{meta.name}</h2>
            )}
            <div className="flex items-center gap-2.5 rounded-full border border-white/15 bg-white/10 px-5 py-2 text-xs font-semibold text-white">
              <span className="h-2.5 w-2.5 animate-ping rounded-full bg-white" />
              <span>
                {p2pStartingTitle
                  ? `Buffering P2P · ${p2pStartingTitle}`
                  : "Resolving best stream..."}
              </span>
            </div>
            <button
              type="button"
              onClick={() => {
                setInstantCurtainActive(false);
                streamsSectionRef.current?.scrollIntoView({ behavior: "smooth" });
              }}
              className="rounded-full border border-white/20 bg-white/10 px-5 py-2 text-xs font-medium text-white/90 hover:bg-white hover:text-[#08090C]"
            >
              Choose Source Manually
            </button>
          </div>
        </div>
      )}

      {/* Apple TV More Info Modal */}
      {infoModalOpen && (
        <div
          role="dialog"
          aria-modal="true"
          aria-label="Title Info"
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/85 p-8"
          onClick={() => setInfoModalOpen(false)}
        >
          <div
            className="apple-glass max-h-[82vh] w-full max-w-3xl space-y-5 overflow-y-auto rounded-3xl p-8"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start justify-between gap-4">
              <div>
                <h3 className="text-2xl font-bold text-white">{meta.name}</h3>
                <p className="mt-1 text-xs text-white/60">
                  {[meta.releaseInfo, meta.runtime, meta.status, meta.imdbRating ? `IMDb ★ ${meta.imdbRating}` : null]
                    .filter(Boolean)
                    .join(" · ")}
                </p>
              </div>
              <button
                type="button"
                onClick={() => setInfoModalOpen(false)}
                className="rounded-full bg-white/10 px-4 py-1.5 text-xs font-semibold text-white hover:bg-white hover:text-[#08090C]"
              >
                Close
              </button>
            </div>
            {meta.description && (
              <p className="text-sm leading-relaxed text-white/80">{meta.description}</p>
            )}
            {meta.genres.length > 0 && (
              <div className="flex flex-wrap gap-2">
                {meta.genres.map((g) => (
                  <span key={g} className="rounded-full bg-white/10 px-3 py-1 text-xs text-white/85">
                    {g}
                  </span>
                ))}
              </div>
            )}
            {meta.director.length > 0 && (
              <p className="text-xs text-white/75">
                <span className="font-semibold text-white">Director:</span> {meta.director.join(", ")}
              </p>
            )}
            {meta.writer.length > 0 && (
              <p className="text-xs text-white/75">
                <span className="font-semibold text-white">Writers:</span> {meta.writer.join(", ")}
              </p>
            )}
            {meta.cast.length > 0 && (
              <div className="space-y-3 pt-2">
                <p className="text-xs font-semibold uppercase tracking-wider text-white/60">Cast &amp; Characters</p>
                <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
                  {meta.cast.slice(0, 12).map((member) => (
                    <div
                      key={`${member.name}-${member.role ?? ""}`}
                      className="flex items-center gap-3 rounded-2xl bg-white/[0.06] p-2.5"
                    >
                      {member.photo ? (
                        <img
                          src={optimizeImageUrl(member.photo, "poster") ?? member.photo}
                          alt={member.name}
                          className="h-11 w-11 shrink-0 rounded-full object-cover"
                        />
                      ) : (
                        <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-full bg-white/15 text-xs font-bold text-white">
                          {member.name.slice(0, 2).toUpperCase()}
                        </div>
                      )}
                      <div className="min-w-0">
                        <p className="truncate text-xs font-semibold text-white">{member.name}</p>
                        {member.role && (
                          <p className="truncate text-[11px] text-white/55">{member.role}</p>
                        )}
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}
