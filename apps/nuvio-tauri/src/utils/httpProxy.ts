import { invoke } from "@tauri-apps/api/core";

export interface HttpProxyStartResponse {
  proxied: boolean;
  session_id: string | null;
  stream_url: string;
  headers: Record<string, string> | null;
  range_supported: boolean;
  total_len: number | null;
}

export interface PreparedHttpPlayback {
  url: string;
  headers: Record<string, string> | null;
  localSessionId: string | null;
  videoSizeBytes: number | null;
}

/**
 * Returns `true` for ephemeral loopback proxy URLs (such as `veloce-4k`'s `/play/<token>` or
 * `/hls/<token>`) that expire when the local addon restarts and must never be stored in
 * `stream_link_cache`.
 */
export function isEphemeralLoopbackProxyUrl(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl.trim());
    const host = parsed.hostname.toLowerCase().replace(/\.+$/, "");
    const isLoopback =
      host === "localhost" ||
      host === "0.0.0.0" ||
      host === "::1" ||
      host === "[::1]" ||
      /^127\.\d{1,3}\.\d{1,3}\.\d{1,3}$/.test(host);
    if (!isLoopback) return false;
    const p = parsed.pathname.toLowerCase();
    return (
      p.startsWith("/play/") ||
      p.startsWith("/hls/") ||
      p.startsWith("/proxy/") ||
      p.startsWith("/stream/")
    );
  } catch {
    return false;
  }
}

/**
 * Starts the in-process 8-worker parallel Range proxy for remote non-HLS HTTP(S) streams.
 * Loopback proxies (e.g. `veloce-4k` `/play/<token>`) and HLS playlists bypass proxying
 * automatically so there is never a triple-hop or double-buffering.
 */
export async function prepareHttpStreamForPlayback(
  rawUrl: string,
  rawHeaders: Record<string, string> | null,
  videoSizeBytes: number | null
): Promise<PreparedHttpPlayback> {
  try {
    const res = await invoke<HttpProxyStartResponse>("http_proxy_start", {
      url: rawUrl,
      headers: rawHeaders,
      videoSize: videoSizeBytes,
    });
    return {
      url: res.stream_url,
      headers: res.headers,
      localSessionId: res.session_id,
      videoSizeBytes: res.total_len ?? videoSizeBytes,
    };
  } catch {
    return {
      url: rawUrl,
      headers: rawHeaders,
      localSessionId: null,
      videoSizeBytes,
    };
  }
}
