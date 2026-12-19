import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { MetaPreview, MetaResponse, PlayerSettings } from "../types/stremio";
import { optimizeImageUrl } from "../utils/imageUrl";
import { extractAmbientTint } from "../utils/ambientTint";

const trailerKeyCache = new Map<string, string | null>();
const MAX_TRAILER_CACHE = 80;

function cacheTrailerKey(cacheKey: string, val: string | null) {
  if (trailerKeyCache.size >= MAX_TRAILER_CACHE) {
    const oldest = trailerKeyCache.keys().next().value;
    if (oldest !== undefined) trailerKeyCache.delete(oldest);
  }
  trailerKeyCache.set(cacheKey, val);
}

interface ImmersivePreviewStageProps {
  item: MetaPreview | null;
  settings: PlayerSettings;
  isInLibrary: boolean;
  onOpenDetail: (mediaType: string, id: string) => void;
  onToggleWatchlist: (item: MetaPreview) => void;
  onToggleSound: () => void;
  onSurpriseMe: () => void;
}

export function ImmersivePreviewStage({
  item,
  settings,
  isInLibrary,
  onOpenDetail,
  onToggleWatchlist,
  onToggleSound,
  onSurpriseMe,
}: ImmersivePreviewStageProps) {
  const [stageInfoVisible, setStageInfoVisible] = useState(false);
  const [trailerKey, setTrailerKey] = useState<string | null>(null);
  const [trailerPlaying, setTrailerPlaying] = useState(false);
  const [ambientTint, setAmbientTint] = useState("rgba(56, 114, 184, 0.22)");

  const mode = settings.hover_preview_mode || "fast";
  const infoDelayMs = mode === "cinema" ? 10_000 : mode === "fast" ? 500 : 0;
  const trailerDelayMs = mode === "cinema" ? 30_000 : mode === "fast" ? 3_000 : 0;

  useEffect(() => {
    setStageInfoVisible(false);
    setTrailerKey(null);
    setTrailerPlaying(false);

    if (!item || mode === "off") {
      setStageInfoVisible(Boolean(item));
      return;
    }

    let cancelled = false;
    const cacheKey = `${item.type}:${item.id}`;
    const bgUrl = optimizeImageUrl(item.background ?? item.landscapePoster ?? item.poster, "backdrop");
    let trailerTimer: number | null = null;

    // Wait for Stage 1 dwell before firing ambient tint decode or meta_fetch (zero spam on fast sweeps)
    const infoTimer = window.setTimeout(() => {
      if (cancelled) return;
      setStageInfoVisible(true);
      if (settings.ambient_tint_enabled) {
        void extractAmbientTint(bgUrl).then((tint) => {
          if (!cancelled) setAmbientTint(tint);
        });
      }

      const cachedKey = trailerKeyCache.get(cacheKey);
      const fetchPromise =
        cachedKey !== undefined
          ? Promise.resolve(cachedKey)
          : invoke<MetaResponse>("meta_fetch", {
              mediaType: item.type,
              id: item.id,
            })
              .then((res) => {
                const yt =
                  res.meta.trailers?.find(
                    (t) => t.key && t.site.toLowerCase().includes("youtube"),
                  ) ?? res.meta.trailers?.find((t) => t.key);
                const key = yt?.key ?? null;
                cacheTrailerKey(cacheKey, key);
                return key;
              })
              .catch(() => {
                cacheTrailerKey(cacheKey, null);
                return null;
              });

      const remainingDelay = Math.max(0, trailerDelayMs - infoDelayMs);
      trailerTimer = window.setTimeout(() => {
        void fetchPromise.then((key) => {
          if (!cancelled && key) {
            setTrailerKey(key);
            setTrailerPlaying(true);
          }
        });
      }, remainingDelay);
    }, infoDelayMs);

    return () => {
      cancelled = true;
      window.clearTimeout(infoTimer);
      if (trailerTimer !== null) window.clearTimeout(trailerTimer);
    };
  }, [item?.id, item?.type, mode, infoDelayMs, trailerDelayMs, settings.ambient_tint_enabled]);

  if (!item) return null;

  const backdropUrl = optimizeImageUrl(
    item.background ?? item.landscapePoster ?? item.poster,
    "backdrop",
  );
  const logoUrl = item.logo ? optimizeImageUrl(item.logo, "logo") : null;
  const showVideo = trailerPlaying && Boolean(trailerKey) && mode !== "off";

  return (
    <section
      className="ambient-glow-stage relative mx-8 mb-6 overflow-hidden rounded-3xl border border-white/[0.12] bg-[#0D1017] shadow-2xl"
      style={
        settings.ambient_tint_enabled
          ? {
              backgroundImage: `radial-gradient(ellipse at 25% 50%, ${ambientTint}, rgba(8, 9, 12, 0.96) 72%)`,
            }
          : undefined
      }
    >
      {/* YouTube-compliant split layout: metadata on left, unobstructed 16:9 media on right */}
      <div className="grid min-h-[270px] grid-cols-1 items-center gap-6 p-7 lg:grid-cols-12">
        <div
          className={`flex flex-col gap-3 transition-opacity duration-500 lg:col-span-6 ${
            stageInfoVisible ? "opacity-100" : "opacity-80"
          }`}
        >
          <div className="flex flex-wrap items-center gap-2 text-[11px] font-semibold uppercase tracking-wider text-white/65">
            <span className="rounded-full bg-white/15 px-2.5 py-0.5 text-white">
              {item.type}
            </span>
            {item.releaseInfo && <span>{item.releaseInfo}</span>}
            {item.runtime && <span>· {item.runtime}</span>}
            {item.imdbRating && (
              <span className="text-amber-300">· ★ {item.imdbRating}</span>
            )}
            {item.genres?.slice(0, 3).map((g) => (
              <span key={g} className="text-white/50">
                · {g}
              </span>
            ))}
          </div>

          {logoUrl ? (
            <img
              src={logoUrl}
              alt={item.name}
              className="max-h-16 max-w-[340px] object-contain object-left drop-shadow-lg"
            />
          ) : (
            <h2 className="line-clamp-2 text-3xl font-bold tracking-tight text-[#F5F5F7]">
              {item.name}
            </h2>
          )}

          {item.description && (
            <p className="line-clamp-3 max-w-xl text-sm leading-relaxed text-white/70">
              {item.description}
            </p>
          )}

          <div className="mt-2 flex flex-wrap items-center gap-3">
            <button
              type="button"
              onClick={() => onOpenDetail(item.type, item.id)}
              className="apple-pill-cta rounded-full px-6 py-2.5 text-xs font-bold tracking-wide"
            >
              ▶ Watch &amp; Details
            </button>
            <button
              type="button"
              onClick={() => onToggleWatchlist(item)}
              className="rounded-full border border-white/20 bg-white/[0.08] px-5 py-2.5 text-xs font-semibold text-white transition hover:bg-white hover:text-[#08090C]"
            >
              {isInLibrary ? "✓ In Watchlist" : "+ Watchlist"}
            </button>
            <button
              type="button"
              onClick={onSurpriseMe}
              className="rounded-full border border-white/15 bg-white/[0.06] px-4 py-2.5 text-xs font-semibold text-white/90 transition hover:bg-white hover:text-[#08090C]"
            >
              🎲 Surprise Me
            </button>
            {mode !== "off" && (
              <button
                type="button"
                onClick={onToggleSound}
                title="Toggle Preview Autoplay Sound"
                className="rounded-full border border-white/15 bg-white/[0.06] px-3.5 py-2.5 text-xs font-medium text-white/80 transition hover:bg-white hover:text-[#08090C]"
              >
                {settings.hover_preview_sound ? "🔊 Sound On" : "🔇 Muted"}
              </button>
            )}
          </div>
        </div>

        {/* Unobstructed 16:9 Stage (Zero overlay text over YouTube player) */}
        <div className="relative aspect-video w-full overflow-hidden rounded-2xl bg-black ring-1 ring-white/15 lg:col-span-6">
          {showVideo && trailerKey ? (
            <iframe
              key={`${trailerKey}-${settings.hover_preview_sound}`}
              title={`${item.name} Trailer Preview`}
              src={`https://www.youtube-nocookie.com/embed/${encodeURIComponent(
                trailerKey,
              )}?autoplay=1&mute=${settings.hover_preview_sound ? 0 : 1}&controls=0&rel=0&modestbranding=1&playsinline=1`}
              allow="autoplay; encrypted-media"
              className="h-full w-full border-0"
            />
          ) : backdropUrl ? (
            <img
              key={backdropUrl}
              src={backdropUrl}
              alt={item.name}
              className="h-full w-full object-cover transition-opacity duration-500"
            />
          ) : (
            <div className="flex h-full w-full items-center justify-center text-sm text-white/40">
              {item.name}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
