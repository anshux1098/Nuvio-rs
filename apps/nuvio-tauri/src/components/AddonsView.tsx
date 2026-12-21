import { useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AddonWithManifest, PlayerSettings } from "../types/stremio";

interface AddonsViewProps {
  addons: AddonWithManifest[];
  usesPrimaryAddons: boolean;
  settings: PlayerSettings;
  pendingDeepLinkUrl?: string | null;
  onClearPendingDeepLink?: () => void;
  onAddonsChanged: () => void;
  onSettingsChanged: (next: PlayerSettings) => void;
}

interface HomeCatalogRowItem {
  key: string;
  addonName: string;
  mediaType: string;
  title: string;
}

interface StarterAddonDef {
  id: string;
  name: string;
  category: string;
  description: string;
  manifestUrl: string;
}

const STARTER_PUBLIC_ADDONS: StarterAddonDef[] = [
  {
    id: "cinemeta",
    name: "Cinemeta",
    category: "Metadata",
    description: "Official movie & series catalogs, artwork, and episode guides.",
    manifestUrl: "https://v3-cinemeta.strem.io/manifest.json",
  },
  {
    id: "opensubtitles-v3",
    name: "OpenSubtitles v3",
    category: "Subtitles",
    description: "Community-curated subtitle tracks across dozens of languages.",
    manifestUrl: "https://opensubtitles-v3.strem.io/manifest.json",
  },
  {
    id: "public-domain",
    name: "Public Domain Movies",
    category: "Free Streams",
    description: "Legal catalog and direct streams for 500+ public domain classics.",
    manifestUrl: "https://caching.stremio.net/publicdomainmovies.now.sh/manifest.json",
  },
  {
    id: "watchhub",
    name: "WatchHub",
    category: "Where to Watch",
    description: "Links to official streaming, rental, and subscription platforms.",
    manifestUrl: "https://watchhub.strem.io/manifest.json",
  },
];

export function AddonsView({
  addons,
  usesPrimaryAddons,
  settings,
  pendingDeepLinkUrl = null,
  onClearPendingDeepLink,
  onAddonsChanged,
  onSettingsChanged,
}: AddonsViewProps) {
  const [urlInput, setUrlInput] = useState("");
  const [installing, setInstalling] = useState(false);
  const [installingStarterUrl, setInstallingStarterUrl] = useState<string | null>(null);
  const [copiedUrl, setCopiedUrl] = useState<string | null>(null);
  const [reordering, setReordering] = useState(false);
  const [savingCatalogs, setSavingCatalogs] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const installedUrlsLower = useMemo(
    () => new Set(addons.map((a) => a.addon.manifest_url.trim().toLowerCase())),
    [addons]
  );

  const handleInstallStarter = async (manifestUrl: string) => {
    if (usesPrimaryAddons) return;
    setInstallingStarterUrl(manifestUrl);
    setError(null);
    try {
      await invoke("addon_install", { url: manifestUrl });
      onAddonsChanged();
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to install starter addon");
    } finally {
      setInstallingStarterUrl(null);
    }
  };

  const handleCopyUrl = async (manifestUrl: string) => {
    try {
      await navigator.clipboard.writeText(manifestUrl);
      setCopiedUrl(manifestUrl);
      window.setTimeout(() => {
        setCopiedUrl((prev) => (prev === manifestUrl ? null : prev));
      }, 1800);
    } catch {
      setError("Could not copy URL to clipboard");
    }
  };

  const homeCatalogs = useMemo<HomeCatalogRowItem[]>(() => {
    const items: HomeCatalogRowItem[] = [];
    for (const entry of addons) {
      if (!entry.addon.enabled || !entry.manifest) continue;
      if (Array.isArray(entry.home_catalogs)) {
        for (const cat of entry.home_catalogs) {
          if (!cat.isHomeCatalog) continue;
          items.push({
            key: `${entry.manifest.id}:${cat.mediaType}:${cat.catalogId}`,
            addonName: entry.manifest.name,
            mediaType: cat.mediaType,
            title: cat.name && cat.name.trim() ? cat.name : cat.catalogId,
          });
        }
      }
    }
    const order = settings.custom_home_catalog_order ?? [];
    if (order.length > 0) {
      const rank = new Map(order.map((k, idx) => [k, idx]));
      items.sort((a, b) => {
        const ra = rank.get(a.key);
        const rb = rank.get(b.key);
        if (ra !== undefined && rb !== undefined) return ra - rb;
        if (ra !== undefined) return -1;
        if (rb !== undefined) return 1;
        return 0;
      });
    }
    return items;
  }, [addons, settings.custom_home_catalog_order]);

  const handleInstall = async (e: React.FormEvent) => {
    e.preventDefault();
    if (usesPrimaryAddons) return;
    const raw = urlInput.trim();
    if (!raw) return;
    setInstalling(true);
    setError(null);
    try {
      await invoke("addon_install", { url: raw });
      setUrlInput("");
      onAddonsChanged();
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to install addon");
    } finally {
      setInstalling(false);
    }
  };

  const handleToggle = async (manifestUrl: string, currentEnabled: boolean) => {
    if (usesPrimaryAddons) return;
    setError(null);
    try {
      await invoke("addon_toggle", { url: manifestUrl, enabled: !currentEnabled });
      onAddonsChanged();
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to toggle addon");
    }
  };

  const [confirmRemoveUrl, setConfirmRemoveUrl] = useState<string | null>(null);

  const handleRemove = async (manifestUrl: string) => {
    if (usesPrimaryAddons) return;
    setError(null);
    setConfirmRemoveUrl(null);
    try {
      await invoke("addon_remove", { url: manifestUrl });
      onAddonsChanged();
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to remove addon");
    }
  };

  const handleMoveAddon = async (index: number, direction: -1 | 1) => {
    const targetIndex = index + direction;
    if (targetIndex < 0 || targetIndex >= addons.length || usesPrimaryAddons) return;
    setReordering(true);
    setError(null);
    try {
      const urls = addons.map((a) => a.addon.manifest_url);
      const [moved] = urls.splice(index, 1);
      urls.splice(targetIndex, 0, moved);
      await invoke("addon_reorder", { orderedUrls: urls });
      onAddonsChanged();
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to reorder addons");
    } finally {
      setReordering(false);
    }
  };

  const saveCatalogSettings = async (next: PlayerSettings) => {
    setSavingCatalogs(true);
    setError(null);
    try {
      const saved = await invoke<PlayerSettings>("settings_save", { settings: next });
      onSettingsChanged(saved);
    } catch (err) {
      setError(typeof err === "string" ? err : "Failed to save Home catalog preferences");
    } finally {
      setSavingCatalogs(false);
    }
  };

  const handleToggleCatalogVisible = async (catalogKey: string) => {
    const current = new Set(settings.hidden_home_catalogs ?? []);
    if (current.has(catalogKey)) {
      current.delete(catalogKey);
    } else {
      current.add(catalogKey);
    }
    await saveCatalogSettings({
      ...settings,
      hidden_home_catalogs: Array.from(current),
    });
  };

  const handleMoveCatalog = async (index: number, direction: -1 | 1) => {
    const targetIndex = index + direction;
    if (targetIndex < 0 || targetIndex >= homeCatalogs.length) return;
    const keys = homeCatalogs.map((c) => c.key);
    const [moved] = keys.splice(index, 1);
    keys.splice(targetIndex, 0, moved);
    await saveCatalogSettings({
      ...settings,
      custom_home_catalog_order: keys,
    });
  };

  return (
    <div className="mx-auto max-w-4xl space-y-8 px-10 pt-16 pb-16">
      <div>
        <h1 className="text-3xl font-bold tracking-tight text-white">Addons</h1>
        <p className="mt-1 text-xs text-white/55">
          Install any Stremio-compatible addon via <span className="font-mono">https://</span> or{" "}
          <span className="font-mono">stremio://</span> manifest URL.
        </p>
      </div>

      {usesPrimaryAddons && (
        <div className="rounded-2xl border border-amber-400/25 bg-amber-950/25 px-5 py-3.5 text-xs text-amber-200">
          This profile inherits its addon list from Profile 1. Switch to Profile 1 to edit inherited addons.
        </div>
      )}

      {pendingDeepLinkUrl && (
        <div className="apple-glass flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-[#0A84FF]/40 px-5 py-4">
          <div className="min-w-0 flex-1">
            <p className="text-xs font-semibold text-white">
              Install Addon from stremio:// Link?
            </p>
            <p className="mt-0.5 truncate font-mono text-[11px] text-[#8CC8FF]">
              {pendingDeepLinkUrl}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-2">
            <button
              type="button"
              disabled={installing || usesPrimaryAddons}
              onClick={async () => {
                if (usesPrimaryAddons) return;
                setInstalling(true);
                setError(null);
                try {
                  await invoke("addon_install", { url: pendingDeepLinkUrl });
                  onClearPendingDeepLink?.();
                  onAddonsChanged();
                } catch (err) {
                  setError(typeof err === "string" ? err : "Failed to install deep-link addon");
                } finally {
                  setInstalling(false);
                }
              }}
              className="apple-pill-cta rounded-full px-4 py-1.5 text-xs font-semibold disabled:opacity-50"
            >
              {installing ? "Installing..." : "Confirm Install"}
            </button>
            <button
              type="button"
              onClick={() => onClearPendingDeepLink?.()}
              className="rounded-full bg-white/[0.08] px-3.5 py-1.5 text-xs text-white/70 hover:bg-white/[0.16] hover:text-white"
            >
              Dismiss
            </button>
          </div>
        </div>
      )}

      <form onSubmit={(e) => void handleInstall(e)} className="flex flex-wrap gap-3">
        <input
          type="text"
          value={urlInput}
          disabled={usesPrimaryAddons}
          onChange={(e) => setUrlInput(e.target.value)}
          placeholder="https://v3-cinemeta.strem.io/manifest.json or stremio://..."
          className="min-w-[280px] flex-1 rounded-full border border-white/[0.12] bg-white/[0.06] px-5 py-2.5 text-sm text-white placeholder-white/40 outline-none transition focus:border-[#0A84FF] focus:bg-white/[0.09] disabled:opacity-50"
        />
        <button
          type="submit"
          disabled={usesPrimaryAddons || installing || !urlInput.trim()}
          className="apple-pill-cta rounded-full px-5 py-2.5 text-sm font-semibold disabled:opacity-50"
        >
          {installing ? "Installing..." : "Install Addon"}
        </button>
      </form>

      {error && (
        <p className="rounded-2xl border border-red-500/30 bg-red-950/25 px-5 py-3 text-xs text-red-200">
          {error}
        </p>
      )}

      {/* Starter Public Addons Shelf */}
      <section className="space-y-3">
        <div className="flex flex-wrap items-baseline justify-between gap-2">
          <div>
            <h2 className="text-lg font-semibold text-white">Starter Public Addons</h2>
            <p className="text-xs text-white/50">
              Official metadata, subtitles, public domain cinema, and legal platform directories.
            </p>
          </div>
        </div>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          {STARTER_PUBLIC_ADDONS.map((starter) => {
            const isInstalled = installedUrlsLower.has(starter.manifestUrl.toLowerCase());
            const isBusy = installingStarterUrl === starter.manifestUrl;
            return (
              <div
                key={starter.id}
                className="flex items-start justify-between gap-3 rounded-2xl bg-white/[0.04] p-4 ring-1 ring-white/[0.08]"
              >
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <p className="truncate text-sm font-semibold text-white">{starter.name}</p>
                    <span className="shrink-0 rounded-full bg-white/[0.08] px-2 py-0.5 text-[10px] font-medium text-white/70">
                      {starter.category}
                    </span>
                  </div>
                  <p className="mt-1 text-xs text-white/55">{starter.description}</p>
                </div>
                <button
                  type="button"
                  disabled={usesPrimaryAddons || isInstalled || isBusy}
                  onClick={() => void handleInstallStarter(starter.manifestUrl)}
                  className={`shrink-0 rounded-full px-3.5 py-1.5 text-xs font-semibold transition ${
                    isInstalled
                      ? "bg-emerald-500/20 text-emerald-300"
                      : "apple-pill-cta disabled:opacity-50"
                  }`}
                >
                  {isInstalled ? "Installed ✓" : isBusy ? "Adding..." : "Install"}
                </button>
              </div>
            );
          })}
        </div>
      </section>

      <div className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
        {addons.map(({ addon, manifest, error: manifestError }, index) => {
          const resources = manifest?.resources ?? [];
          return (
            <div
              key={addon.manifest_url}
              className="flex flex-wrap items-center justify-between gap-4 px-5 py-4"
            >
              <div className="flex min-w-0 flex-1 items-center gap-4">
                <div className="flex shrink-0 flex-col items-center gap-1">
                  <button
                    type="button"
                    disabled={reordering || usesPrimaryAddons || index === 0}
                    onClick={() => void handleMoveAddon(index, -1)}
                    title="Move addon up (higher priority)"
                    aria-label="Move addon up"
                    className="rounded-md bg-white/[0.07] px-2 py-0.5 text-[10px] text-white/75 transition hover:bg-white/[0.16] disabled:opacity-30"
                  >
                    ↑
                  </button>
                  <span className="font-mono text-[10px] text-white/40">#{index + 1}</span>
                  <button
                    type="button"
                    disabled={reordering || usesPrimaryAddons || index === addons.length - 1}
                    onClick={() => void handleMoveAddon(index, 1)}
                    title="Move addon down (lower priority)"
                    aria-label="Move addon down"
                    className="rounded-md bg-white/[0.07] px-2 py-0.5 text-[10px] text-white/75 transition hover:bg-white/[0.16] disabled:opacity-30"
                  >
                    ↓
                  </button>
                </div>
                {manifest?.logo ? (
                  <img
                    src={manifest.logo}
                    alt={manifest.name}
                    loading="lazy"
                    decoding="async"
                    className="h-12 w-12 shrink-0 rounded-xl bg-black/40 object-contain p-1.5 ring-1 ring-white/10"
                  />
                ) : (
                  <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl bg-white/[0.07] text-[10px] font-bold text-white/50">
                    ADDON
                  </div>
                )}
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h3 className="truncate text-sm font-semibold text-white">
                      {manifest?.name ?? addon.manifest_url}
                    </h3>
                    {manifest?.version && (
                      <span className="rounded-full bg-white/10 px-2 py-0.5 text-[10px] text-white/70">
                        v{manifest.version}
                      </span>
                    )}
                    <span
                      className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-medium ${
                        manifestError
                          ? "bg-amber-500/20 text-amber-200"
                          : "bg-emerald-500/15 text-emerald-300"
                      }`}
                    >
                      <span
                        className={`h-1.5 w-1.5 rounded-full ${
                          manifestError ? "bg-amber-400" : "bg-emerald-400"
                        }`}
                      />
                      {manifestError ? "Issue" : "OK"}
                    </span>
                  </div>
                  <div className="mt-0.5 flex flex-wrap items-center gap-2">
                    <p className="max-w-md truncate font-mono text-[11px] text-white/45">
                      {addon.manifest_url}
                    </p>
                    <button
                      type="button"
                      onClick={() => void handleCopyUrl(addon.manifest_url)}
                      className="text-[10px] font-medium text-white/45 transition hover:text-white"
                    >
                      {copiedUrl === addon.manifest_url ? "Copied!" : "Copy"}
                    </button>
                    {!usesPrimaryAddons && (
                      <button
                        type="button"
                        onClick={() => {
                          setUrlInput(addon.manifest_url);
                          window.scrollTo({ top: 0, behavior: "smooth" });
                        }}
                        className="text-[10px] font-medium text-white/45 transition hover:text-white"
                      >
                        Edit
                      </button>
                    )}
                  </div>
                  {manifest?.description && (
                    <p className="mt-1 line-clamp-1 text-xs text-white/60">
                      {manifest.description}
                    </p>
                  )}
                  {manifestError && (
                    <p className="mt-1 text-xs text-amber-300">Manifest error: {manifestError}</p>
                  )}
                  {resources.length > 0 && (
                    <div className="mt-2 flex flex-wrap gap-1.5">
                      {resources.map((res) => (
                        <span
                          key={res.name}
                          className="rounded-full bg-white/[0.08] px-2.5 py-0.5 text-[10px] font-medium uppercase tracking-wider text-white/75"
                        >
                          {res.name}
                        </span>
                      ))}
                    </div>
                  )}
                </div>
              </div>

              <div className="flex shrink-0 items-center gap-2">
                <button
                  type="button"
                  disabled={usesPrimaryAddons}
                  onClick={() => void handleToggle(addon.manifest_url, addon.enabled)}
                  className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition disabled:opacity-40 ${
                    addon.enabled
                      ? "bg-emerald-500/20 text-emerald-300 hover:bg-emerald-500/30"
                      : "bg-white/[0.08] text-white/55 hover:bg-white/[0.14] hover:text-white"
                  }`}
                >
                  {addon.enabled ? "Enabled" : "Disabled"}
                </button>
                {confirmRemoveUrl === addon.manifest_url ? (
                  <div className="flex items-center gap-1.5">
                    <button
                      type="button"
                      disabled={usesPrimaryAddons}
                      onClick={() => void handleRemove(addon.manifest_url)}
                      className="rounded-full bg-red-500 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-red-400 disabled:opacity-40"
                    >
                      Confirm
                    </button>
                    <button
                      type="button"
                      onClick={() => setConfirmRemoveUrl(null)}
                      className="rounded-full bg-white/[0.08] px-3 py-1.5 text-xs font-medium text-white/75 transition hover:bg-white/[0.16] hover:text-white"
                    >
                      Cancel
                    </button>
                  </div>
                ) : (
                  <button
                    type="button"
                    disabled={usesPrimaryAddons}
                    onClick={() => setConfirmRemoveUrl(addon.manifest_url)}
                    className="rounded-full bg-red-500/10 px-3.5 py-1.5 text-xs font-medium text-red-300 transition hover:bg-red-500/20 disabled:opacity-40"
                  >
                    Remove
                  </button>
                )}
              </div>
            </div>
          );
        })}
      </div>

      {/* Home Catalog Visibility & Shelf Order */}
      {homeCatalogs.length > 0 && (
        <section className="space-y-3">
          <div>
            <h2 className="text-lg font-semibold text-white">Home Catalogs</h2>
            <p className="text-xs text-white/50">
              Show or hide Home shelves and customize row order for this profile.
            </p>
          </div>
          <div className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
            {homeCatalogs.map((cat, index) => {
              const hidden = (settings.hidden_home_catalogs ?? []).includes(cat.key);
              return (
                <div
                  key={cat.key}
                  className="flex items-center justify-between gap-4 px-5 py-3.5"
                >
                  <div className="flex min-w-0 items-center gap-3">
                    <div className="flex shrink-0 items-center gap-1">
                      <button
                        type="button"
                        disabled={savingCatalogs || index === 0}
                        onClick={() => void handleMoveCatalog(index, -1)}
                        aria-label="Move catalog row up"
                        className="rounded-md bg-white/[0.07] px-2 py-0.5 text-[10px] text-white/75 hover:bg-white/[0.16] disabled:opacity-30"
                      >
                        ↑
                      </button>
                      <button
                        type="button"
                        disabled={savingCatalogs || index === homeCatalogs.length - 1}
                        onClick={() => void handleMoveCatalog(index, 1)}
                        aria-label="Move catalog row down"
                        className="rounded-md bg-white/[0.07] px-2 py-0.5 text-[10px] text-white/75 hover:bg-white/[0.16] disabled:opacity-30"
                      >
                        ↓
                      </button>
                    </div>
                    <div className="min-w-0">
                      <p
                        className={`truncate text-xs font-semibold ${
                          hidden ? "text-white/40 line-through" : "text-white"
                        }`}
                      >
                        {cat.title}
                      </p>
                      <p className="truncate text-[11px] text-white/45">
                        {cat.addonName} · {cat.mediaType}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    disabled={savingCatalogs}
                    onClick={() => void handleToggleCatalogVisible(cat.key)}
                    className={`shrink-0 rounded-full px-3.5 py-1 text-xs font-medium transition ${
                      hidden
                        ? "bg-white/[0.08] text-white/55 hover:bg-white/[0.14] hover:text-white"
                        : "bg-white text-[#08090C] font-semibold hover:bg-white/90"
                    }`}
                  >
                    {hidden ? "Hidden" : "Visible"}
                  </button>
                </div>
              );
            })}
          </div>
        </section>
      )}
    </div>
  );
}
