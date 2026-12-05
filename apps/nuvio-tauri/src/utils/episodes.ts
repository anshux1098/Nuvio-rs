import type { NextEpisodeTargetInfo, VideoItem } from "../types/stremio";

export interface ParsedEpisodeId {
  imdbId: string | null;
  season: number | null;
  episode: number | null;
}

/**
 * Extracts `(imdbId, season, episode)` from explicit fields with fallback parsing of
 * Stremio episode video IDs such as `tt0944947:1:2`.
 */
export function resolveEpisodeIdentity(params: {
  imdbId?: string | null;
  contentId?: string | null;
  videoId?: string | null;
  seasonNumber?: number | null;
  episodeNumber?: number | null;
}): ParsedEpisodeId {
  let imdbId = params.imdbId?.trim() || null;
  let season = params.seasonNumber ?? null;
  let episode = params.episodeNumber ?? null;

  const rawVideoId = params.videoId?.trim() ?? "";
  const parts = rawVideoId.split(":");
  if (parts.length >= 3) {
    const [head, sRaw, eRaw] = parts;
    const headLower = head.trim().toLowerCase();
    if (headLower === "kitsu" || headLower === "mal" || headLower === "anilist") {
      const parsedEp = Number.parseInt(eRaw, 10);
      if (season === null) {
        season = 1;
      }
      if (episode === null && Number.isFinite(parsedEp) && parsedEp > 0) {
        episode = parsedEp;
      }
    } else {
      if (!imdbId && head.startsWith("tt")) {
        imdbId = head;
      }
      const parsedSeason = Number.parseInt(sRaw, 10);
      const parsedEpisode = Number.parseInt(eRaw, 10);
      if (season === null && Number.isFinite(parsedSeason) && parsedSeason >= 0) {
        season = parsedSeason;
      }
      if (episode === null && Number.isFinite(parsedEpisode) && parsedEpisode >= 0) {
        episode = parsedEpisode;
      }
    }
  }

  if (!imdbId && params.contentId?.trim().startsWith("tt")) {
    imdbId = params.contentId.trim();
  }

  return { imdbId, season, episode };
}

/**
 * Builds an ordered episode progression queue sorted by `(season ASC, episode ASC)`.
 * Excludes season 0 specials by default so normal episode playback rolls cleanly from
 * `S1E10 -> S2E1` without jumping into specials at the end of a series.
 */
export function buildOrderedEpisodesQueue(
  videos: Pick<VideoItem, "id" | "title" | "season" | "episode" | "thumbnail">[],
  fallbackBackdrop: string | null = null
): NextEpisodeTargetInfo[] {
  return [...videos]
    .filter((v) => v.id && v.id.trim() !== "")
    .sort((a, b) => {
      const sa = a.season ?? 0;
      const sb = b.season ?? 0;
      if (sa !== sb) {
        if (sa === 0) return 1;
        if (sb === 0) return -1;
        return sa - sb;
      }
      return (a.episode ?? 0) - (b.episode ?? 0);
    })
    .map((ep) => {
      const parsed = resolveEpisodeIdentity({
        videoId: ep.id,
        seasonNumber: ep.season,
        episodeNumber: ep.episode,
      });
      return {
        videoId: ep.id,
        title: ep.title,
        seasonNumber: parsed.season,
        episodeNumber: parsed.episode,
        backdrop: ep.thumbnail ?? fallbackBackdrop,
      };
    });
}

/**
 * Finds the next episode in `queue` after the current episode, supporting cross-season rollover
 * (`S1E10 -> S2E1`) and skipping season 0 specials unless the user is currently watching season 0.
 */
export function findNextEpisode(
  queue: NextEpisodeTargetInfo[],
  currentVideoId: string,
  currentSeason: number | null,
  currentEpisode: number | null
): NextEpisodeTargetInfo | null {
  if (queue.length === 0) return null;

  const current = resolveEpisodeIdentity({
    videoId: currentVideoId,
    seasonNumber: currentSeason,
    episodeNumber: currentEpisode,
  });

  const inSpecials = current.season === 0;
  const filtered = inSpecials
    ? queue.filter((ep) => (ep.seasonNumber ?? 0) === 0)
    : queue.filter((ep) => (ep.seasonNumber ?? 0) > 0);

  const list = filtered.length > 0 ? filtered : queue;
  const idx = list.findIndex(
    (ep) =>
      ep.videoId === currentVideoId ||
      (current.season !== null &&
        current.episode !== null &&
        ep.seasonNumber === current.season &&
        ep.episodeNumber === current.episode)
  );

  if (idx >= 0 && idx + 1 < list.length) {
    return list[idx + 1] ?? null;
  }
  return null;
}
