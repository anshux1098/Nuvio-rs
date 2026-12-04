import type { MetaPreview } from "../types/stremio";
import { useParallaxTilt } from "../hooks/useParallaxTilt";
import { optimizeImageUrl } from "../utils/imageUrl";

interface PosterCardProps {
  item: MetaPreview;
  onSelect: (mediaType: string, id: string) => void;
}

export function PosterCard({ item, onSelect }: PosterCardProps) {
  const { cardRef, onPointerEnter, onPointerMove, onPointerLeave } =
    useParallaxTilt<HTMLDivElement>();
  const posterUrl = optimizeImageUrl(item.poster, "poster");

  return (
    <button
      type="button"
      data-focusable="true"
      onClick={() => onSelect(item.type, item.id)}
      onPointerEnter={onPointerEnter}
      onPointerMove={onPointerMove}
      onPointerLeave={onPointerLeave}
      className="group flex w-[168px] shrink-0 flex-col text-left focus:outline-none"
    >
      <div
        ref={cardRef}
        className="tvos-card relative aspect-[2/3] w-full overflow-hidden rounded-2xl bg-white/[0.06] ring-1 ring-white/[0.1]"
      >
        {posterUrl ? (
          <img
            src={posterUrl}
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
        <div className="tvos-card-glare pointer-events-none absolute inset-0 rounded-2xl" />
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
        {[item.releaseInfo, item.type].filter(Boolean).join(" · ")}
      </p>
    </button>
  );
}
