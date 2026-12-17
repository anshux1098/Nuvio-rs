import { useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { ProfileRecord } from "../types/stremio";

export type NavTab =
  | "home"
  | "discover"
  | "calendar"
  | "search"
  | "library"
  | "downloads"
  | "addons"
  | "settings";

interface TitlebarProps {
  activeTab: NavTab;
  inDetail: boolean;
  scrolled: boolean;
  profiles: ProfileRecord[];
  activeProfile: ProfileRecord | null;
  onSelectTab: (tab: NavTab) => void;
  onBack: () => void;
  onSwitchProfile: (profileIndex: number) => void;
  onCreateProfile: (name: string) => Promise<void>;
}

const NAV_ITEMS: { id: NavTab; label: string }[] = [
  { id: "home", label: "Home" },
  { id: "discover", label: "Discover" },
  { id: "calendar", label: "Calendar" },
  { id: "search", label: "Search" },
  { id: "library", label: "Library" },
  { id: "downloads", label: "Downloads" },
  { id: "addons", label: "Addons" },
  { id: "settings", label: "Settings" },
];

export function Titlebar({
  activeTab,
  inDetail,
  scrolled,
  profiles,
  activeProfile,
  onSelectTab,
  onBack,
  onSwitchProfile,
  onCreateProfile,
}: TitlebarProps) {
  const [isMaximized, setIsMaximized] = useState(false);
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  const [creatingProfile, setCreatingProfile] = useState(false);
  const [newProfileName, setNewProfileName] = useState("");
  const menuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let mounted = true;
    const syncMax = async () => {
      try {
        const maximized = await getCurrentWindow().isMaximized();
        if (mounted) setIsMaximized(maximized);
      } catch {
        // Ignore outside Tauri
      }
    };
    void syncMax();
    const onResize = () => void syncMax();
    window.addEventListener("resize", onResize);
    return () => {
      mounted = false;
      window.removeEventListener("resize", onResize);
    };
  }, []);

  useEffect(() => {
    if (!profileMenuOpen) return;
    const onDocClick = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setProfileMenuOpen(false);
        setCreatingProfile(false);
      }
    };
    window.addEventListener("mousedown", onDocClick);
    return () => window.removeEventListener("mousedown", onDocClick);
  }, [profileMenuOpen]);

  const handleMinimize = async () => {
    try {
      await getCurrentWindow().minimize();
    } catch {
      // Ignore outside Tauri
    }
  };

  const handleToggleMaximize = async () => {
    try {
      const win = getCurrentWindow();
      await win.toggleMaximize();
      setIsMaximized(await win.isMaximized());
    } catch {
      // Ignore outside Tauri
    }
  };

  const handleClose = async () => {
    try {
      await getCurrentWindow().close();
    } catch {
      // Ignore outside Tauri
    }
  };

  const handleAddProfileSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    const trimmed = newProfileName.trim();
    if (!trimmed) return;
    await onCreateProfile(trimmed);
    setNewProfileName("");
    setCreatingProfile(false);
    setProfileMenuOpen(false);
  };

  return (
    <header
      data-tauri-drag-region
      className={`fixed inset-x-0 top-0 z-40 flex h-[38px] items-center justify-between pl-4 pr-0 transition-all duration-300 ${
        scrolled
          ? "border-b border-white/[0.1] bg-[#12141A]/75 backdrop-blur-2xl"
          : "border-b border-transparent bg-gradient-to-b from-black/55 to-transparent"
      }`}
    >
      {/* Left: Brand or Back pill */}
      <div className="flex min-w-[140px] items-center gap-2" data-tauri-drag-region>
        {inDetail ? (
          <button
            type="button"
            onClick={onBack}
            className="apple-glass flex items-center gap-1.5 rounded-full px-3 py-1 text-xs font-medium text-white transition hover:bg-white/[0.16]"
          >
            <span aria-hidden="true">←</span>
            <span>Back</span>
          </button>
        ) : (
          <button
            type="button"
            onClick={() => onSelectTab("home")}
            className="flex items-center gap-2 text-[15px] font-semibold tracking-tight text-white/95 transition hover:text-white"
          >
            <img
              src="/nuvio-logo.png"
              alt=""
              className="h-5 w-5 rounded-md object-cover shadow-sm"
            />
            <span>nuvio</span>
          </button>
        )}
      </div>

      {/* Center: Floating Liquid Glass Pill Navbar */}
      <nav
        aria-label="Primary navigation"
        className="apple-glass flex items-center gap-0.5 rounded-full p-0.5"
      >
        {NAV_ITEMS.map((item) => {
          const active = !inDetail && activeTab === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => onSelectTab(item.id)}
              className={`rounded-full px-3.5 py-1 text-xs font-medium transition-all duration-200 ${
                active
                  ? "bg-white text-[#08090C] shadow-sm"
                  : "text-white/70 hover:bg-white/[0.08] hover:text-white"
              }`}
            >
              {item.label}
            </button>
          );
        })}
      </nav>

      {/* Right: Profile Switcher Pill + Native Windows 11 Caption Buttons */}
      <div className="flex h-full items-center gap-1.5" data-tauri-drag-region>
        {activeProfile && (
          <div className="relative mr-1" ref={menuRef}>
            <button
              type="button"
              onClick={() => setProfileMenuOpen((v) => !v)}
              className="flex items-center gap-2 rounded-full border border-white/[0.12] bg-white/[0.08] py-0.5 pl-1 pr-2.5 text-xs font-medium text-white/90 backdrop-blur-xl transition hover:bg-white/[0.15]"
              aria-label="Switch profile"
            >
              <span
                className="flex h-5 w-5 items-center justify-center rounded-full text-[10px] font-bold text-white"
                style={{ backgroundColor: activeProfile.avatar_color_hex || "#0A84FF" }}
              >
                {activeProfile.name.slice(0, 1).toUpperCase()}
              </span>
              <span className="max-w-[84px] truncate">{activeProfile.name}</span>
            </button>

            {profileMenuOpen && (
              <div className="apple-glass absolute right-0 mt-2 w-56 rounded-2xl p-2 shadow-2xl">
                <p className="px-2.5 py-1 text-[10px] font-semibold uppercase tracking-wider text-white/45">
                  Profiles
                </p>
                <div className="space-y-0.5">
                  {profiles.map((p) => {
                    const isCurrent = p.profile_index === activeProfile.profile_index;
                    return (
                      <button
                        key={p.profile_index}
                        type="button"
                        onClick={() => {
                          onSwitchProfile(p.profile_index);
                          setProfileMenuOpen(false);
                        }}
                        className={`flex w-full items-center justify-between rounded-xl px-2.5 py-1.5 text-left text-xs transition ${
                          isCurrent
                            ? "bg-white/15 font-semibold text-white"
                            : "text-white/75 hover:bg-white/[0.08] hover:text-white"
                        }`}
                      >
                        <span className="flex items-center gap-2 truncate">
                          <span
                            className="h-2.5 w-2.5 shrink-0 rounded-full"
                            style={{ backgroundColor: p.avatar_color_hex || "#0A84FF" }}
                          />
                          <span className="truncate">{p.name}</span>
                        </span>
                        {isCurrent && <span className="text-[10px] text-[#0A84FF]">Active</span>}
                      </button>
                    );
                  })}
                </div>

                {profiles.length < 6 && (
                  <div className="mt-2 border-t border-white/10 pt-2">
                    {creatingProfile ? (
                      <form onSubmit={(e) => void handleAddProfileSubmit(e)} className="flex gap-1.5">
                        <input
                          type="text"
                          value={newProfileName}
                          onChange={(e) => setNewProfileName(e.target.value)}
                          placeholder="Name"
                          autoFocus
                          className="min-w-0 flex-1 rounded-lg border border-white/15 bg-black/40 px-2 py-1 text-xs text-white outline-none focus:border-[#0A84FF]"
                        />
                        <button
                          type="submit"
                          className="rounded-lg bg-white px-2.5 py-1 text-xs font-semibold text-[#08090C]"
                        >
                          Add
                        </button>
                      </form>
                    ) : (
                      <button
                        type="button"
                        onClick={() => setCreatingProfile(true)}
                        className="w-full rounded-xl px-2.5 py-1.5 text-left text-xs font-medium text-[#0A84FF] transition hover:bg-white/[0.06]"
                      >
                        + New Profile
                      </button>
                    )}
                  </div>
                )}
              </div>
            )}
          </div>
        )}

        {/* Windows 11 Caption Controls (46px hit targets) */}
        <div className="flex h-full items-stretch">
          <button
            type="button"
            onClick={() => void handleMinimize()}
            aria-label="Minimize"
            className="flex w-[46px] items-center justify-center text-white/75 transition hover:bg-white/[0.09] hover:text-white"
          >
            <svg width="10" height="1" viewBox="0 0 10 1" fill="currentColor">
              <rect width="10" height="1" />
            </svg>
          </button>
          <button
            type="button"
            onClick={() => void handleToggleMaximize()}
            aria-label={isMaximized ? "Restore" : "Maximize"}
            className="flex w-[46px] items-center justify-center text-white/75 transition hover:bg-white/[0.09] hover:text-white"
          >
            {isMaximized ? (
              <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1">
                <rect x="0.5" y="2.5" width="7" height="7" />
                <path d="M2.5 2.5V0.5H9.5V7.5H7.5" />
              </svg>
            ) : (
              <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1">
                <rect x="0.5" y="0.5" width="9" height="9" />
              </svg>
            )}
          </button>
          <button
            type="button"
            onClick={() => void handleClose()}
            aria-label="Close"
            className="flex w-[46px] items-center justify-center text-white/75 transition hover:bg-[#C42B1C] hover:text-white"
          >
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1.2">
              <path d="M1 1L9 9M9 1L1 9" />
            </svg>
          </button>
        </div>
      </div>
    </header>
  );
}
