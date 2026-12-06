# nuvio-rs

<p align="center">
  <strong>Fast, clean-room Rust + Tauri v2 Desktop Media Center</strong><br/>
  Embedded <code>libmpv</code> video player · Transparent Liquid Glass HUD · Stremio Addons · Offline Downloads · Watch Party · Windows x64 &amp; ARM64
</p>

<p align="center">
  <a href="#-download--install">Download &amp; Install</a> ·
  <a href="#-quick-start">Quick Start</a> ·
  <a href="#-features">Features</a> ·
  <a href="#-keyboard-shortcuts">Shortcuts</a> ·
  <a href="#-trakt--profiles">Trakt &amp; Profiles</a> ·
  <a href="#-build-from-source">Build from Source</a> ·
  <a href="#-architecture">Architecture</a>
</p>

---

## 📦 Download & Install

Grab the latest Windows release from [**GitHub Releases (`v3.0.0`)**](https://github.com/anshux1098/Nuvio-rs/releases/latest):

| Architecture | Installer (Recommended) | Portable (No Install) | Checksums |
| --- | --- | --- | --- |
| **Windows x64** (`x86_64`) | `Nuvio_3.0.0_x64-setup.exe` | `Nuvio_3.0.0_x64-portable.zip` | `SHA256SUMS.txt` |
| **Windows ARM64** (Snapdragon X / `aarch64`) | `Nuvio_3.0.0_arm64-setup.exe` | `Nuvio_3.0.0_arm64-portable.zip` | `SHA256SUMS.txt` |

### Choosing Installer vs. Portable

- **NSIS Installer (`*-setup.exe`)**: Installs Nuvio Desktop, registers the `stremio://` deep-link handler automatically, and creates Start Menu shortcuts.
- **Portable Archive (`*-portable.zip`)**: Extract anywhere and launch `Nuvio.exe` directly (`libmpv-2.dll` and `libmpv-wrapper.dll` are already bundled alongside `Nuvio.exe`).

Verify your download hash against `SHA256SUMS.txt` in PowerShell:

```powershell
Get-FileHash .\Nuvio_3.0.0_x64-setup.exe -Algorithm SHA256
```

> **Note on Check for Updates**: You can check for newer releases in **Settings → Diagnostics → Check for Updates**, which detects your CPU architecture (`x64` vs. `ARM64`) and links directly to matching installers and portable `.zip` builds (or performs one-click in-app updates when signed `latest.json` artifacts are enabled).

---

## 🚀 Quick Start

1. **Launch Nuvio**: On first startup, **Profile 1** automatically bootstraps **Cinemeta** so Home, Discover, Calendar, Search, and Metadata details work immediately.
2. **Add Stream Addons**:
   - Open the **Addons** tab (`7`) and paste any Stremio addon `manifest.json` `https://` URL, **or**
   - Click any `stremio://` install link on the web (if installed via NSIS) — Nuvio focuses automatically and opens an installation confirmation banner.
3. **Browse & Discover**:
   - Use **Home** (`1`) for your Hero carousel, Continue Watching, and custom-ordered shelves.
   - Use **Discover** (`2`) to browse addon catalogs filtered by media type, catalog, and genres/years with persistent filters and **Load More** pagination.
   - Use **Calendar** (`3`) to track upcoming and recently aired episodes across series in your Library and Continue Watching.
   - Press `Ctrl+K` anytime to open the **Command Palette** for instant local library/catalog search and quick navigation.
4. **Watch, Save Offline, or Watch Together**:
   - Open any title to view metadata, cast, episodes, trailers, **More Like This** recommendations, and auto-scored streams.
   - Click any Direct/Cached HTTP or P2P stream to start native `libmpv` playback, click **Save ↓** to download for offline viewing in the **Downloads** (`6`) tab, or click **External ↗** to launch VLC / mpv / MPC-HC.
   - Drop local `.mkv`/`.mp4`/`.webm`/`.avi` files directly into the window, or use **Library → Open File / WebDAV** for authenticated network shares.

---

## ✨ Features

### Speed, Streaming & Offline Playback
- **Progressive Stream Loading & Auto-Select Rules**: Streams appear addon-by-addon as they respond with parsed file sizes and codec/source badges. Configure automatic Hero Play selection rules (max resolution, max file size GB, prefer cached, exclude DV/HDR) in **Settings → Playback**.
- **Built-in Offline Downloads Manager (`Downloads`)**: Save Direct/HTTP streams (with `HTTP 206` Range pause & resume and custom header support) or P2P torrent streams directly to local disk, track progress in real time, and play offline via the local HTTP range bridge.
- **Local Files & HTTP/WebDAV Launcher**: Drag and drop local media files anywhere onto the Nuvio window (automatic `SxxExx` filename parsing) or open HTTP/WebDAV URLs with optional Basic Auth directly from **Library**.
- **External Player Handoff**: Hand off streams directly to **VLC**, **mpv**, **MPC-HC**, or any custom executable path configured in Settings.
- **Built-in P2P BitTorrent Engine (`librqbit`)**: Sequential piece streaming over a local HTTP `206 Partial Content` range bridge, persistent DHT, sparse NTFS allocation, and season-pack torrent handle reuse when switching episodes.
- **Automatic Fallbacks & Pre-Fetching**: Falls back to the next playable stream if a link fails, pre-fetches next-episode streams at ~80% completion, and caches resolved direct links for 4 hours.
- **SQLite FTS5 Search & Disk Image Cache**: Fast offline prefix search (`Ctrl+K`) and an LRU disk cache (`500 MiB` cap) for posters and backdrops.

### Embedded `libmpv` Player v3
- **Transparent Liquid Glass HUD**: Frameless Windows 11 chrome while browsing and a hardware-accelerated `libmpv` surface behind transparent React controls during playback.
- **Watch Party (`W`)**: Host a built-in WebSocket room directly on LAN or join an external `ws://`/`wss://` relay server with room codes, late-join catch-up, synchronized Play/Pause/Seek/Speed, and live room chat.
- **Dual Subtitles & Audio Enhancements (`A` / `S`)**: Load secondary simultaneous subtitles (`secondary-sid`), toggle Night Mode (`dynaudnorm`), Voice/Dialogue Boost (`equalizer`), and fine-tune both Audio Delay and Subtitle Delay (`G`/`H`).
- **Picture Adjustments & Frame Screenshots (`V` / `F12`)**: Tune Brightness, Contrast, Saturation, Gamma, Hue, and Deinterlacing live, or save subtitle-composited `.png` screenshots to `Pictures\Nuvio`.
- **Mini-Player PiP & Always-on-Top (`P`)**: Pop into a compact `480×270` floating picture-in-picture window anchored to the bottom-right corner with restored full-window geometry on exit.
- **Stats for Nerds (`I`)**: Real-time codec, resolution, estimated FPS, dropped frames, `vo`/`hwdec`, demuxer cache size, bitrate, and Windows working-set RAM telemetry overlay.
- **In-Player Episodes Drawer (`E`), Chapters (`C`) & Source Switcher (`Q`)**: Switch seasons/episodes, jump chapters, or swap streams at your current timestamp without leaving playback.
- **Per-Show Track Memory, Skip Prompts (`Enter`) & Smart Next Episode (`N`)**: Remembers preferred audio/subtitle tracks per title, detects Intro/Recap/Outro/Post-Credits via IntroDB + keyless AniSkip, and offers configurable sleep timers + cross-season auto-play next.
- **Multi-GPU & Windows Hardware Integration**: Supports `low_memory` / `balanced` / `high_quality` profiles, Dolby Vision Profile 7 tone-mapping, NVIDIA RTX Super Resolution / RTX HDR, Windows **SMTC** media keys, and **Discord Rich Presence** IPC.

### Discovery, Calendar & Library Organization
- **Upcoming Episodes Calendar (`Calendar`)**: Tracks recently aired and upcoming episodes across series in your Library and Continue Watching.
- **More Like This Recommendations**: Displays Trakt-powered or genre/franchise-matched recommendations on title detail pages.
- **Persistent Discover Filters & Library Filters**: Remembers Discover type/catalog/genre per profile and filters Library by `All`, `Movies`, `Series`, or `Unwatched` sorted by Recent, Title, or IMDb rating.
- **Stremio Meta Trailers, Spoiler Blur & Ambient Mode**: In-app YouTube/direct trailer modal, optional unwatched episode spoiler blur, and configurable ambient backdrop screensaver.

---

## ⌨️ Keyboard Shortcuts

### Browsing & Global
| Shortcut | Action |
| --- | --- |
| `Ctrl+K` / `Cmd+K` | Open **Command Palette** (instant search + quick navigation) |
| `/` | Jump to **Search** tab |
| `1` – `8` | Switch tabs (`1` Home · `2` Discover · `3` Calendar · `4` Search · `5` Library · `6` Downloads · `7` Addons · `8` Settings) |
| `Esc` | Close modals / Return from Detail view |

### Inside Video Player
| Shortcut | Action |
| --- | --- |
| `Space` (tap) | Play / Pause |
| `Space` or Mouse/Touch (hold `>= 220ms`) | Temporary **2x Speed** (release to restore) |
| `←` / `→` | Seek `-10s` / `+10s` |
| `M` | Toggle Mute |
| `F` | Toggle Fullscreen |
| `P` | Toggle **Mini-Player (PiP)** |
| `I` | Toggle **Stats for Nerds** |
| `V` | Open **Picture Adjustments** popover |
| `W` | Open **Watch Party** popover & chat |
| `A` | Audio Tracks, Night Mode, Dialogue Boost & Audio Delay |
| `S` | Primary & Dual Subtitles & Subtitle Delay |
| `E` | Episodes Drawer |
| `C` | Chapters Drawer |
| `Q` | In-Player Source Switcher |
| `G` / `H` | Adjust Subtitle Delay (`-0.1s` / `+0.1s`) |
| `F12` | Save Screenshot (`.png` to `Pictures\Nuvio`) |
| `Enter` | Skip active Intro / Recap / Outro / Post-Credits prompt |
| `N` / `Shift+N` | Play Next Episode (when prompt active / anytime) |
| `Esc` | Close active popover or exit player |

---

## 🔄 Trakt & Profiles

### Two-Way Trakt Sync
Connect your Trakt account via **Device Code OAuth** in **Settings → Integrations**:
- Set your Trakt Client ID & Client Secret in Settings (or via `NUVIO_TRAKT_CLIENT_ID` / `NUVIO_TRAKT_CLIENT_SECRET` environment variables). Tokens are encrypted at rest with **Windows DPAPI**.
- **Playback Scrobbling**: Automatically sends `start`, `pause`, and `stop` scrobbles with duplicate suppression.
- **Two-Way Sync (`Sync Two-Way Now`)**: Pulls remote Trakt watched movies/shows and watchlist into local SQLite, pushes local completed items and IMDb library saves back to Trakt, and auto-pushes incremental watched/library marks in the background.

### Multi-Profile Storage & Backups
- Create up to **6 isolated profiles** with independent watch progress, libraries, subtitle styling, per-show track memory, offline downloads, and Trakt sessions (plus optional shared addons from Profile 1).
- Export and import **non-secret JSON backups** from **Settings → Profiles** (Trakt credentials and OAuth tokens are never included in exports).

### Logs & Troubleshooting
- Logs rotate daily in `<app_data_dir>/logs` (retaining 5 files) with automatic panic capture.
- Open **Settings → Diagnostics** to copy a system summary, open the logs folder, clear the P2P torrent cache, or launch the built-in HLS test player.

---

## 🛠️ Build from Source

### Prerequisites (Windows x64 or ARM64)
- **Rust** stable toolchain (`rustup`) targeting `x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`
- **Node.js 22+** and `npm`
- **Visual Studio 2022/2026 Build Tools** with C++ Desktop workload (MSVC) and Windows SDK

### 1. Fetch `libmpv` Runtime DLLs

Download and verify `libmpv-wrapper.dll` and `libmpv-2.dll` (pinned releases checked via SHA-256 and PE machine headers `0x8664` / `0xAA64`; excluded from Git):

```powershell
# Auto-detects host CPU architecture (arm64 or x64) and copies DLLs to target\debug
.\scripts\fetch-mpv.ps1 -CopyToDebug

# Or explicitly target x64 / arm64 / latest upstream DLLs:
.\scripts\fetch-mpv.ps1 -Arch x64 -CopyToDebug
.\scripts\fetch-mpv.ps1 -Arch arm64 -CopyToDebug
.\scripts\fetch-mpv.ps1 -Arch arm64 -Latest -CopyToDebug
```

### 2. Install Frontend Dependencies & Run in Dev

```sh
npm --prefix apps/nuvio-tauri install
npm --prefix apps/nuvio-tauri run tauri dev
```

### 3. Build Installers Locally

```sh
# Host target NSIS installer
npm --prefix apps/nuvio-tauri run tauri build -- --bundles nsis

# Target-specific convenience scripts
npm --prefix apps/nuvio-tauri run tauri:build:x64
npm --prefix apps/nuvio-tauri run tauri:build:arm64
```

Installers are output to `target/<target>/release/bundle/nsis/`.

### 4. Verification & Dependency Gate

```powershell
npm --prefix apps/nuvio-tauri run build
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo tree -i ring
cargo tree -i aws-lc-sys
```

### 5. Dual-Arch GitHub Releases CI

[`.github/workflows/release.yml`](.github/workflows/release.yml) builds both **x64** (`windows-latest` / `x86_64-pc-windows-msvc`) and **ARM64** (`windows-11-vs2026-arm` / `aarch64-pc-windows-msvc`) targets, verifies tag-vs-`tauri.conf.json` version parity, DLL PE headers, and zero `ring` / `aws-lc-sys` / `bindgen` dependencies, and packages both NSIS installers (`*-setup.exe`), portable archives (`*-portable.zip`), and `SHA256SUMS.txt`:

- **Manual dry-run**: Trigger `Actions → Release Windows Installers → Run workflow` (`gh workflow run release.yml`).
- **Tagged release**: Push a `v*` tag (`git tag v3.0.0 && git push origin v3.0.0`).
- **Signed Auto-Updater (`latest.json`)**: To enable signed Tauri v2 in-app updates on `v*` releases, generate keys (`npm --prefix apps/nuvio-tauri run tauri signer generate`) and add `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PUBLIC_KEY` (plus `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if passphrase-protected) in **Repository Settings → Secrets and variables → Actions**.

---

## 🏗️ Architecture

`nuvio-rs` enforces strict separation between headless core crates and the desktop shell:

| Crate / App | Responsibility |
| --- | --- |
| [`crates/nuvio-core`](crates/nuvio-core) | Stremio addon HTTP client (`manifest`, `catalog`, `meta`, `stream`, `subtitles`), `AddonAggregator` progressive fan-out, stream & size scoring, IntroDB & keyless AniSkip (`arm.haglund.dev`), Discord IPC frame encoding, and Trakt OAuth + related titles + scrobbling + two-way sync. |
| [`crates/nuvio-storage`](crates/nuvio-storage) | Async SQLite persistence (`rusqlite` via `tokio::task::spawn_blocking`) for 6 profiles, addons, watch progress, library items, offline downloads metadata, per-show track prefs, FTS5 local search index, LRU image cache index, DPAPI-encrypted Trakt secrets, and JSON backups. |
| [`crates/nuvio-engine`](crates/nuvio-engine) | `librqbit` P2P torrent engine (persistent DHT, sequential streaming, season-pack reuse), async HTTP Range & P2P `DownloadEngine`, Watch Party WebSocket host & client (`axum` + `tokio-tungstenite`), local file range source, and loopback HTTP `206` bridge. |
| [`crates/nuvio-player`](crates/nuvio-player) | UI-agnostic `libmpv` config (multi-GPU profiles, DV7 tone-mapping, RTX VSR/HDR), subtitle styling, dual subtitles, audio filter graphs, video adjustments, track/chapter parsing, and telemetry snapshots. |
| [`apps/nuvio-tauri`](apps/nuvio-tauri) | Thin Tauri v2 IPC shell (`src-tauri`) + React/TypeScript/Tailwind frontend (`src`) with Home, Discover, Calendar, Search, Detail, Library, Downloads, Addons, Settings, and transparent `PlayerOverlay` views. |
