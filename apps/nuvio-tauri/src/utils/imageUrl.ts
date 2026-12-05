export type ImageVariant = "poster" | "still" | "backdrop" | "logo";

const TMDB_TARGET_WIDTH: Record<ImageVariant, number> = {
  poster: 342,
  still: 780,
  backdrop: 1280,
  logo: 500,
};

let imageBridgeBaseUrl: string | null = null;

/** Registers the local loopback HTTP bridge origin (`http://127.0.0.1:<port>`) for disk-cached artwork. */
export function setImageBridgeBaseUrl(baseUrl: string | null): void {
  const clean = baseUrl?.trim().replace(/\/+$/, "") || null;
  imageBridgeBaseUrl = clean;
}

function wrapWithImageBridge(url: string): string {
  if (!imageBridgeBaseUrl) return url;
  if (url.startsWith(imageBridgeBaseUrl)) return url;
  return `${imageBridgeBaseUrl}/image?url=${encodeURIComponent(url)}`;
}

/**
 * Rewrites oversized artwork URLs (TMDB, Metahub) to resolution-matched sizes
 * to keep WebView2 decoded image memory low without sacrificing sharpness, and routes
 * remote http(s) URLs through the local disk LRU image cache bridge when initialized.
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

  const scheme = parsed.protocol.toLowerCase();
  if (scheme !== "http:" && scheme !== "https:") {
    return trimmed;
  }

  const host = parsed.hostname.toLowerCase();
  let resized = trimmed;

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
        resized = parsed.toString();
      }
    }
    return wrapWithImageBridge(resized);
  }

  // Metahub: images.metahub.space/poster/large/<id>/img -> /poster/medium/<id>/img
  if (host === "images.metahub.space" && variant === "poster") {
    if (/\/poster\/large\//i.test(parsed.pathname)) {
      parsed.pathname = parsed.pathname.replace(/\/poster\/large\//i, "/poster/medium/");
      resized = parsed.toString();
    }
    return wrapWithImageBridge(resized);
  }

  return wrapWithImageBridge(resized);
}
