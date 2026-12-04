import type { MetaPreview } from "../types/stremio";

interface PosterCardProps {
  item: MetaPreview;
  onSelect: (mediaType: string, id: string) => void;
}

export function PosterCard({ item, onSelect }: PosterCardProps) {
  return (
    <button
      type="button"
      onClick={() => onSelect(item.type, item.id)}
      className="group flex w-[168px] shrink-0 flex-col text-left focus:outline-none"
    >
      <div className="apple-card-hover relative aspect-[2/3] w-full overflow-hidden rounded-2xl bg-white/[0.06] ring-1 ring-white/[0.08] group-hover:ring-white/25 group-focus-visible:ring-2 group-focus-visible:ring-[#0A84FF]">
        {item.poster ? (
          <img
            src={item.poster}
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
        {item.imdbRating && (
          <span className="absolute top-2.5 right-2.5 rounded-full bg-black/65 px-2 py-0.5 text-[10px] font-semibold text-white/95 backdrop-blur-md">
            ★ {item.imdbRating}
          </span>
        )}
      </div>
      <p className="mt-2.5 truncate text-[13px] font-medium text-[#F5F5F7] transition group-hover:text-white">
        {item.name}
      </p>
      <p className="truncate text-[12px] text-white/50">
        {[item.releaseInfo, item.type].filter(Boolean).join(" · ")}
      </p>
    </button>
  );
}
