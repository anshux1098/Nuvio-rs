import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { AddonsView } from "./components/AddonsView";
import { AmbientScreensaver } from "./components/AmbientScreensaver";
import {
  CommandPalette,
  type CommandPaletteActionId,
} from "./components/CommandPalette";
import { DetailView } from "./components/DetailView";
import { DiscoverView } from "./components/DiscoverView";
import { DownloadsView } from "./components/DownloadsView";
import { HomeView } from "./components/HomeView";
import { LibraryView, type LibraryFilterType } from "./components/LibraryView";
import { SearchView } from "./components/SearchView";
import type { SettingsSection } from "./components/SettingsView";
import { Titlebar, type NavTab } from "./components/Titlebar";
import { buildOrderedEpisodesQueue, resolveEpisodeIdentity } from "./utils/episodes";
import {
  isEphemeralLoopbackProxyUrl,
  prepareHttpStreamForPlayback,
} from "./utils/httpProxy";
import { setImageBridgeBaseUrl } from "./utils/imageUrl";
import { DEFAULT_SUBTITLE_STYLE } from "./types/player";
import type {
  AddonStreamGroup,
  BootstrapPayload,
  CachedStreamLink,
  LocalMediaPlayResult,
  MetaPreview,
  P2pStartResponse,
  PlayerLaunchTarget,
  PlayerSettings,
  StreamItem,
  WatchProgressEntry,
} from "./types/stremio";

const PlayerOverlay = lazy(() => import("./components/PlayerOverlay"));
const SettingsView = lazy(() => import("./components/SettingsView"));

const DEFAULT_PLAYER_SETTINGS: PlayerSettings = {
  default_aspect_mode: "fit",
  preferred_audio_lang: null,
  preferred_subtitle_lang: null,
  subtitle_style: DEFAULT_SUBTITLE_STYLE,
  skip_intro_enabled: true,
  auto_skip_types: [],
  p2p_enabled: true,
  hidden_home_catalogs: [],
  custom_home_catalog_order: [],
  graphics_profile: "low_memory",
  hwdec_mode: "auto_safe",
  ambient_screensaver_enabled: true,
  blur_unwatched_episodes: false,
  map_dv7_to_hevc: false,
  nvidia_rtx_super_resolution_enabled: false,
  nvidia_rtx_hdr_enabled: false,
  auto_select_enabled: false,
  auto_select_max_resolution: "any",
  auto_select_prefer_cached: true,
  auto_select_exclude_dv: false,
  auto_select_exclude_hdr: false,
  auto_select_max_size_gb: null,
  external_player_preset: "none",
  external_player_path: null,
  discover_last_type: null,
  discover_last_catalog_key: null,
  discover_last_genre: null,
  discord_rpc_enabled: false,
  discord_client_id: null,
  watch_party_relay_url: null,
  watch_party_nickname: null,
  hover_preview_mode: "fast",
  hover_preview_sound: false,
  instant_play_mode: false,
  smart_rewind_subtitles: true,
  ambient_tint_enabled: true,
};

const AMBIENT_IDLE_TIMEOUT_MS = 4 * 60 * 1000;

interface DetailRoute {
  mediaType: string;
  id: string;
}

const SAMPLE_HLS_URL = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";
const TAB_ORDER: NavTab[] = [
  "home",
  "discover",
  "calendar",
  "search",
  "library",
  "downloads",
  "addons",
  "settings",
];

export function App() {
  const [bootstrap, setBootstrap] = useState<BootstrapPayload | null>(null);
  const [loading, setLoading] = useState(true);
  const [imageBridgeReady, setImageBridgeReady] = useState(false);
  const [bootError, setBootError] = useState<string | null>(null);

  const [activeTab, setActiveTab] = useState<NavTab>("home");
  const [detailRoute, setDetailRoute] = useState<DetailRoute | null>(null);
  const [playerTarget, setPlayerTarget] = useState<PlayerLaunchTarget | null>(null);
  const [pendingDeepLinkUrl, setPendingDeepLinkUrl] = useState<string | null>(null);
  const [scrolled, setScrolled] = useState(false);
  const [commandPaletteOpen, setCommandPaletteOpen] = useState(false);
  const [settingsInitialSection, setSettingsInitialSection] =
    useState<SettingsSection>("playback");
  const [featuredItems, setFeaturedItems] = useState<MetaPreview[]>([]);
  const [screensaverActive, setScreensaverActive] = useState(false);
  const [dragOverlayActive, setDragOverlayActive] = useState(false);
  const [globalToast, setGlobalToast] = useState<string | null>(null);
  const [libraryInitialFilter, setLibraryInitialFilter] =
    useState<LibraryFilterType>("all");
  const [libraryFilterNonce, setLibraryFilterNonce] = useState(0);

  const scrollContainerRef = useRef<HTMLElement | null>(null);
  const globalToastTimerRef = useRef<number | null>(null);
  const playerTargetRef = useRef<PlayerLaunchTarget | null>(null);
  const savedScrollTopRef = useRef<number>(0);
  const tabScrollPositionsRef = useRef<Record<string, number>>({});
  const currentRouteKeyRef = useRef<string>("tab:home");
  const restoringScrollRef = useRef<boolean>(false);
  const resumeInFlightRef = useRef<boolean>(false);

  const [visitedBrowseTabs, setVisitedBrowseTabs] = useState<{
    profileIndex: number;
    home: boolean;
    discover: boolean;
    library: boolean;
  }>({ profileIndex: 1, home: true, discover: false, library: false });

  const launchPlayerTarget = useCallback((next: PlayerLaunchTarget) => {
    const prev = playerTargetRef.current;
    if (!prev && scrollContainerRef.current) {
      savedScrollTopRef.current = scrollContainerRef.current.scrollTop;
    }
    if (prev?.p2pSessionId && prev.p2pSessionId !== next.p2pSessionId) {
      void invoke("engine_stop_session", { sessionId: prev.p2pSessionId }).catch(() => {});
    }
    if (prev?.localSessionId && prev.localSessionId !== next.localSessionId) {
      void invoke("local_media_unregister", { sessionId: prev.localSessionId }).catch(() => {});
    }
    playerTargetRef.current = next;
    setPlayerTarget(next);
  }, []);

  const showGlobalToast = useCallback((message: string) => {
    setGlobalToast(message);
    if (globalToastTimerRef.current !== null) {
      window.clearTimeout(globalToastTimerRef.current);
    }
    globalToastTimerRef.current = window.setTimeout(() => {
      setGlobalToast(null);
    }, 2800);
  }, []);

  useEffect(() => {
    return () => {
      if (globalToastTimerRef.current !== null) {
        window.clearTimeout(globalToastTimerRef.current);
      }
    };
  }, []);

  // Strict transparent-root rule: opaque #08090C while browsing, transparent ONLY when PlayerOverlay is open.
  useEffect(() => {
    playerTargetRef.current = playerTarget;
    const bg = playerTarget ? "transparent" : "#08090C";
    document.documentElement.style.backgroundColor = bg;
    document.body.style.backgroundColor = bg;
    if (!playerTarget && scrollContainerRef.current) {
      const savedTop = savedScrollTopRef.current;
      requestAnimationFrame(() => {
        if (scrollContainerRef.current) {
          scrollContainerRef.current.scrollTop = savedTop;
        }
      });
    }
  }, [playerTarget]);

  const refreshBootstrap = useCallback(async (forceRefresh = false) => {
    try {
      const data = await invoke<BootstrapPayload>("bootstrap_app", { forceRefresh });
      setBootstrap(data);
      setBootError(null);
    } catch (err) {
      setBootError(typeof err === "string" ? err : "Failed to initialize Nuvio");
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    invoke<string>("image_bridge_url")
      .then((url) => setImageBridgeBaseUrl(url))
      .catch(() => {})
      .finally(() => setImageBridgeReady(true));
    void refreshBootstrap();
  }, [refreshBootstrap]);

  // Capture pending/live `stremio://` deep links and route to Addons confirmation prompt
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    const handleDeepLinkUrl = (url: string) => {
      if (!active || !url.trim()) return;
      setPendingDeepLinkUrl(url.trim());
      setDetailRoute(null);
      setActiveTab("addons");
    };

    invoke<string[]>("deep_link_take_pending")
      .then((urls) => {
        if (active && Array.isArray(urls) && urls.length > 0) {
          handleDeepLinkUrl(urls[0]);
        }
      })
      .catch(() => {});

    listen<string>("nuvio://deep-link", (event) => {
      if (typeof event.payload === "string") {
        handleDeepLinkUrl(event.payload);
      }
    })
      .then((fn) => {
        if (!active) {
          fn();
          return;
        }
        unlisten = fn;
      })
      .catch(() => {});

    const clearDragOverlay = () => setDragOverlayActive(false);
    window.addEventListener("blur", clearDragOverlay);
    window.addEventListener("pointerup", clearDragOverlay);

    return () => {
      active = false;
      window.removeEventListener("blur", clearDragOverlay);
      window.removeEventListener("pointerup", clearDragOverlay);
      unlisten?.();
    };
  }, []);

  const activeProfileIndex = bootstrap?.active_profile.profile_index ?? null;

  // Track which browse tabs have been visited for the active profile so they stay mounted once opened.
  useEffect(() => {
    if (activeProfileIndex === null) return;
    setVisitedBrowseTabs((prev) => {
      const base =
        prev.profileIndex === activeProfileIndex
          ? prev
          : { profileIndex: activeProfileIndex, home: false, discover: false, library: false };
      if (detailRoute) return base;
      if (activeTab === "home" && !base.home) return { ...base, home: true };
      if (activeTab === "discover" && !base.discover) return { ...base, discover: true };
      if ((activeTab === "library" || activeTab === "calendar") && !base.library) {
        return { ...base, library: true };
      }
      return base;
    });
  }, [activeProfileIndex, activeTab, detailRoute]);

  // Clear saved per-tab scroll offsets on profile switch.
  useEffect(() => {
    if (activeProfileIndex === null) return;
    tabScrollPositionsRef.current = {};
  }, [activeProfileIndex]);

  // Preserve & restore per-tab scroll position (reset to top on DetailView).
  useLayoutEffect(() => {
    const el = scrollContainerRef.current;
    const nextKey = detailRoute
      ? `detail:${detailRoute.mediaType}:${detailRoute.id}`
      : `tab:${activeTab}`;
    currentRouteKeyRef.current = nextKey;
    if (!el) return;

    const targetTop = detailRoute ? 0 : (tabScrollPositionsRef.current[nextKey] ?? 0);
    restoringScrollRef.current = true;
    el.scrollTop = targetTop;
    setScrolled(targetTop > 24);
    const raf = requestAnimationFrame(() => {
      restoringScrollRef.current = false;
    });
    return () => {
      cancelAnimationFrame(raf);
      restoringScrollRef.current = false;
    };
  }, [activeProfileIndex, activeTab, detailRoute]);

  // Global keyboard shortcuts while browsing (ignored when PlayerOverlay is open)
  useEffect(() => {
    if (playerTarget) {
      setCommandPaletteOpen(false);
      return;
    }
    const onKeyDown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setScreensaverActive(false);
        setCommandPaletteOpen((prev) => !prev);
        return;
      }

      if (commandPaletteOpen) return;

      const el = event.target as HTMLElement | null;
      if (
        el &&
        (el.tagName === "INPUT" ||
          el.tagName === "TEXTAREA" ||
          el.tagName === "SELECT" ||
          el.isContentEditable)
      ) {
        return;
      }
      if (event.metaKey || event.ctrlKey || event.altKey) return;

      if (event.key === "/") {
        event.preventDefault();
        setDetailRoute(null);
        setActiveTab("search");
      } else if (
        event.key === "Escape" &&
        detailRoute &&
        !document.querySelector('[aria-modal="true"]')
      ) {
        event.preventDefault();
        setDetailRoute(null);
      } else if (event.key >= "1" && event.key <= String(TAB_ORDER.length)) {
        const nextTab = TAB_ORDER[Number(event.key) - 1];
        if (nextTab) {
          event.preventDefault();
          if (nextTab === "settings") {
            setSettingsInitialSection("playback");
          }
          setDetailRoute(null);
          setActiveTab(nextTab);
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [commandPaletteOpen, detailRoute, playerTarget]);

  // Ambient idle screensaver tracker: active ONLY on browse views when enabled
  const ambientEnabled =
    !playerTarget &&
    (bootstrap?.settings.ambient_screensaver_enabled ?? true) &&
    featuredItems.length > 0;

  useEffect(() => {
    if (!ambientEnabled) {
      setScreensaverActive(false);
      return;
    }

    let idleTimer: number | null = null;
    const armGuarded = () => {
      if (idleTimer !== null) {
        window.clearTimeout(idleTimer);
      }
      idleTimer = window.setTimeout(() => {
        // Don't activate ambient screensaver over an active trailer / video modal.
        if (
          document.querySelector('[aria-modal="true"]') ||
          document.querySelector('iframe[src*="youtube"]') ||
          document.querySelector("video")
        ) {
          armGuarded();
          return;
        }
        setCommandPaletteOpen(false);
        setScreensaverActive(true);
      }, AMBIENT_IDLE_TIMEOUT_MS);
    };

    armGuarded();
    const onGuardedActivity = () => {
      armGuarded();
    };
    window.addEventListener("keydown", onGuardedActivity, true);
    window.addEventListener("pointerdown", onGuardedActivity, true);
    window.addEventListener("pointermove", onGuardedActivity, true);
    window.addEventListener("wheel", onGuardedActivity, { capture: true, passive: true });

    const gamepadPoll = window.setInterval(() => {
      const pads = navigator.getGamepads?.() ?? [];
      for (const pad of pads) {
        if (!pad) continue;
        if (
          pad.buttons.some((b) => b.pressed) ||
          pad.axes.some((a) => Math.abs(a) > 0.5)
        ) {
          armGuarded();
          break;
        }
      }
    }, 1000);

    return () => {
      if (idleTimer !== null) {
        window.clearTimeout(idleTimer);
      }
      window.removeEventListener("keydown", onGuardedActivity, true);
      window.removeEventListener("pointerdown", onGuardedActivity, true);
      window.removeEventListener("pointermove", onGuardedActivity, true);
      window.removeEventListener("wheel", onGuardedActivity, true);
      window.clearInterval(gamepadPoll);
    };
  }, [ambientEnabled]);

  const handlePaletteAction = useCallback(
    async (action: CommandPaletteActionId) => {
      switch (action) {
        case "nav_home":
          setDetailRoute(null);
          setActiveTab("home");
          break;
        case "nav_discover":
          setDetailRoute(null);
          setActiveTab("discover");
          break;
        case "nav_calendar":
          setDetailRoute(null);
          setActiveTab("calendar");
          break;
        case "nav_search":
          setDetailRoute(null);
          setActiveTab("search");
          break;
        case "nav_library":
          setDetailRoute(null);
          setActiveTab("library");
          break;
        case "nav_downloads":
          setDetailRoute(null);
          setActiveTab("downloads");
          break;
        case "nav_addons":
          setDetailRoute(null);
          setActiveTab("addons");
          break;
        case "nav_settings":
          setDetailRoute(null);
          setSettingsInitialSection("playback");
          setActiveTab("settings");
          break;
        case "nav_diagnostics":
          setDetailRoute(null);
          setSettingsInitialSection("diagnostics");
          setActiveTab("settings");
          break;
        case "action_clear_cache":
          try {
            const reclaimed = await invoke<number>("engine_clear_cache");
            const mb = (reclaimed / (1024 * 1024)).toFixed(1);
            showGlobalToast(`Cleared ${mb} MB from torrent cache`);
          } catch (err) {
            showGlobalToast(
              typeof err === "string" ? err : "Failed to clear torrent cache"
            );
          }
          break;
      }
    },
    [showGlobalToast]
  );

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    getCurrentWindow()
      .onDragDropEvent(async (event) => {
        if (!active) return;
        const kind = event.payload.type;
        if (kind === "enter" || kind === "over") {
          setDragOverlayActive(true);
        } else if (kind === "leave") {
          setDragOverlayActive(false);
        } else if (kind === "drop") {
          setDragOverlayActive(false);
          const firstPath = event.payload.paths?.[0];
          if (!firstPath) return;
          try {
            const res = await invoke<LocalMediaPlayResult>("local_media_register_file", {
              path: firstPath,
            });
            if (!active) return;
            const subtitle =
              res.season_number != null && res.episode_number != null
                ? `S${res.season_number}E${res.episode_number} · Local File`
                : res.file_name;
            launchPlayerTarget({
              url: res.stream_url,
              title: res.parsed_title || res.file_name,
              subtitle,
              contentId: "",
              contentType: res.season_number != null ? "series" : "movie",
              videoId: "",
              localSessionId: res.session_id,
              poster: null,
              backdrop: null,
              seasonNumber: res.season_number,
              episodeNumber: res.episode_number,
              episodeTitle: null,
              resumePositionMs: 0,
            });
          } catch (err) {
            showGlobalToast(
              typeof err === "string" ? err : "Could not open dropped file"
            );
          }
        }
      })
      .then((fn) => {
        if (!active) fn();
        else unlisten = fn;
      })
      .catch(() => {});

    const clearDragOverlay = () => setDragOverlayActive(false);
    window.addEventListener("blur", clearDragOverlay);
    window.addEventListener("pointerup", clearDragOverlay);

    return () => {
      active = false;
      window.removeEventListener("blur", clearDragOverlay);
      window.removeEventListener("pointerup", clearDragOverlay);
      unlisten?.();
    };
  }, [launchPlayerTarget, showGlobalToast]);

  const handleProfileSwitch = async (profileIndex: number) => {
    try {
      const next = await invoke<BootstrapPayload>("profile_switch", { profileIndex });
      setBootstrap(next);
      setDetailRoute(null);
    } catch (err) {
      setBootError(typeof err === "string" ? err : "Failed to switch profile");
    }
  };

  const handleCreateProfile = async (name: string) => {
    try {
      const next = await invoke<BootstrapPayload>("profile_create", {
        name,
        usesPrimaryAddons: true,
      });
      setBootstrap(next);
    } catch (err) {
      setBootError(typeof err === "string" ? err : "Failed to create profile");
    }
  };

  const handleDeleteProfile = async (profileIndex: number) => {
    try {
      const next = await invoke<BootstrapPayload>("profile_delete", { profileIndex });
      setBootstrap(next);
      setDetailRoute(null);
      tabScrollPositionsRef.current = {};
    } catch (err) {
      const message = typeof err === "string" ? err : "Failed to delete profile";
      setBootError(message);
      throw err;
    }
  };

  const handleResumeProgress = async (entry: WatchProgressEntry) => {
    if (resumeInFlightRef.current) return;
    resumeInFlightRef.current = true;
    const resolvedIdentity = resolveEpisodeIdentity({
      contentId: entry.content_id,
      videoId: entry.video_id,
      seasonNumber: entry.season_number,
      episodeNumber: entry.episode_number,
    });
    const linkCacheKey = entry.progress_key;
    const episodeSubtitle =
      resolvedIdentity.season != null && resolvedIdentity.episode != null
        ? `S${resolvedIdentity.season}E${resolvedIdentity.episode}${
            entry.episode_title ? ` · ${entry.episode_title}` : ""
          }`
        : undefined;

    try {
      // Fast-path: reuse cached working HTTP/Debrid link (4h TTL), skipping ephemeral loopback
      // tokens (which 403 after addon restarts) and routing remote HTTP through the Range proxy.
      const cachedLink = await invoke<CachedStreamLink | null>("stream_link_cache_get", {
        cacheKey: linkCacheKey,
      }).catch(() => null);
      if (cachedLink && cachedLink.url && !isEphemeralLoopbackProxyUrl(cachedLink.url)) {
        const cachedHeaders =
          Object.keys(cachedLink.headers ?? {}).length > 0 ? cachedLink.headers : null;
        const prepared = await prepareHttpStreamForPlayback(
          cachedLink.url,
          cachedHeaders,
          null
        );
        launchPlayerTarget({
          url: prepared.url,
          headers: prepared.headers,
          linkCacheKey,
          title: entry.title,
          subtitle: episodeSubtitle,
          contentId: entry.content_id,
          contentType: entry.content_type,
          videoId: entry.video_id,
          imdbId: resolvedIdentity.imdbId,
          localSessionId: prepared.localSessionId,
          videoSizeBytes: prepared.videoSizeBytes,
          poster: entry.poster,
          backdrop: entry.backdrop,
          seasonNumber: resolvedIdentity.season,
          episodeNumber: resolvedIdentity.episode,
          episodeTitle: entry.episode_title,
          resumePositionMs: entry.position_ms,
          preferredStreamHint: {
            preferP2p: false,
            resolution: cachedLink.resolution ?? null,
          },
        });
        return;
      }

      const isEpisodic = ["series", "tv", "anime"].includes(entry.content_type.toLowerCase());
      const [groups, metaRes] = await Promise.all([
        invoke<AddonStreamGroup[]>("streams_fetch", {
          mediaType: entry.content_type,
          videoId: entry.video_id,
        }),
        isEpisodic
          ? invoke<{
              meta: {
                videos: {
                  id: string;
                  title: string;
                  season: number | null;
                  episode: number | null;
                  thumbnail: string | null;
                }[];
              };
            }>("meta_fetch", { mediaType: entry.content_type, id: entry.content_id }).catch(
              () => null
            )
          : Promise.resolve(null),
      ]);
      const p2pEnabled = bootstrap?.settings.p2p_enabled !== false;
      const isHttpStream = (s: StreamItem) => {
        const u = s.url?.trim().toLowerCase() ?? "";
        return u.startsWith("http://") || u.startsWith("https://");
      };
      const isP2pStream = (s: StreamItem) => {
        const u = s.url?.trim().toLowerCase() ?? "";
        return u.startsWith("magnet:") || u.startsWith("torrent://") || Boolean(s.infoHash?.trim());
      };
      const playableStreams = groups
        .flatMap((g) => g.streams)
        .filter((s) => isHttpStream(s) || (p2pEnabled && isP2pStream(s)))
        .sort((a, b) => (b.score?.score ?? 0) - (a.score?.score ?? 0));
      const matchedStream = playableStreams[0];
      const episodesQueue = metaRes?.meta.videos
        ? buildOrderedEpisodesQueue(metaRes.meta.videos, entry.backdrop ?? null)
        : undefined;

      if (matchedStream && isHttpStream(matchedStream)) {
        const firstHttpUrl = matchedStream.url!.trim();
        const headers = matchedStream.behaviorHints?.proxyHeaders?.request ?? null;

        if (!isEphemeralLoopbackProxyUrl(firstHttpUrl)) {
          void invoke("stream_link_cache_set", {
            entry: {
              cache_key: linkCacheKey,
              url: firstHttpUrl,
              headers: headers ?? {},
              resolution: matchedStream.score?.resolution ?? null,
            },
          }).catch(() => {});
        }

        const rawVideoSize =
          matchedStream.behaviorHints?.videoSize ?? matchedStream.score?.size_bytes ?? null;
        const prepared = await prepareHttpStreamForPlayback(
          firstHttpUrl,
          headers,
          rawVideoSize
        );

        launchPlayerTarget({
          url: prepared.url,
          headers: prepared.headers,
          linkCacheKey,
          fallbackStreams: playableStreams.slice(1, 6),
          title: entry.title,
          subtitle: episodeSubtitle,
          contentId: entry.content_id,
          contentType: entry.content_type,
          videoId: entry.video_id,
          imdbId: resolvedIdentity.imdbId,
          localSessionId: prepared.localSessionId,
          videoSizeBytes: prepared.videoSizeBytes,
          poster: entry.poster,
          backdrop: entry.backdrop,
          seasonNumber: resolvedIdentity.season,
          episodeNumber: resolvedIdentity.episode,
          episodeTitle: entry.episode_title,
          resumePositionMs: entry.position_ms,
          episodesQueue,
          preferredStreamHint: {
            preferP2p: false,
            resolution: matchedStream.score?.resolution ?? null,
            bingeGroup: matchedStream.behaviorHints?.bingeGroup ?? null,
          },
        });
        return;
      }

      if (matchedStream && p2pEnabled && isP2pStream(matchedStream)) {
        const magnetUri =
          matchedStream.url && matchedStream.url.toLowerCase().startsWith("magnet:")
            ? matchedStream.url
            : null;
        const p2p = await invoke<P2pStartResponse>("engine_start_p2p", {
          infoHash: matchedStream.infoHash,
          fileIdx: matchedStream.fileIdx,
          magnetUri,
          sources: matchedStream.sources ?? [],
          fileMustInclude:
            matchedStream.fileMustInclude ?? matchedStream.behaviorHints?.filename ?? null,
        });
        launchPlayerTarget({
          url: p2p.stream_url,
          headers: null,
          linkCacheKey,
          fallbackStreams: playableStreams.slice(1, 6),
          title: entry.title,
          subtitle: episodeSubtitle,
          contentId: entry.content_id,
          contentType: entry.content_type,
          videoId: entry.video_id,
          imdbId: resolvedIdentity.imdbId,
          p2pSessionId: p2p.session_id,
          poster: entry.poster,
          backdrop: entry.backdrop,
          seasonNumber: resolvedIdentity.season,
          episodeNumber: resolvedIdentity.episode,
          episodeTitle: entry.episode_title,
          resumePositionMs: entry.position_ms,
          episodesQueue,
          preferredStreamHint: {
            preferP2p: true,
            resolution: matchedStream.score?.resolution ?? null,
            bingeGroup: matchedStream.behaviorHints?.bingeGroup ?? null,
          },
        });
        return;
      }
      setDetailRoute({ mediaType: entry.content_type, id: entry.content_id });
    } catch {
      setDetailRoute({ mediaType: entry.content_type, id: entry.content_id });
    } finally {
      resumeInFlightRef.current = false;
    }
  };

  const handleLaunchTestPlayer = useCallback(() => {
    launchPlayerTarget({
      url: SAMPLE_HLS_URL,
      title: "Test Player",
      subtitle: "Direct URL / HLS Diagnostics",
      contentId: "",
      contentType: "movie",
      videoId: "",
      poster: null,
      backdrop: null,
      seasonNumber: null,
      episodeNumber: null,
      episodeTitle: null,
      resumePositionMs: 0,
      showTestBar: true,
    });
  }, [launchPlayerTarget]);

  const handleClosePlayer = useCallback(() => {
    setPlayerTarget(null);
    void refreshBootstrap();
  }, [refreshBootstrap]);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | null = null;
    void listen<import("./types/stremio").HandoffPayload>("nuvio://handoff-received", (ev) => {
      if (!active) return;
      const p = ev.payload;
      if (!p || !p.url) return;
      showGlobalToast(`Handoff received: ${p.title}`);
      launchPlayerTarget({
        url: p.url,
        headers: p.headers ?? null,
        title: p.title,
        subtitle: p.subtitle ?? undefined,
        contentId: p.contentId,
        contentType: p.contentType,
        videoId: p.videoId,
        imdbId: p.imdbId ?? null,
        poster: p.poster ?? null,
        backdrop: p.backdrop ?? null,
        seasonNumber: p.seasonNumber ?? null,
        episodeNumber: p.episodeNumber ?? null,
        episodeTitle: p.episodeTitle ?? null,
        resumePositionMs: p.positionMs ?? 0,
      });
    }).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlisten = fn;
      }
    });
    const clearDragOverlay = () => setDragOverlayActive(false);
    window.addEventListener("blur", clearDragOverlay);
    window.addEventListener("pointerup", clearDragOverlay);

    return () => {
      active = false;
      window.removeEventListener("blur", clearDragOverlay);
      window.removeEventListener("pointerup", clearDragOverlay);
      unlisten?.();
    };
  }, [launchPlayerTarget, showGlobalToast]);

  // Keep browse views mounted (hidden via `display: none`) during playback so scroll/detail state survives.
  return (
    <>
      {playerTarget && (
        <Suspense fallback={<div className="fixed inset-0 z-50 bg-[#08090C]" />}>
          <PlayerOverlay
            target={playerTarget}
            settings={bootstrap?.settings ?? DEFAULT_PLAYER_SETTINGS}
            profileIndex={bootstrap?.active_profile.profile_index ?? 1}
            traktConnected={bootstrap?.trakt_connected ?? false}
            onSettingsChanged={(next) =>
              setBootstrap((prev) => (prev ? { ...prev, settings: next } : prev))
            }
            onReplaceTarget={(next) => launchPlayerTarget(next)}
            onClose={handleClosePlayer}
          />
        </Suspense>
      )}

      <div
        className={
          playerTarget
            ? "hidden"
            : "relative flex h-screen w-screen flex-col overflow-hidden bg-[#08090C] text-[#F5F5F7]"
        }
      >
        <Titlebar
          activeTab={activeTab}
          inDetail={detailRoute !== null}
          scrolled={scrolled}
          profiles={bootstrap?.profiles ?? []}
          activeProfile={bootstrap?.active_profile ?? null}
          onSelectTab={(tab) => {
            if (tab === "settings") {
              setSettingsInitialSection("playback");
            }
            setDetailRoute(null);
            setActiveTab(tab);
          }}
          onBack={() => setDetailRoute(null)}
          onSwitchProfile={(idx) => void handleProfileSwitch(idx)}
          onCreateProfile={handleCreateProfile}
        />

        <main
          ref={scrollContainerRef}
          onScroll={(e) => {
            const top = e.currentTarget.scrollTop;
            if (!restoringScrollRef.current) {
              tabScrollPositionsRef.current[currentRouteKeyRef.current] = top;
            }
            setScrolled(top > 24);
          }}
          className="flex-1 overflow-y-auto"
        >
          {bootError && (
            <div className="mx-10 mt-14 flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-red-500/30 bg-red-950/30 px-5 py-3 text-xs text-red-200">
              <span>{bootError}</span>
              <button
                type="button"
                onClick={() => {
                  setLoading(true);
                  void refreshBootstrap(true);
                }}
                className="rounded-full bg-red-500/20 px-3.5 py-1 font-semibold text-red-100 hover:bg-red-500/30"
              >
                Retry
              </button>
            </div>
          )}

          {loading || !imageBridgeReady ? (
          <div className="space-y-8">
            <div className="h-[56vh] min-h-[440px] w-full animate-pulse bg-white/[0.03]" />
            <div className="flex gap-5 px-10">
              {Array.from({ length: 6 }).map((_, i) => (
                <div
                  key={i}
                  className="aspect-[2/3] w-[168px] shrink-0 animate-pulse rounded-2xl bg-white/[0.05]"
                />
              ))}
            </div>
          </div>
        ) : !bootstrap ? (
          <div className="mx-10 mt-20 max-w-xl rounded-2xl border border-red-500/30 bg-red-950/20 p-6 text-sm text-white/85">
            <p className="font-semibold text-red-200">Unable to load Nuvio</p>
            <p className="mt-1 text-xs text-white/55">
              {bootError ?? "Bootstrap returned no data."}
            </p>
            <button
              type="button"
              onClick={() => {
                setLoading(true);
                void refreshBootstrap(true);
              }}
              className="apple-pill-cta mt-4 rounded-full px-5 py-2 text-xs font-semibold"
            >
              Retry
            </button>
          </div>
        ) : (
          <>
            {detailRoute && (
              <DetailView
                mediaType={detailRoute.mediaType}
                contentId={detailRoute.id}
                libraryItems={bootstrap.library_items}
                continueWatching={bootstrap.continue_watching}
                watchedKeys={bootstrap.watched_keys ?? []}
                settings={bootstrap.settings}
                p2pEnabled={bootstrap.settings.p2p_enabled}
                blurUnwatchedEpisodes={bootstrap.settings.blur_unwatched_episodes}
                onBack={() => setDetailRoute(null)}
                onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
                onLibraryChanged={() => void refreshBootstrap()}
                onProgressChanged={() => void refreshBootstrap()}
                onPlayTarget={(target) => launchPlayerTarget(target)}
              />
            )}

            {(activeTab === "home" ||
              (visitedBrowseTabs.profileIndex === bootstrap.active_profile.profile_index &&
                visitedBrowseTabs.home)) && (
              <div className={!detailRoute && activeTab === "home" ? "" : "hidden"}>
                <HomeView
                  key={`home-p${bootstrap.active_profile.profile_index}`}
                  addons={bootstrap.addons}
                  continueWatching={bootstrap.continue_watching}
                  libraryItems={bootstrap.library_items}
                  watchedKeys={bootstrap.watched_keys ?? []}
                  settings={bootstrap.settings}
                  onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
                  onResumeProgress={(entry) => void handleResumeProgress(entry)}
                  onLibraryChanged={() => void refreshBootstrap()}
                  onProgressChanged={() => void refreshBootstrap()}
                  onSettingsChanged={(next) =>
                    setBootstrap((prev) => (prev ? { ...prev, settings: next } : prev))
                  }
                  onRetry={() => void refreshBootstrap(true)}
                  onOpenAddons={() => {
                    setDetailRoute(null);
                    setActiveTab("addons");
                  }}
                  onOpenWatched={() => {
                    setDetailRoute(null);
                    setLibraryInitialFilter("watched");
                    setLibraryFilterNonce((n) => n + 1);
                    setActiveTab("library");
                  }}
                  onFeaturedItemsChange={setFeaturedItems}
                />
              </div>
            )}

            {(activeTab === "discover" ||
              (visitedBrowseTabs.profileIndex === bootstrap.active_profile.profile_index &&
                visitedBrowseTabs.discover)) && (
              <div className={!detailRoute && activeTab === "discover" ? "" : "hidden"}>
                <DiscoverView
                  key={`discover-p${bootstrap.active_profile.profile_index}`}
                  addons={bootstrap.addons}
                  profileIndex={bootstrap.active_profile.profile_index}
                  settings={bootstrap.settings}
                  onSettingsChanged={(next) =>
                    setBootstrap((prev) => (prev ? { ...prev, settings: next } : prev))
                  }
                  onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
                  onOpenAddons={() => {
                    setDetailRoute(null);
                    setActiveTab("addons");
                  }}
                />
              </div>
            )}

            {(activeTab === "library" ||
              activeTab === "calendar" ||
              (visitedBrowseTabs.profileIndex === bootstrap.active_profile.profile_index &&
                visitedBrowseTabs.library)) && (
              <div
                className={
                  !detailRoute && (activeTab === "library" || activeTab === "calendar")
                    ? ""
                    : "hidden"
                }
              >
                <LibraryView
                  key={`library-p${bootstrap.active_profile.profile_index}`}
                  items={bootstrap.library_items}
                  watchedKeys={bootstrap.watched_keys ?? []}
                  continueWatching={bootstrap.continue_watching}
                  initialSubTab={activeTab === "calendar" ? "calendar" : "watchlist"}
                  initialFilter={libraryInitialFilter}
                  filterNonce={libraryFilterNonce}
                  onSubTabChange={(sub) =>
                    setActiveTab(sub === "calendar" ? "calendar" : "library")
                  }
                  onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
                  onLibraryChanged={() => void refreshBootstrap()}
                  onPlayTarget={(target) => launchPlayerTarget(target)}
                />
              </div>
            )}

            {!detailRoute && activeTab === "search" && (
              <SearchView
                onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
              />
            )}

            {!detailRoute && activeTab === "downloads" && (
              <DownloadsView
                continueWatching={bootstrap.continue_watching}
                onPlayTarget={(target) => launchPlayerTarget(target)}
              />
            )}

            {!detailRoute && activeTab === "addons" && (
              <AddonsView
                addons={bootstrap.addons}
                usesPrimaryAddons={bootstrap.active_profile.uses_primary_addons}
                settings={bootstrap.settings}
                pendingDeepLinkUrl={pendingDeepLinkUrl}
                onClearPendingDeepLink={() => setPendingDeepLinkUrl(null)}
                onAddonsChanged={() => void refreshBootstrap()}
                onSettingsChanged={(next) =>
                  setBootstrap((prev) => (prev ? { ...prev, settings: next } : prev))
                }
              />
            )}

            {!detailRoute && activeTab === "settings" && (
              <Suspense
                fallback={
                  <div className="mx-auto max-w-5xl px-10 pt-20">
                    <div className="h-64 animate-pulse rounded-2xl bg-white/[0.04]" />
                  </div>
                }
              >
                <SettingsView
                  initialSettings={bootstrap.settings}
                  initialSection={settingsInitialSection}
                  profiles={bootstrap.profiles}
                  activeProfile={bootstrap.active_profile}
                  onSettingsChanged={(next) =>
                    setBootstrap((prev) => (prev ? { ...prev, settings: next } : prev))
                  }
                  onTraktChanged={() => void refreshBootstrap()}
                  onSwitchProfile={(idx) => void handleProfileSwitch(idx)}
                  onCreateProfile={handleCreateProfile}
                  onDeleteProfile={handleDeleteProfile}
                  onBackupImported={(next) => setBootstrap(next)}
                  onLaunchTestPlayer={handleLaunchTestPlayer}
                />
              </Suspense>
            )}
          </>
        )}
      </main>

      <CommandPalette
        open={commandPaletteOpen}
        onClose={() => setCommandPaletteOpen(false)}
        onAction={handlePaletteAction}
        onOpenDetail={(mediaType, id) => {
          setDetailRoute({ mediaType, id });
        }}
      />

        <AmbientScreensaver
          active={screensaverActive}
          items={featuredItems}
          onDismiss={() => setScreensaverActive(false)}
        />
      </div>

      {dragOverlayActive && (
        <div className="pointer-events-none fixed inset-0 z-[70] flex items-center justify-center bg-black/75 backdrop-blur-md">
          <div className="apple-glass rounded-3xl border border-[#0A84FF]/60 px-10 py-8 text-center shadow-2xl">
            <p className="text-lg font-semibold text-white">Drop Media File to Play</p>
            <p className="mt-1 text-xs text-white/65">
              Supports .mkv, .mp4, .webm, .mov, .m4v, .ts, .avi via embedded libmpv
            </p>
          </div>
        </div>
      )}

      {globalToast && (
        <div className="apple-glass pointer-events-none fixed bottom-6 left-1/2 z-[70] -translate-x-1/2 rounded-full px-4 py-1.5 text-xs font-medium text-white shadow-xl">
          {globalToast}
        </div>
      )}
    </>
  );
}

export default App;
