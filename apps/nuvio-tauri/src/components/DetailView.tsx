import { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type {
  AddonStreamGroup,
  LibraryItem,
  LibraryItemInput,
  LibraryToggleResult,
  MetaDetail,
  MetaResponse,
  P2pStartResponse,
  PlayerLaunchTarget,
  StreamItem,
  VideoItem,
  WatchProgressEntry,
} from "../types/stremio";

interface DetailViewProps {
  mediaType: string;
  contentId: string;
  libraryItems: LibraryItem[];
  continueWatching: WatchProgressEntry[];
  p2pEnabled?: boolean;
  onBack: () => void;
  onLibraryChanged: () => void;
  onPlayTarget: (target: PlayerLaunchTarget) => void;
}

type StreamKind = "http" | "p2p" | "other";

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

export function DetailView({
  mediaType,
  contentId,
  libraryItems,
  continueWatching,
  p2pEnabled = true,
  onBack,
  onLibraryChanged,
  onPlayTarget,
}: DetailViewProps) {
  const [meta, setMeta] = useState<MetaDetail | null>(null);
  const [loadingMeta, setLoadingMeta] = useState(true);
  const [metaError, setMetaError] = useState<string | null>(null);

  const [selectedSeason, setSelectedSeason] = useState<number>(1);
  const [selectedEpisode, setSelectedEpisode] = useState<VideoItem | null>(null);

  const [streamGroups, setStreamGroups] = useState<AddonStreamGroup[]>([]);
  const [loadingStreams, setLoadingStreams] = useState(false);
  const [streamError, setStreamError] = useState<string | null>(null);
  const [streamNotice, setStreamNotice] = useState<string | null>(null);
  const [p2pStartingTitle, setP2pStartingTitle] = useState<string | null>(null);
  const streamsSectionRef = useRef<HTMLElement | null>(null);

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
    setSelectedEpisode(null);
    setStreamGroups([]);
    setStreamNotice(null);

    invoke<MetaResponse>("meta_fetch", { mediaType, id: contentId })
      .then((res) => {
        if (cancelled) return;
        setMeta(res.meta);
        if (res.meta.videos.length > 0) {
          const seasons = Array.from(
            new Set(res.meta.videos.map((v) => v.season ?? 0))
          ).sort((a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b));
          const initialSeason = seasons.includes(1) ? 1 : (seasons[0] ?? 0);
          setSelectedSeason(initialSeason);
          const firstEp =
            res.meta.videos.find((v) => (v.season ?? 0) === initialSeason) ??
            res.meta.videos[0];
          setSelectedEpisode(firstEp ?? null);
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
      setStreamError(null);
      return;
    }

    let cancelled = false;
    setLoadingStreams(true);
    setStreamError(null);
    setStreamNotice(null);

    invoke<AddonStreamGroup[]>("streams_fetch", {
      mediaType: meta.type,
      videoId: activeVideoId,
    })
      .then((groups) => {
        if (cancelled) return;
        setStreamGroups(groups);
      })
      .catch((err) => {
        if (cancelled) return;
        setStreamError(typeof err === "string" ? err : "Failed to fetch streams");
      })
      .finally(() => {
        if (!cancelled) setLoadingStreams(false);
      });

    return () => {
      cancelled = true;
    };
  }, [activeVideoId, meta, selectedEpisode]);

  const seasons = useMemo(() => {
    if (!meta) return [];
    const distinct = Array.from(new Set(meta.videos.map((v) => v.season ?? 0)));
    return distinct.sort((a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b));
  }, [meta]);

  const episodesForSeason = useMemo(() => {
    if (!meta) return [];
    return meta.videos
      .filter((v) => (v.season ?? 0) === selectedSeason)
      .sort((a, b) => (a.episode ?? 0) - (b.episode ?? 0));
  }, [meta, selectedSeason]);

  const activeProgress = useMemo(() => {
    if (!meta || !activeVideoId) return null;
    return (
      continueWatching.find(
        (entry) =>
          entry.video_id === activeVideoId ||
          (entry.content_id === meta.id &&
            entry.season_number === (selectedEpisode?.season ?? null) &&
            entry.episode_number === (selectedEpisode?.episode ?? null))
      ) ?? null
    );
  }, [activeVideoId, continueWatching, meta, selectedEpisode]);

  const topPlayableStream = useMemo(() => {
    const all = streamGroups.flatMap((g) => g.streams);
    const sorted = [...all].sort((a, b) => (b.score?.score ?? 0) - (a.score?.score ?? 0));
    return (
      sorted.find((s) => {
        const c = classifyStream(s);
        return c.kind === "http" || (c.kind === "p2p" && p2pEnabled !== false);
      }) ?? null
    );
  }, [p2pEnabled, streamGroups]);

  const handleToggleLibrary = async () => {
    if (!meta) return;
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
    await invoke<LibraryToggleResult>("library_toggle", { item: payload });
    onLibraryChanged();
  };

  const handleSelectStream = async (stream: StreamItem) => {
    if (!meta || !activeVideoId) return;
    const classified = classifyStream(stream);
    const imdbId = meta.imdbId ?? (meta.id.startsWith("tt") ? meta.id : null);
    const backdropUrl = selectedEpisode?.thumbnail ?? meta.background ?? null;

    if (classified.kind === "p2p") {
      if (p2pEnabled === false) {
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
        onPlayTarget({
          url: p2p.stream_url,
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
          seasonNumber: selectedEpisode?.season ?? null,
          episodeNumber: selectedEpisode?.episode ?? null,
          episodeTitle: selectedEpisode?.title ?? null,
          resumePositionMs: activeProgress ? activeProgress.position_ms : 0,
        });
      } catch (err) {
        setP2pStartingTitle(null);
        setStreamError(
          typeof err === "string" ? err : "Failed to start P2P torrent stream"
        );
      }
      return;
    }

    if (!classified.playableUrl) {
      setStreamNotice(
        `${classified.badge} streams cannot be played directly in the built-in player.`
      );
      return;
    }

    setStreamNotice(null);
    onPlayTarget({
      url: classified.playableUrl,
      title: meta.name,
      subtitle: selectedEpisode
        ? `S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0} · ${selectedEpisode.title}`
        : stream.name ?? stream.title ?? undefined,
      contentId: meta.id,
      contentType: meta.type,
      videoId: activeVideoId,
      imdbId,
      p2pSessionId: null,
      poster: meta.poster,
      backdrop: backdropUrl,
      seasonNumber: selectedEpisode?.season ?? null,
      episodeNumber: selectedEpisode?.episode ?? null,
      episodeTitle: selectedEpisode?.title ?? null,
      resumePositionMs: activeProgress ? activeProgress.position_ms : 0,
    });
  };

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

  return (
    <div className="space-y-10 pb-16">
      {/* Full-Bleed 62vh Backdrop Header */}
      <section className="relative flex min-h-[460px] h-[62vh] w-full items-end overflow-hidden bg-[#08090C]">
        {(meta.background ?? meta.poster) && (
          <img
            src={meta.background ?? meta.poster ?? ""}
            alt={meta.name}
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
          {meta.logo ? (
            <img
              src={meta.logo}
              alt={meta.name}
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
              disabled={p2pStartingTitle !== null}
              onClick={() => {
                if (topPlayableStream) {
                  void handleSelectStream(topPlayableStream);
                } else {
                  streamsSectionRef.current?.scrollIntoView({ behavior: "smooth" });
                }
              }}
              className="apple-pill-cta flex items-center gap-2 rounded-full px-6 py-2.5 text-sm font-semibold shadow-xl disabled:opacity-50"
            >
              <span aria-hidden="true">▶</span>
              <span>
                {activeProgress
                  ? selectedEpisode
                    ? `Resume S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0}`
                    : "Resume"
                  : selectedEpisode
                    ? `Play S${selectedEpisode.season ?? 0}E${selectedEpisode.episode ?? 0}`
                    : "Play"}
              </span>
            </button>

            <button
              type="button"
              onClick={() => void handleToggleLibrary()}
              className="rounded-full border border-white/15 bg-white/[0.14] px-5 py-2.5 text-sm font-medium text-white backdrop-blur-xl transition hover:bg-white/[0.22]"
            >
              {isSaved ? "✓ In Library" : "+ Add to Library"}
            </button>
          </div>
        </div>
      </section>

      {/* Horizontal Season & 16:9 Episode Shelf */}
      {meta.videos.length > 0 && (
        <section className="space-y-4">
          <div className="flex flex-wrap items-center justify-between gap-4 px-10">
            <h2 className="text-[20px] font-semibold tracking-[-0.015em] text-[#F5F5F7]">
              Episodes
            </h2>
            <div className="flex flex-wrap gap-1.5">
              {seasons.map((seasonNum) => (
                <button
                  key={seasonNum}
                  type="button"
                  onClick={() => {
                    setSelectedSeason(seasonNum);
                    const first = meta.videos.find((v) => (v.season ?? 0) === seasonNum);
                    if (first) setSelectedEpisode(first);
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

          <div className="no-scrollbar flex gap-5 overflow-x-auto px-10 pt-2 pb-4">
            {episodesForSeason.map((ep) => {
              const isSelected = selectedEpisode?.id === ep.id;
              const epProgress = continueWatching.find(
                (cw) =>
                  cw.video_id === ep.id ||
                  (cw.content_id === meta.id &&
                    cw.season_number === (ep.season ?? null) &&
                    cw.episode_number === (ep.episode ?? null))
              );
              return (
                <button
                  key={ep.id}
                  type="button"
                  onClick={() => setSelectedEpisode(ep)}
                  className="group flex w-[272px] shrink-0 flex-col text-left focus:outline-none"
                >
                  <div
                    className={`apple-card-hover relative aspect-video w-full overflow-hidden rounded-2xl bg-white/[0.06] ${
                      isSelected
                        ? "ring-2 ring-white"
                        : "ring-1 ring-white/[0.1] group-hover:ring-white/25"
                    }`}
                  >
                    {ep.thumbnail ? (
                      <img
                        src={ep.thumbnail}
                        alt={ep.title}
                        loading="lazy"
                        decoding="async"
                        className="h-full w-full object-cover"
                      />
                    ) : (
                      <div className="flex h-full items-center justify-center text-xs text-white/40">
                        S{ep.season ?? 0}E{ep.episode ?? 0}
                      </div>
                    )}
                    <div className="absolute inset-0 bg-gradient-to-t from-black/75 via-transparent to-transparent" />
                    <span className="absolute bottom-2.5 left-3 rounded-full bg-black/60 px-2 py-0.5 text-[10px] font-semibold text-white/90 backdrop-blur-md">
                      EP {ep.episode ?? 0}
                    </span>
                    {ep.runtimeMinutes != null && (
                      <span className="absolute right-3 bottom-2.5 text-[10px] font-medium text-white/75">
                        {ep.runtimeMinutes}m
                      </span>
                    )}
                    {epProgress && (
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
                  <p className="mt-2.5 truncate text-[13px] font-medium text-[#F5F5F7]">
                    {ep.title}
                  </p>
                  {ep.overview && (
                    <p className="mt-0.5 line-clamp-2 text-[12px] text-white/50">
                      {ep.overview}
                    </p>
                  )}
                </button>
              );
            })}
          </div>
        </section>
      )}

      {/* Clean Glass Stream Picker */}
      <section ref={streamsSectionRef} className="space-y-4 px-10">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <h2 className="text-[20px] font-semibold tracking-[-0.015em] text-[#F5F5F7]">
              Sources
            </h2>
            {selectedEpisode && (
              <p className="mt-0.5 text-xs text-white/55">
                S{selectedEpisode.season ?? 0}E{selectedEpisode.episode ?? 0} · {selectedEpisode.title}
              </p>
            )}
          </div>
        </div>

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
        ) : (
          <div className="space-y-6">
            {streamGroups.map((group) => (
              <div key={`${group.addon_id}:${group.manifest_url}`} className="space-y-2">
                <p className="text-[11px] font-semibold uppercase tracking-wider text-white/45">
                  {group.addon_name}
                </p>
                <div className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
                  {[...group.streams]
                    .sort((a, b) => (b.score?.score ?? 0) - (a.score?.score ?? 0))
                    .map((stream, idx) => {
                      const info = classifyStream(stream);
                      const badges = stream.score?.badges ?? [];
                      return (
                        <button
                          key={idx}
                          type="button"
                          disabled={p2pStartingTitle !== null}
                          onClick={() => void handleSelectStream(stream)}
                          className="flex w-full items-center justify-between gap-4 px-5 py-3.5 text-left transition hover:bg-white/[0.07] disabled:opacity-50"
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
                            {badges.length > 0 && (
                              <div className="mt-2 flex flex-wrap gap-1.5">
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
                      );
                    })}
                </div>
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
