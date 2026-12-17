/**
 * Extracts a subtle dark Apple TV-style ambient glow tint from an artwork URL,
 * falling back to deterministic obsidian hues if CORS blocks canvas reads.
 */
const tintCache = new Map<string, string>();
const MAX_TINT_CACHE = 64;

function cacheTint(key: string, value: string) {
  if (tintCache.size >= MAX_TINT_CACHE) {
    const firstKey = tintCache.keys().next().value;
    if (firstKey !== undefined) tintCache.delete(firstKey);
  }
  tintCache.set(key, value);
}

const FALLBACK_TINTS = [
  "rgba(56, 114, 184, 0.24)",
  "rgba(128, 76, 172, 0.22)",
  "rgba(44, 134, 132, 0.22)",
  "rgba(168, 92, 64, 0.20)",
  "rgba(72, 98, 168, 0.24)",
];

function fallbackTintForKey(key: string): string {
  let hash = 0;
  for (let i = 0; i < key.length; i++) {
    hash = (hash * 31 + key.charCodeAt(i)) | 0;
  }
  return FALLBACK_TINTS[Math.abs(hash) % FALLBACK_TINTS.length];
}

export async function extractAmbientTint(imageUrl: string | null | undefined): Promise<string> {
  if (!imageUrl) return FALLBACK_TINTS[0];
  const cached = tintCache.get(imageUrl);
  if (cached) return cached;

  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => {
      try {
        const canvas = document.createElement("canvas");
        canvas.width = 16;
        canvas.height = 16;
        const ctx = canvas.getContext("2d");
        if (!ctx) throw new Error("no 2d context");
        ctx.drawImage(img, 0, 0, 16, 16);
        const data = ctx.getImageData(0, 0, 16, 16).data;
        let r = 0;
        let g = 0;
        let b = 0;
        let count = 0;
        for (let i = 0; i < data.length; i += 4) {
          const lum = 0.299 * data[i] + 0.587 * data[i + 1] + 0.114 * data[i + 2];
          if (lum > 24 && lum < 230) {
            r += data[i];
            g += data[i + 1];
            b += data[i + 2];
            count++;
          }
        }
        if (count === 0) throw new Error("neutral image");
        const tint = `rgba(${Math.round(r / count)}, ${Math.round(g / count)}, ${Math.round(b / count)}, 0.26)`;
        cacheTint(imageUrl, tint);
        resolve(tint);
      } catch {
        const fb = fallbackTintForKey(imageUrl);
        cacheTint(imageUrl, fb);
        resolve(fb);
      }
    };
    img.onerror = () => {
      const fb = fallbackTintForKey(imageUrl);
      cacheTint(imageUrl, fb);
      resolve(fb);
    };
    img.src = imageUrl;
  });
}
