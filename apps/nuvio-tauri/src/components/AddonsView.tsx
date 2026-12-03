import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AddonWithManifest } from "../types/stremio";

interface AddonsViewProps {
  addons: AddonWithManifest[];
  usesPrimaryAddons: boolean;
  onAddonsChanged: () => void;
}

export function AddonsView({
  addons,
  usesPrimaryAddons,
  onAddonsChanged,
}: AddonsViewProps) {
  const [urlInput, setUrlInput] = useState("");
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleInstall = async (e: React.FormEvent) => {
    e.preventDefault();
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
    await invoke("addon_toggle", { url: manifestUrl, enabled: !currentEnabled });
    onAddonsChanged();
  };

  const handleRemove = async (manifestUrl: string) => {
    await invoke("addon_remove", { url: manifestUrl });
    onAddonsChanged();
  };

  return (
    <div className="space-y-6 pb-12">
      <div>
        <h1 className="text-2xl font-bold text-white">Addons</h1>
        <p className="mt-1 text-xs text-neutral-400">
          Install any Stremio-compatible addon via <span className="font-mono">https://</span> or{" "}
          <span className="font-mono">stremio://</span> manifest URL.
        </p>
      </div>

      {usesPrimaryAddons && (
        <div className="rounded-xl border border-amber-500/30 bg-amber-950/30 px-4 py-3 text-xs text-amber-200">
          This profile inherits its addon list from Profile 1. Switch to Profile 1 to edit inherited addons.
        </div>
      )}

      <form onSubmit={(e) => void handleInstall(e)} className="flex flex-wrap gap-3">
        <input
          type="text"
          value={urlInput}
          onChange={(e) => setUrlInput(e.target.value)}
          placeholder="https://v3-cinemeta.strem.io/manifest.json or stremio://..."
          className="min-w-[280px] flex-1 rounded-xl border border-white/15 bg-white/[0.04] px-4 py-2.5 text-sm text-white placeholder-neutral-500 outline-none focus:border-sky-400"
        />
        <button
          type="submit"
          disabled={installing || !urlInput.trim()}
          className="rounded-xl bg-sky-500 px-5 py-2.5 text-sm font-semibold text-neutral-950 transition hover:bg-sky-400 disabled:opacity-50"
        >
          {installing ? "Installing..." : "Install Addon"}
        </button>
      </form>

      {error && (
        <p className="rounded-lg border border-red-500/40 bg-red-950/40 px-4 py-2 text-xs text-red-200">
          {error}
        </p>
      )}

      <div className="space-y-3">
        {addons.map(({ addon, manifest, error: manifestError }) => {
          const resources = manifest?.resources ?? [];
          return (
            <div
              key={addon.manifest_url}
              className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-white/10 bg-white/[0.03] p-4"
            >
              <div className="flex min-w-0 flex-1 items-center gap-4">
                {manifest?.logo ? (
                  <img
                    src={manifest.logo}
                    alt={manifest.name}
                    className="h-12 w-12 shrink-0 rounded-lg border border-white/10 bg-black/40 object-contain p-1"
                  />
                ) : (
                  <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-lg border border-white/10 bg-white/5 text-xs font-bold text-neutral-400">
                    ADDON
                  </div>
                )}
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <h3 className="truncate text-sm font-semibold text-white">
                      {manifest?.name ?? addon.manifest_url}
                    </h3>
                    {manifest?.version && (
                      <span className="rounded bg-white/10 px-1.5 py-0.5 text-[10px] text-neutral-300">
                        v{manifest.version}
                      </span>
                    )}
                  </div>
                  <p className="mt-0.5 truncate font-mono text-[11px] text-neutral-500">
                    {addon.manifest_url}
                  </p>
                  {manifest?.description && (
                    <p className="mt-1 line-clamp-1 text-xs text-neutral-400">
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
                          className="rounded-md border border-sky-500/30 bg-sky-500/10 px-2 py-0.5 text-[10px] font-medium uppercase tracking-wider text-sky-300"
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
                  onClick={() => void handleToggle(addon.manifest_url, addon.enabled)}
                  className={`rounded-lg px-3 py-1.5 text-xs font-medium transition ${
                    addon.enabled
                      ? "bg-emerald-500/20 text-emerald-300 hover:bg-emerald-500/30"
                      : "border border-white/15 bg-white/5 text-neutral-400 hover:bg-white/10"
                  }`}
                >
                  {addon.enabled ? "Enabled" : "Disabled"}
                </button>
                <button
                  type="button"
                  onClick={() => void handleRemove(addon.manifest_url)}
                  className="rounded-lg border border-red-500/30 bg-red-500/10 px-3 py-1.5 text-xs font-medium text-red-300 hover:bg-red-500/20"
                >
                  Remove
                </button>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
