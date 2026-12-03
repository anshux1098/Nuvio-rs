import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AddonsView } from "./components/AddonsView";
import { DetailView } from "./components/DetailView";
import { HomeView } from "./components/HomeView";
import { LibraryView } from "./components/LibraryView";
import { PlayerOverlay } from "./components/PlayerOverlay";
import { SearchView } from "./components/SearchView";
import { SettingsView } from "./components/SettingsView";
import { DEFAULT_SUBTITLE_STYLE } from "./types/player";
import type {
  BootstrapPayload,
  PlayerLaunchTarget,
  PlayerSettings,
  WatchProgressEntry,
} from "./types/stremio";

type NavTab = "home" | "search" | "library" | "addons" | "settings";

const DEFAULT_PLAYER_SETTINGS: PlayerSettings = {
  default_aspect_mode: "fit",
  preferred_audio_lang: null,
  preferred_subtitle_lang: null,
  subtitle_style: DEFAULT_SUBTITLE_STYLE,
  skip_intro_enabled: true,
  auto_skip_types: [],
  p2p_enabled: true,
};

interface DetailRoute {
  mediaType: string;
  id: string;
}

const SAMPLE_HLS_URL = "https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8";

export function App() {
  const [bootstrap, setBootstrap] = useState<BootstrapPayload | null>(null);
  const [loading, setLoading] = useState(true);
  const [bootError, setBootError] = useState<string | null>(null);

  const [activeTab, setActiveTab] = useState<NavTab>("home");
  const [detailRoute, setDetailRoute] = useState<DetailRoute | null>(null);
  const [playerTarget, setPlayerTarget] = useState<PlayerLaunchTarget | null>(null);

  const [creatingProfile, setCreatingProfile] = useState(false);
  const [newProfileName, setNewProfileName] = useState("");

  // Window background rule: opaque #0B0D12 while browsing, transparent ONLY when PlayerOverlay is open.
  useEffect(() => {
    const bg = playerTarget ? "transparent" : "#0B0D12";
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

  const handleProfileSwitch = async (profileIndex: number) => {
    try {
      const next = await invoke<BootstrapPayload>("profile_switch", { profileIndex });
      setBootstrap(next);
      setDetailRoute(null);
    } catch (err) {
      setBootError(typeof err === "string" ? err : "Failed to switch profile");
    }
  };

  const handleCreateProfile = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newProfileName.trim();
    if (!trimmed) return;
    try {
      const next = await invoke<BootstrapPayload>("profile_create", {
        name: trimmed,
        usesPrimaryAddons: true,
      });
      setBootstrap(next);
      setNewProfileName("");
      setCreatingProfile(false);
    } catch (err) {
      setBootError(typeof err === "string" ? err : "Failed to create profile");
    }
  };

  const handleResumeProgress = async (entry: WatchProgressEntry) => {
    // Open Detail screen so user can pick a stream, or resolve stream directly if HTTP stream is available
    try {
      const groups = await invoke<{ streams: { url: string | null }[] }[]>("streams_fetch", {
        mediaType: entry.content_type,
        videoId: entry.video_id,
      });
      const firstHttpUrl = groups
        .flatMap((g) => g.streams)
        .map((s) => s.url?.trim() ?? "")
        .find((u) => u.startsWith("http://") || u.startsWith("https://"));

      if (firstHttpUrl) {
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
          seasonNumber: entry.season_number,
          episodeNumber: entry.episode_number,
          episodeTitle: entry.episode_title,
          resumePositionMs: entry.position_ms,
        });
        return;
      }
    } catch {
      // Fallback to Detail screen
    }

    setDetailRoute({ mediaType: entry.content_type, id: entry.content_id });
  };

  const handleClosePlayer = useCallback(() => {
    setPlayerTarget(null);
    void refreshBootstrap();
  }, [refreshBootstrap]);

  if (playerTarget) {
    return (
      <PlayerOverlay
        target={playerTarget}
        settings={bootstrap?.settings ?? DEFAULT_PLAYER_SETTINGS}
        traktConnected={bootstrap?.trakt_connected ?? false}
        onClose={handleClosePlayer}
      />
    );
  }

  const navItems: { id: NavTab; label: string }[] = [
    { id: "home", label: "Home" },
    { id: "search", label: "Search" },
    { id: "library", label: "Library" },
    { id: "addons", label: "Addons" },
    { id: "settings", label: "Settings" },
  ];

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-[#0B0D12] text-neutral-100">
      {/* Sidebar Rail */}
      <aside className="flex w-56 shrink-0 flex-col justify-between border-r border-white/10 bg-[#0F1219] p-4">
        <div className="space-y-6">
          <div className="px-2 pt-1">
            <p className="text-lg font-bold tracking-tight text-white">nuvio</p>
            <p className="text-[11px] text-neutral-500">Rust + Tauri v2</p>
          </div>

          <nav className="space-y-1">
            {navItems.map((item) => {
              const active = !detailRoute && activeTab === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => {
                    setDetailRoute(null);
                    setActiveTab(item.id);
                  }}
                  className={`flex w-full items-center rounded-xl px-3 py-2.5 text-sm font-medium transition ${
                    active
                      ? "bg-sky-500/15 text-sky-300"
                      : "text-neutral-400 hover:bg-white/5 hover:text-neutral-100"
                  }`}
                >
                  {item.label}
                </button>
              );
            })}
          </nav>
        </div>

        {/* Profile Switcher & Test Player */}
        <div className="space-y-3 border-t border-white/10 pt-4">
          {bootstrap && (
            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <span className="text-[11px] font-semibold uppercase tracking-wider text-neutral-500">
                  Profile
                </span>
                {bootstrap.profiles.length < 6 && (
                  <button
                    type="button"
                    onClick={() => setCreatingProfile((v) => !v)}
                    className="text-[11px] text-sky-400 hover:text-sky-300"
                  >
                    {creatingProfile ? "Cancel" : "+ New"}
                  </button>
                )}
              </div>

              <select
                value={bootstrap.active_profile.profile_index}
                onChange={(e) => void handleProfileSwitch(Number(e.target.value))}
                aria-label="Active profile"
                className="w-full rounded-lg border border-white/10 bg-[#0B0D12] px-2.5 py-1.5 text-xs text-neutral-200 outline-none focus:border-sky-400"
              >
                {bootstrap.profiles.map((p) => (
                  <option key={p.profile_index} value={p.profile_index}>
                    {p.name}
                  </option>
                ))}
              </select>

              {creatingProfile && (
                <form onSubmit={(e) => void handleCreateProfile(e)} className="flex gap-1.5">
                  <input
                    type="text"
                    value={newProfileName}
                    onChange={(e) => setNewProfileName(e.target.value)}
                    placeholder="Profile name"
                    className="min-w-0 flex-1 rounded border border-white/15 bg-[#0B0D12] px-2 py-1 text-xs text-white outline-none"
                  />
                  <button
                    type="submit"
                    className="rounded bg-sky-500 px-2 py-1 text-xs font-semibold text-neutral-950"
                  >
                    Add
                  </button>
                </form>
              )}
            </div>
          )}

          <button
            type="button"
            onClick={() =>
              setPlayerTarget({
                url: SAMPLE_HLS_URL,
                title: "Test Player",
                subtitle: "Direct URL / HLS Spike",
                contentId: "",
                contentType: "movie",
                videoId: "",
                poster: null,
                seasonNumber: null,
                episodeNumber: null,
                episodeTitle: null,
                resumePositionMs: 0,
                showTestBar: true,
              })
            }
            className="w-full rounded-xl border border-white/10 bg-white/[0.04] px-3 py-2 text-xs font-medium text-neutral-300 transition hover:border-sky-400/50 hover:text-white"
          >
            Test Player
          </button>
        </div>
      </aside>

      {/* Main Content */}
      <main className="flex-1 overflow-y-auto px-8 pt-6">
        {bootError && (
          <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-red-500/40 bg-red-950/40 px-4 py-3 text-xs text-red-200">
            <span>{bootError}</span>
            <button
              type="button"
              onClick={() => {
                setLoading(true);
                void refreshBootstrap(true);
              }}
              className="rounded-lg border border-red-400/40 bg-red-500/20 px-3 py-1 font-semibold text-red-100 hover:bg-red-500/30"
            >
              Retry
            </button>
          </div>
        )}

        {loading ? (
          <div className="space-y-6">
            <div className="h-64 animate-pulse rounded-2xl bg-white/[0.04]" />
            <div className="flex gap-4">
              {Array.from({ length: 6 }).map((_, i) => (
                <div
                  key={i}
                  className="aspect-[2/3] w-40 animate-pulse rounded-xl bg-white/[0.04]"
                />
              ))}
            </div>
          </div>
        ) : !bootstrap ? (
          <div className="rounded-2xl border border-red-500/30 bg-red-950/20 p-6 text-sm text-neutral-200">
            <p className="font-semibold text-red-200">Unable to load Nuvio</p>
            <p className="mt-1 text-xs text-neutral-400">
              {bootError ?? "Bootstrap returned no data."}
            </p>
            <button
              type="button"
              onClick={() => {
                setLoading(true);
                void refreshBootstrap(true);
              }}
              className="mt-4 rounded-lg bg-sky-500 px-4 py-2 text-xs font-semibold text-neutral-950 hover:bg-sky-400"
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
            p2pEnabled={bootstrap.settings.p2p_enabled}
            onBack={() => setDetailRoute(null)}
            onLibraryChanged={() => void refreshBootstrap()}
            onPlayTarget={(target) => setPlayerTarget(target)}
          />
        ) : activeTab === "home" ? (
          <HomeView
            addons={bootstrap.addons}
            continueWatching={bootstrap.continue_watching}
            onOpenDetail={(mediaType, id) => setDetailRoute({ mediaType, id })}
            onResumeProgress={(entry) => void handleResumeProgress(entry)}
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
            onAddonsChanged={() => void refreshBootstrap()}
          />
        ) : (
          <SettingsView
            initialSettings={bootstrap.settings}
            onSettingsChanged={(next) =>
              setBootstrap((prev) => (prev ? { ...prev, settings: next } : prev))
            }
            onTraktChanged={() => void refreshBootstrap()}
          />
        )}
      </main>
    </div>
  );
}

export default App;
