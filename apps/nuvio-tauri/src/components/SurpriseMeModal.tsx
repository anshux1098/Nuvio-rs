import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { MetaResponse, SurprisePick } from "../types/stremio";
import { optimizeImageUrl } from "../utils/imageUrl";

interface SurpriseMeModalProps {
  pick: SurprisePick | null;
  muted: boolean;
  isInLibrary: boolean;
  onClose: () => void;
  onNextPick: () => void;
  onOpenDetail: (mediaType: string, id: string) => void;
  onToggleWatchlist: () => void;
}

export function SurpriseMeModal({
  pick,
  muted,
  isInLibrary,
  onClose,
  onNextPick,
  onOpenDetail,
  onToggleWatchlist,
}: SurpriseMeModalProps) {
  const [trailerKey, setTrailerKey] = useState<string | null>(null);

  useEffect(() => {
    setTrailerKey(null);
    if (!pick) return;
    let cancelled = false;
    void invoke<MetaResponse>("meta_fetch", {
      mediaType: pick.item.type,
      id: pick.item.id,
    })
      .then((res) => {
        if (cancelled) return;
        const yt = res.meta.trailers?.find((t) => t.key);
        if (yt?.key) setTrailerKey(yt.key);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [pick?.item.id, pick?.item.type]);

  useEffect(() => {
    if (!pick) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [pick]);

  if (!pick) return null;

  const { item } = pick;
  const bgUrl = optimizeImageUrl(item.background ?? item.landscapePoster ?? item.poster, "backdrop");
  const logoUrl = item.logo ? optimizeImageUrl(item.logo, "logo") : null;

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label="Surprise Me Pick"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/82 p-8 backdrop-blur-xl"
      onClick={onClose}
    >
      <div
        className="apple-glass grid w-full max-w-5xl grid-cols-1 gap-6 rounded-3xl p-8 lg:grid-cols-12"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex flex-col justify-between gap-4 lg:col-span-5">
          <div className="space-y-3">
            <span className="inline-block rounded-full bg-white px-3 py-1 text-[11px] font-bold uppercase tracking-wider text-[#08090C]">
              🎲 {pick.reasonLabel}
            </span>
            {logoUrl ? (
              <img src={logoUrl} alt={item.name} className="max-h-14 max-w-[260px] object-contain" />
            ) : (
              <h2 className="text-3xl font-bold text-white">{item.name}</h2>
            )}
            <p className="text-xs text-white/60">
              {[item.releaseInfo, item.runtime, item.imdbRating ? `★ ${item.imdbRating}` : null]
                .filter(Boolean)
                .join(" · ")}
            </p>
            <p className="line-clamp-4 text-sm leading-relaxed text-white/75">
              {item.description ?? "A hand-picked title tailored from your catalogs."}
            </p>
          </div>

          <div className="flex flex-wrap gap-2.5 pt-2">
            <button
              type="button"
              onClick={() => {
                onClose();
                onOpenDetail(item.type, item.id);
              }}
              className="apple-pill-cta rounded-full px-5 py-2.5 text-xs font-bold"
            >
              ▶ Watch Now
            </button>
            <button
              type="button"
              onClick={onNextPick}
              className="rounded-full border border-white/20 bg-white/10 px-4 py-2.5 text-xs font-semibold text-white transition hover:bg-white hover:text-[#08090C]"
            >
              🎲 Next Pick
            </button>
            <button
              type="button"
              onClick={onToggleWatchlist}
              className="rounded-full border border-white/20 bg-white/10 px-4 py-2.5 text-xs font-semibold text-white transition hover:bg-white hover:text-[#08090C]"
            >
              {isInLibrary ? "✓ Saved" : "+ Watchlist"}
            </button>
            <button
              type="button"
              onClick={onClose}
              className="rounded-full px-3.5 py-2.5 text-xs text-white/60 hover:text-white"
            >
              Close
            </button>
          </div>
        </div>

        <div className="relative aspect-video w-full overflow-hidden rounded-2xl bg-black ring-1 ring-white/15 lg:col-span-7">
          {trailerKey ? (
            <iframe
              key={trailerKey}
              title={`${item.name} Trailer`}
              src={`https://www.youtube-nocookie.com/embed/${encodeURIComponent(
                trailerKey,
              )}?autoplay=1&mute=${muted ? 1 : 0}&controls=1&rel=0&modestbranding=1`}
              allow="autoplay; encrypted-media"
              className="h-full w-full border-0"
            />
          ) : bgUrl ? (
            <img src={bgUrl} alt={item.name} className="h-full w-full object-cover" />
          ) : null}
        </div>
      </div>
    </div>
  );
}
