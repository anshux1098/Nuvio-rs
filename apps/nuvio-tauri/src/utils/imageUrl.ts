export type ImageVariant = "poster" | "still" | "backdrop" | "logo";

const TMDB_TARGET_WIDTH: Record<ImageVariant, number> = {
  poster: 342,
  still: 780,
  backdrop: 1280,
  logo: 500,
};

/**
 * Rewrites oversized artwork URLs (TMDB, Metahub) to resolution-matched sizes
 * to keep WebView2 decoded image memory low without sacrificing sharpness.
 */
export function optimizeImageUrl(
  url: string | null | undefined,
  variant: ImageVariant
): string | null {
  if (!url) return null;
  const trimmed = url.trim();
  if (!trimmed) return null;

  let parsed: URL;
  try {
    parsed = new URL(trimmed);
  } catch {
    return trimmed;
  }

  const host = parsed.hostname.toLowerCase();

  // TMDB: image.tmdb.org/t/p/<original|wNNN>/<file>
  if (host === "image.tmdb.org" || host.endsWith(".tmdb.org")) {
    const match = parsed.pathname.match(/^\/t\/p\/(original|w(\d+))\/(.+)$/i);
    if (match) {
      const targetWidth = TMDB_TARGET_WIDTH[variant];
      const sizeToken = match[1].toLowerCase();
      const existingWidth = match[2] ? Number(match[2]) : null;
      const restPath = match[3];

      if (sizeToken === "original" || (existingWidth !== null && existingWidth > targetWidth)) {
        parsed.pathname = `/t/p/w${targetWidth}/${restPath}`;
        return parsed.toString();
      }
    }
    return trimmed;
  }

  // Metahub: images.metahub.space/poster/large/<id>/img -> /poster/medium/<id>/img
  if (host === "images.metahub.space" && variant === "poster") {
    if (/\/poster\/large\//i.test(parsed.pathname)) {
      parsed.pathname = parsed.pathname.replace(/\/poster\/large\//i, "/poster/medium/");
      return parsed.toString();
    }
    return trimmed;
  }

  return trimmed;
}
