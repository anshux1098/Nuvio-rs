import { useEffect, useMemo, useState } from "react";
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
      return { kind: "p2p", badge: "P2P / Magnet", playableUrl: null };
    }
    if (lower.startsWith("http://") || lower.startsWith("https://")) {
      const label =
        stream.type === "hls" || lower.includes(".m3u8") ? "HLS" : "HTTP";
      return { kind: "http", badge: label, playableUrl: rawUrl };
    }
  }
  if (stream.infoHash && stream.infoHash.trim() !== "") {
    return { kind: "p2p", badge: "P2P / Torrent", playableUrl: null };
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

    const imdbId =
      meta.imdbId ?? (meta.id.startsWith("tt") ? meta.id : null);

    const savedProgress = continueWatching.find(
      (entry) =>
        entry.video_id === activeVideoId ||
        (entry.content_id === meta.id &&
          entry.season_number === (selectedEpisode?.season ?? null) &&
          entry.episode_number === (selectedEpisode?.episode ?? null))
    );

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
          poster: selectedEpisode?.thumbnail ?? meta.background ?? meta.poster,
          seasonNumber: selectedEpisode?.season ?? null,
          episodeNumber: selectedEpisode?.episode ?? null,
          episodeTitle: selectedEpisode?.title ?? null,
          resumePositionMs: savedProgress ? savedProgress.position_ms : 0,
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
      poster: selectedEpisode?.thumbnail ?? meta.background ?? meta.poster,
      seasonNumber: selectedEpisode?.season ?? null,
      episodeNumber: selectedEpisode?.episode ?? null,
      episodeTitle: selectedEpisode?.title ?? null,
      resumePositionMs: savedProgress ? savedProgress.position_ms : 0,
    });
  };

  if (loadingMeta) {
    return (
      <div className="space-y-6 pb-12">
        <button
          type="button"
          onClick={onBack}
          className="rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-xs text-neutral-300 hover:bg-white/10"
        >
          ← Back
        </button>
        <div className="h-72 animate-pulse rounded-2xl bg-white/[0.04]" />
      </div>
    );
  }

  if (metaError || !meta) {
    return (
      <div className="space-y-4 pb-12">
        <button
          type="button"
          onClick={onBack}
          className="rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-xs text-neutral-300 hover:bg-white/10"
        >
          ← Back
        </button>
        <div className="rounded-xl border border-red-500/40 bg-red-950/30 p-6 text-sm text-red-200">
          {metaError ?? "Metadata unavailable."}
        </div>
      </div>
    );
  }

  return (
    <div className="space-y-8 pb-12">
      <button
        type="button"
        onClick={onBack}
        className="rounded-lg border border-white/10 bg-white/5 px-3 py-1.5 text-xs font-medium text-neutral-200 hover:bg-white/10"
      >
        ← Back
      </button>

      {/* Backdrop Header + Metadata */}
      <section className="relative overflow-hidden rounded-2xl border border-white/10 bg-white/[0.03]">
        {(meta.background ?? meta.poster) && (
          <img
            src={meta.background ?? meta.poster ?? ""}
            alt={meta.name}
            className="absolute inset-0 h-full w-full object-cover opacity-25"
          />
        )}
        <div className="absolute inset-0 bg-gradient-to-t from-[#0B0D12] via-[#0B0D12]/80 to-[#0B0D12]/50" />

        <div className="relative z-10 flex flex-col gap-6 p-6 md:flex-row md:items-end">
          {meta.poster && (
            <img
              src={meta.poster}
              alt={meta.name}
              className="aspect-[2/3] w-40 shrink-0 rounded-xl border border-white/15 object-cover shadow-2xl"
            />
          )}

          <div className="flex-1 space-y-3">
            <div className="flex flex-wrap items-center gap-2 text-xs text-neutral-300">
              <span className="rounded bg-white/10 px-2 py-0.5 uppercase tracking-wider text-sky-300">
                {meta.type}
              </span>
              {meta.releaseInfo && <span>{meta.releaseInfo}</span>}
              {meta.runtime && <span>· {meta.runtime}</span>}
              {meta.imdbRating && (
                <span className="font-semibold text-amber-300">· ★ {meta.imdbRating}</span>
              )}
            </div>

            <h1 className="text-3xl font-bold text-white">{meta.name}</h1>

            {meta.genres.length > 0 && (
              <div className="flex flex-wrap gap-1.5">
                {meta.genres.map((g) => (
                  <span
                    key={g}
                    className="rounded-full border border-white/10 bg-white/5 px-2.5 py-0.5 text-[11px] text-neutral-300"
                  >
                    {g}
                  </span>
                ))}
              </div>
            )}

            {meta.description && (
              <p className="max-w-3xl text-sm leading-relaxed text-neutral-300">
                {meta.description}
              </p>
            )}

            {(meta.director.length > 0 || meta.cast.length > 0) && (
              <div className="space-y-1 text-xs text-neutral-400">
                {meta.director.length > 0 && (
                  <p>
                    <span className="text-neutral-300">Director:</span>{" "}
                    {meta.director.join(", ")}
                  </p>
                )}
                {meta.cast.length > 0 && (
                  <p>
                    <span className="text-neutral-300">Cast:</span>{" "}
                    {meta.cast
                      .slice(0, 6)
                      .map((c) => c.name)
                      .join(", ")}
                  </p>
                )}
              </div>
            )}

            <div className="pt-2">
              <button
                type="button"
                onClick={() => void handleToggleLibrary()}
                className={`rounded-lg px-4 py-2 text-xs font-semibold transition ${
                  isSaved
                    ? "border border-emerald-400/40 bg-emerald-500/20 text-emerald-200 hover:bg-emerald-500/30"
                    : "border border-white/15 bg-white/10 text-white hover:bg-white/20"
                }`}
              >
                {isSaved ? "✓ Saved in Library" : "+ Add to Library"}
              </button>
            </div>
          </div>
        </div>
      </section>

      {/* Series Episodes + Stream Picker Grid */}
      <div className="grid gap-6 lg:grid-cols-12">
        {meta.videos.length > 0 && (
          <section className="space-y-4 lg:col-span-7">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <h2 className="text-lg font-semibold text-white">Episodes</h2>
              <div className="flex flex-wrap gap-1.5">
                {seasons.map((seasonNum) => (
                  <button
                    key={seasonNum}
                    type="button"
                    onClick={() => {
                      setSelectedSeason(seasonNum);
                      const first = meta.videos.find(
                        (v) => (v.season ?? 0) === seasonNum
                      );
                      if (first) setSelectedEpisode(first);
                    }}
                    className={`rounded-lg px-3 py-1 text-xs font-medium transition ${
                      selectedSeason === seasonNum
                        ? "bg-sky-500 text-neutral-950"
                        : "border border-white/10 bg-white/[0.04] text-neutral-300 hover:bg-white/10"
                    }`}
                  >
                    {seasonNum === 0 ? "Specials" : `Season ${seasonNum}`}
                  </button>
                ))}
              </div>
            </div>

            <div className="max-h-[460px] space-y-2.5 overflow-y-auto pr-1">
              {episodesForSeason.map((ep) => {
                const isSelected = selectedEpisode?.id === ep.id;
                return (
                  <button
                    key={ep.id}
                    type="button"
                    onClick={() => setSelectedEpisode(ep)}
                    className={`flex w-full gap-3 rounded-xl border p-2.5 text-left transition ${
                      isSelected
                        ? "border-sky-400 bg-sky-500/10"
                        : "border-white/10 bg-white/[0.03] hover:border-white/25"
                    }`}
                  >
                    <div className="h-20 w-36 shrink-0 overflow-hidden rounded-lg bg-neutral-900">
                      {ep.thumbnail ? (
                        <img
                          src={ep.thumbnail}
                          alt={ep.title}
                          className="h-full w-full object-cover"
                        />
                      ) : (
                        <div className="flex h-full items-center justify-center text-xs text-neutral-600">
                          S{ep.season ?? 0}E{ep.episode ?? 0}
                        </div>
                      )}
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-2">
                        <p className="truncate text-sm font-medium text-white">
                          {ep.episode != null ? `${ep.episode}. ` : ""}
                          {ep.title}
                        </p>
                        {ep.runtimeMinutes != null && (
                          <span className="shrink-0 text-[11px] text-neutral-500">
                            {ep.runtimeMinutes}m
                          </span>
                        )}
                      </div>
                      {ep.overview && (
                        <p className="mt-1 line-clamp-2 text-xs text-neutral-400">
                          {ep.overview}
                        </p>
                      )}
                    </div>
                  </button>
                );
              })}
            </div>
          </section>
        )}

        {/* Stream Picker */}
        <section
          className={`space-y-4 ${
            meta.videos.length > 0 ? "lg:col-span-5" : "lg:col-span-12"
          }`}
        >
          <div>
            <h2 className="text-lg font-semibold text-white">Streams</h2>
            {selectedEpisode && (
              <p className="text-xs text-neutral-400">
                S{selectedEpisode.season ?? 0}E{selectedEpisode.episode ?? 0} ·{" "}
                {selectedEpisode.title}
              </p>
            )}
          </div>

          {p2pStartingTitle && (
            <div className="flex items-center gap-3 rounded-xl border border-sky-500/40 bg-sky-950/40 px-4 py-3 text-xs text-sky-100">
              <div className="h-4 w-4 animate-spin rounded-full border-2 border-sky-400 border-t-transparent" />
              <div className="min-w-0 flex-1">
                <p className="font-semibold text-sky-200">
                  Starting P2P stream & resolving torrent metadata...
                </p>
                <p className="truncate text-[11px] text-sky-300/80">
                  {p2pStartingTitle}
                </p>
              </div>
            </div>
          )}

          {streamNotice && (
            <div className="rounded-lg border border-amber-500/40 bg-amber-950/40 px-4 py-2.5 text-xs text-amber-200">
              {streamNotice}
            </div>
          )}

          {streamError && (
            <div className="rounded-lg border border-red-500/40 bg-red-950/30 px-4 py-2.5 text-xs text-red-200">
              {streamError}
            </div>
          )}

          {loadingStreams ? (
            <div className="space-y-2">
              {Array.from({ length: 3 }).map((_, i) => (
                <div
                  key={i}
                  className="h-16 animate-pulse rounded-xl bg-white/[0.05]"
                />
              ))}
            </div>
          ) : streamGroups.length === 0 ? (
            <div className="rounded-xl border border-white/10 bg-white/[0.03] p-5 text-xs text-neutral-400">
              No streams returned for this item. Install a stream addon in the Addons tab to fetch playable sources.
            </div>
          ) : (
            <div className="space-y-3">
              {streamGroups.map((group) => (
                <div key={`${group.addon_id}:${group.manifest_url}`} className="space-y-2">
                  <p className="text-xs font-semibold uppercase tracking-wider text-neutral-400">
                    {group.addon_name}
                  </p>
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
                          className="flex w-full items-start justify-between gap-3 rounded-xl border border-white/10 bg-white/[0.04] p-3 text-left transition hover:border-sky-400/60 hover:bg-white/[0.07] disabled:opacity-50"
                        >
                          <div className="min-w-0 flex-1">
                            <p className="truncate text-sm font-medium text-white">
                              {stream.name ?? stream.title ?? `Stream #${idx + 1}`}
                            </p>
                            {(stream.description ?? stream.title) && (
                              <p className="mt-0.5 whitespace-pre-line text-xs text-neutral-400">
                                {stream.description ?? stream.title}
                              </p>
                            )}
                            {badges.length > 0 && (
                              <div className="mt-2 flex flex-wrap gap-1">
                                {badges.map((badge) => (
                                  <span
                                    key={badge}
                                    className="rounded border border-white/10 bg-white/5 px-1.5 py-0.5 text-[10px] font-medium text-neutral-200"
                                  >
                                    {badge}
                                  </span>
                                ))}
                              </div>
                            )}
                          </div>
                          <span
                            className={`shrink-0 rounded-md px-2 py-0.5 text-[10px] font-semibold uppercase ${
                              info.kind === "http"
                                ? "bg-emerald-500/20 text-emerald-300"
                                : info.kind === "p2p"
                                  ? p2pEnabled === false
                                    ? "bg-amber-500/15 text-amber-300"
                                    : "bg-sky-500/20 text-sky-300"
                                  : "bg-white/10 text-neutral-300"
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
              ))}
            </div>
          )}
        </section>
      </div>
    </div>
  );
}
