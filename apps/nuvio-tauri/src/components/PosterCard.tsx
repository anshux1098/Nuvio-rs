import { memo, useEffect, useRef, useState } from "react";
import type { MetaPreview } from "../types/stremio";
import { useParallaxTilt } from "../hooks/useParallaxTilt";
import { optimizeImageUrl } from "../utils/imageUrl";

interface PosterCardProps {
  item: MetaPreview;
  onSelect: (mediaType: string, id: string) => void;
  variant?: "poster" | "landscape";
  rank?: number;
  reasonLabel?: string;
  isWatched?: boolean;
  isInLibrary?: boolean;
  onFocusOrHover?: (item: MetaPreview) => void;
  onQuickToggleWatchlist?: (item: MetaPreview) => void;
  onQuickPlay?: (item: MetaPreview) => void;
}

export const PosterCard = memo(function PosterCard({
  item,
  onSelect,
  variant = "poster",
  rank,
  reasonLabel,
  isWatched = false,
  isInLibrary = false,
  onFocusOrHover,
  onQuickToggleWatchlist,
  onQuickPlay,
}: PosterCardProps) {
  const { cardRef, onPointerEnter, onPointerMove, onPointerLeave } =
    useParallaxTilt<HTMLDivElement>();
  const [menuOpen, setMenuOpen] = useState(false);
  const holdTimerRef = useRef<number | null>(null);

  const isLandscape = variant === "landscape";
  const imgUrl = isLandscape
    ? optimizeImageUrl(item.landscapePoster ?? item.background ?? item.poster, "backdrop")
    : optimizeImageUrl(item.poster ?? item.landscapePoster, "poster");
  const logoUrl = isLandscape && item.logo ? optimizeImageUrl(item.logo, "poster") : null;

  useEffect(() => {
    if (!menuOpen) return;
    const dismiss = () => setMenuOpen(false);
    window.addEventListener("mousedown", dismiss);
    window.addEventListener("keydown", dismiss);
    return () => {
      window.removeEventListener("mousedown", dismiss);
      window.removeEventListener("keydown", dismiss);
    };
  }, [menuOpen]);

  useEffect(() => {
    return () => {
      if (holdTimerRef.current) window.clearTimeout(holdTimerRef.current);
    };
  }, []);

  const clearHold = () => {
    if (holdTimerRef.current) {
      window.clearTimeout(holdTimerRef.current);
      holdTimerRef.current = null;
    }
  };

  return (
    <div className={`relative flex shrink-0 items-end ${rank ? "gap-1.5" : ""}`}>
      {rank != null && (
        <span className="top10-rank-num -mr-4 mb-5 z-0 pointer-events-none">{rank}</span>
      )}
      <div className="relative z-10">
        <button
          type="button"
          data-focusable="true"
          onClick={() => {
            if (menuOpen) {
              setMenuOpen(false);
              return;
            }
            onSelect(item.type, item.id);
          }}
          onContextMenu={(e) => {
            if (onQuickToggleWatchlist || onQuickPlay) {
              e.preventDefault();
              setMenuOpen((v) => !v);
            }
          }}
          onPointerDown={() => {
            if (onQuickToggleWatchlist || onQuickPlay) {
              clearHold();
              holdTimerRef.current = window.setTimeout(() => setMenuOpen(true), 550);
            }
          }}
          onPointerUp={clearHold}
          onPointerCancel={clearHold}
          onPointerEnter={() => {
            onPointerEnter();
            onFocusOrHover?.(item);
          }}
          onPointerMove={onPointerMove}
          onPointerLeave={() => {
            clearHold();
            onPointerLeave();
          }}
          onFocus={() => onFocusOrHover?.(item)}
          onKeyDown={(e) => {
            if ((e.key === "m" || e.key === "M") && (onQuickToggleWatchlist || onQuickPlay)) {
              e.preventDefault();
              setMenuOpen((v) => !v);
            } else if (e.key === "Escape" && menuOpen) {
              e.preventDefault();
              setMenuOpen(false);
            }
          }}
          className={`group flex shrink-0 flex-col text-left focus:outline-none ${
            isLandscape ? "w-[292px]" : "w-[168px]"
          }`}
        >
          <div
            ref={cardRef}
            className={`tvos-card relative w-full overflow-hidden rounded-2xl bg-white/[0.06] ring-1 ring-white/[0.1] ${
              isLandscape ? "aspect-video" : "aspect-[2/3]"
            }`}
          >
            {imgUrl ? (
              <img
                src={imgUrl}
                alt={item.name}
                loading="lazy"
                decoding="async"
                className="h-full w-full object-cover"
              />
            ) : (
              <div className="flex h-full w-full items-center justify-center p-4 text-center text-xs font-medium text-white/45">
                {item.name}
              </div>
            )}

            {isLandscape && (
              <div className="pointer-events-none absolute inset-0 bg-gradient-to-t from-black/85 via-black/20 to-transparent" />
            )}

            {isLandscape && logoUrl && (
              <img
                src={logoUrl}
                alt={item.name}
                className="pointer-events-none absolute bottom-3 left-3 max-h-10 max-w-[68%] object-contain drop-shadow-[0_2px_10px_rgba(0,0,0,0.85)]"
              />
            )}

            <div className="tvos-card-glare pointer-events-none absolute inset-0 rounded-2xl" />

            {reasonLabel && (
              <span className="absolute top-2.5 left-2.5 rounded-full bg-white/90 px-2.5 py-0.5 text-[10px] font-bold tracking-tight text-[#08090C] shadow-md">
                {reasonLabel}
              </span>
            )}

            {!reasonLabel && isWatched && (
              <span className="absolute top-2.5 left-2.5 rounded-full bg-emerald-400/90 px-2 py-0.5 text-[10px] font-bold text-[#08090C]">
                ✓ Watched
              </span>
            )}

            {item.imdbRating && (
              <span className="absolute top-2.5 right-2.5 rounded-full bg-black/65 px-2 py-0.5 text-[10px] font-semibold text-white/95 backdrop-blur-md">
                ★ {item.imdbRating}
              </span>
            )}
          </div>
          <p className="mt-2.5 truncate text-[13px] font-medium text-[#F5F5F7] transition group-hover:text-white group-focus-visible:text-white">
            {item.name}
          </p>
          <p className="truncate text-[12px] text-white/50">
            {[item.releaseInfo, item.genres?.[0] ?? item.type].filter(Boolean).join(" · ")}
          </p>
        </button>

        {menuOpen && (
          <div
            className="apple-glass absolute right-0 bottom-12 z-40 w-48 rounded-2xl p-1.5 shadow-2xl"
            onMouseDown={(e) => e.stopPropagation()}
            onMouseLeave={() => setMenuOpen(false)}
          >
            {onQuickPlay && (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  setMenuOpen(false);
                  onQuickPlay(item);
                }}
                className="flex w-full items-center gap-2 rounded-xl px-3 py-2 text-left text-xs font-semibold text-white hover:bg-white hover:text-[#08090C]"
              >
                ▶ Play Best Stream
              </button>
            )}
            {onQuickToggleWatchlist && (
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  setMenuOpen(false);
                  onQuickToggleWatchlist(item);
                }}
                className="flex w-full items-center gap-2 rounded-xl px-3 py-2 text-left text-xs font-medium text-white hover:bg-white hover:text-[#08090C]"
              >
                {isInLibrary ? "✓ Remove from Watchlist" : "+ Add to Watchlist"}
              </button>
            )}
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                setMenuOpen(false);
                onSelect(item.type, item.id);
              }}
              className="flex w-full items-center gap-2 rounded-xl px-3 py-2 text-left text-xs font-medium text-white/80 hover:bg-white hover:text-[#08090C]"
            >
              ⓘ Details & Sources
            </button>
          </div>
        )}
      </div>
    </div>
  );
});
