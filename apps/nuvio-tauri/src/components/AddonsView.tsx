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

      <form onSubmit={(e) => void handleInstall(e)} className="flex flex-wrap gap-3">
        <input
          type="text"
          value={urlInput}
          onChange={(e) => setUrlInput(e.target.value)}
          placeholder="https://v3-cinemeta.strem.io/manifest.json or stremio://..."
          className="min-w-[280px] flex-1 rounded-full border border-white/[0.12] bg-white/[0.06] px-5 py-2.5 text-sm text-white placeholder-white/40 outline-none transition focus:border-[#0A84FF] focus:bg-white/[0.09]"
        />
        <button
          type="submit"
          disabled={installing || !urlInput.trim()}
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

      <div className="overflow-hidden rounded-2xl bg-white/[0.04] ring-1 ring-white/[0.08] divide-y divide-white/[0.06]">
        {addons.map(({ addon, manifest, error: manifestError }) => {
          const resources = manifest?.resources ?? [];
          return (
            <div
              key={addon.manifest_url}
              className="flex flex-wrap items-center justify-between gap-4 px-5 py-4"
            >
              <div className="flex min-w-0 flex-1 items-center gap-4">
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
                  </div>
                  <p className="mt-0.5 truncate font-mono text-[11px] text-white/45">
                    {addon.manifest_url}
                  </p>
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
                  onClick={() => void handleToggle(addon.manifest_url, addon.enabled)}
                  className={`rounded-full px-3.5 py-1.5 text-xs font-medium transition ${
                    addon.enabled
                      ? "bg-emerald-500/20 text-emerald-300 hover:bg-emerald-500/30"
                      : "bg-white/[0.08] text-white/55 hover:bg-white/[0.14] hover:text-white"
                  }`}
                >
                  {addon.enabled ? "Enabled" : "Disabled"}
                </button>
                <button
                  type="button"
                  onClick={() => void handleRemove(addon.manifest_url)}
                  className="rounded-full bg-red-500/10 px-3.5 py-1.5 text-xs font-medium text-red-300 transition hover:bg-red-500/20"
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
