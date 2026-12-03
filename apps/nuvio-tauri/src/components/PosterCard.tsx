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
      className="group flex w-36 shrink-0 flex-col text-left focus:outline-none sm:w-40"
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-xl border border-white/10 bg-white/5 transition duration-200 group-hover:-translate-y-0.5 group-hover:border-sky-400/60 group-hover:shadow-lg group-hover:shadow-sky-950/40">
        {item.poster ? (
          <img
            src={item.poster}
            alt={item.name}
            loading="lazy"
            className="h-full w-full object-cover transition duration-300 group-hover:scale-105"
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center p-3 text-center text-xs text-neutral-500">
            {item.name}
          </div>
        )}
        {item.imdbRating && (
          <span className="absolute top-2 right-2 rounded bg-black/75 px-1.5 py-0.5 text-[10px] font-semibold text-amber-300 backdrop-blur-sm">
            ★ {item.imdbRating}
          </span>
        )}
      </div>
      <p className="mt-2 truncate text-xs font-medium text-neutral-100 group-hover:text-white">
        {item.name}
      </p>
      <p className="truncate text-[11px] text-neutral-500">
        {[item.releaseInfo, item.type].filter(Boolean).join(" · ")}
      </p>
    </button>
  );
}
