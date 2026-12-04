import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { AddonsView } from "./components/AddonsView";
import { DetailView } from "./components/DetailView";
import { HomeView } from "./components/HomeView";
import { LibraryView } from "./components/LibraryView";
import { SearchView } from "./components/SearchView";
import { Titlebar, type NavTab } from "./components/Titlebar";
import { DEFAULT_SUBTITLE_STYLE } from "./types/player";
import type {
  BootstrapPayload,
  PlayerLaunchTarget,
  PlayerSettings,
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
};

interface DetailRoute {
  mediaType: string;
  id: string;
}

const SAMPLE_HLS_URL = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";
const TAB_ORDER: NavTab[] = ["home", "search", "library", "addons", "settings"];

export function App() {
  const [bootstrap, setBootstrap] = useState<BootstrapPayload | null>(null);
  const [loading, setLoading] = useState(true);
  const [bootError, setBootError] = useState<string | null>(null);

  const [activeTab, setActiveTab] = useState<NavTab>("home");
  const [detailRoute, setDetailRoute] = useState<DetailRoute | null>(null);
  const [playerTarget, setPlayerTarget] = useState<PlayerLaunchTarget | null>(null);
  const [pendingDeepLinkUrl, setPendingDeepLinkUrl] = useState<string | null>(null);
  const [scrolled, setScrolled] = useState(false);

  const scrollContainerRef = useRef<HTMLElement | null>(null);

  // Strict transparent-root rule: opaque #08090C while browsing, transparent ONLY when PlayerOverlay is open.
  useEffect(() => {
    const bg = playerTarget ? "transparent" : "#08090C";
    document.documentElement.style.backgroundColor = bg;
    document.body.style.backgroundColor = bg;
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

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  // Reset scroll state on route/tab switch
  useEffect(() => {
    const el = scrollContainerRef.current;
    if (el) {
      el.scrollTop = 0;
      setScrolled(false);
    }
  }, [activeTab, detailRoute]);

  // Global keyboard shortcuts while browsing (ignored inside inputs or when PlayerOverlay is open)
  useEffect(() => {
    if (playerTarget) return;
    const onKeyDown = (event: KeyboardEvent) => {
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
      } else if (event.key === "Escape" && detailRoute) {
        event.preventDefault();
        setDetailRoute(null);
      } else if (event.key >= "1" && event.key <= "5") {
        const nextTab = TAB_ORDER[Number(event.key) - 1];
        if (nextTab) {
          event.preventDefault();
          setDetailRoute(null);
          setActiveTab(nextTab);
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [detailRoute, playerTarget]);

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

  const handleResumeProgress = async (entry: WatchProgressEntry) => {
    try {
      const [groups, metaRes] = await Promise.all([
        invoke<{ streams: { url: string | null; score?: { resolution?: string | null } }[] }[]>(
          "streams_fetch",
          {
            mediaType: entry.content_type,
            videoId: entry.video_id,
          }
        ),
        entry.content_type.toLowerCase() === "series"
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
      const matchedStream = groups
        .flatMap((g) => g.streams)
        .find((s) => {
          const u = s.url?.trim() ?? "";
          return u.startsWith("http://") || u.startsWith("https://");
        });
      const firstHttpUrl = matchedStream?.url?.trim();

      if (firstHttpUrl) {
        const episodesQueue = metaRes?.meta.videos
          ? [...metaRes.meta.videos]
              .sort((a, b) => {
                const sa = a.season ?? 0;
                const sb = b.season ?? 0;
                if (sa !== sb) {
                  if (sa === 0) return 1;
                  if (sb === 0) return -1;
                  return sa - sb;
                }
                return (a.episode ?? 0) - (b.episode ?? 0);
              })
              .map((v) => ({
                videoId: v.id,
                title: v.title,
                seasonNumber: v.season,
                episodeNumber: v.episode,
                backdrop: v.thumbnail,
              }))
          : undefined;

        setPlayerTarget({
          url: firstHttpUrl,
          title: entry.title,
          subtitle:
            entry.season_number != null && entry.episode_number != null
              ? `S${entry.season_number}E${entry.episode_number}${
                  entry.episode_title ? ` · ${entry.episode_title}` : ""
                }`
              : undefined,
          contentId: entry.content_id,
          contentType: entry.content_type,
          videoId: entry.video_id,
          imdbId: entry.content_id.startsWith("tt") ? entry.content_id : null,
          poster: entry.poster,
          backdrop: entry.backdrop,
          seasonNumber: entry.season_number,
          episodeNumber: entry.episode_number,
          episodeTitle: entry.episode_title,
          resumePositionMs: entry.position_ms,
          episodesQueue,
          preferredStreamHint: {
            preferP2p: false,
            resolution: matchedStream?.score?.resolution ?? null,
          },
        });
        return;
      }
    } catch {
      // Fallback to Detail screen
    }

    setDetailRoute({ mediaType: entry.content_type, id: entry.content_id });
  };

  const handleLaunchTestPlayer = useCallback(() => {
    setPlayerTarget({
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
  }, []);

  const handleClosePlayer = useCallback(() => {
    setPlayerTarget(null);
    void refreshBootstrap();
  }, [refreshBootstrap]);

  // Transparent native libmpv mode: hide titlebar & browse views completely.
  if (playerTarget) {
    return (
      <Suspense fallback={null}>
        <PlayerOverlay
          target={playerTarget}
          settings={bootstrap?.settings ?? DEFAULT_PLAYER_SETTINGS}
          traktConnected={bootstrap?.trakt_connected ?? false}
          onReplaceTarget={(next) => setPlayerTarget(next)}
          onClose={handleClosePlayer}
        />
      </Suspense>
    );
  }

  return (
    <div className="relative flex h-screen w-screen flex-col overflow-hidden bg-[#08090C] text-[#F5F5F7]">
      <Titlebar
        activeTab={activeTab}
        inDetail={detailRoute !== null}
        scrolled={scrolled}
        profiles={bootstrap?.profiles ?? []}
        activeProfile={bootstrap?.active_profile ?? null}
        onSelectTab={(tab) => {
          setDetailRoute(null);
          setActiveTab(tab);
        }}
        onBack={() => setDetailRoute(null)}
        onSwitchProfile={(idx) => void handleProfileSwitch(idx)}
        onCreateProfile={handleCreateProfile}
      />

      <main
        ref={scrollContainerRef}
        onScroll={(e) => setScrolled(e.currentTarget.scrollTop > 24)}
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

        {loading ? (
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
        ) : detailRoute ? (
          <DetailView
            mediaType={detailRoute.mediaType}
            contentId={detailRoute.id}
            libraryItems={bootstrap.library_items}
            continueWatching={bootstrap.continue_watching}
            watchedKeys={bootstrap.watched_keys ?? []}
            p2pEnabled={bootstrap.settings.p2p_enabled}
            onBack={() => setDetailRoute(null)}
            onLibraryChanged={() => void refreshBootstrap()}
            onProgressChanged={() => void refreshBootstrap()}
            onPlayTarget={(target) => setPlayerTarget(target)}
          />
        ) : activeTab === "home" ? (
          <HomeView
            addons={bootstrap.addons}
            continueWatching={bootstrap.continue_watching}
            libraryItems={bootstrap.library_items}
            settings={bootstrap.settings}
            onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
            onResumeProgress={(entry) => void handleResumeProgress(entry)}
            onLibraryChanged={() => void refreshBootstrap()}
            onProgressChanged={() => void refreshBootstrap()}
            onRetry={() => void refreshBootstrap(true)}
            onOpenAddons={() => {
              setDetailRoute(null);
              setActiveTab("addons");
            }}
          />
        ) : activeTab === "search" ? (
          <SearchView
            onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
          />
        ) : activeTab === "library" ? (
          <LibraryView
            items={bootstrap.library_items}
            onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
            onLibraryChanged={() => void refreshBootstrap()}
          />
        ) : activeTab === "addons" ? (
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
        ) : (
          <Suspense
            fallback={
              <div className="mx-auto max-w-5xl px-10 pt-20">
                <div className="h-64 animate-pulse rounded-2xl bg-white/[0.04]" />
              </div>
            }
          >
            <SettingsView
              initialSettings={bootstrap.settings}
              profiles={bootstrap.profiles}
              activeProfile={bootstrap.active_profile}
              onSettingsChanged={(next) =>
                setBootstrap((prev) => (prev ? { ...prev, settings: next } : prev))
              }
              onTraktChanged={() => void refreshBootstrap()}
              onSwitchProfile={(idx) => void handleProfileSwitch(idx)}
              onCreateProfile={handleCreateProfile}
              onBackupImported={(next) => setBootstrap(next)}
              onLaunchTestPlayer={handleLaunchTestPlayer}
            />
          </Suspense>
        )}
      </main>
    </div>
  );
}

export default App;
