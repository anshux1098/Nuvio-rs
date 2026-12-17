<div align="center">

<a id="readme-top"></a>

# Nuvio Desktop (`nuvio-rs`)

**Fast, clean-room Rust + Tauri v2 Desktop Media Center**

Embedded `libmpv` Video Player · Transparent Liquid Glass HUD · Stremio Addons · Offline Downloads · Watch Party · Built-in P2P

<p align="center">
  <a href="https://github.com/anshux1098/Nuvio-rs/releases/latest">
    <img src="https://img.shields.io/github/v/release/anshux1098/Nuvio-rs?style=for-the-badge&logo=github&label=Release&color=0A84FF" alt="Latest Release" />
  </a>
  <a href="https://github.com/anshux1098/Nuvio-rs/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/anshux1098/Nuvio-rs/ci.yml?branch=main&style=for-the-badge&logo=githubactions&label=CI" alt="CI Status" />
  </a>
  <a href="https://github.com/anshux1098/Nuvio-rs/actions/workflows/release.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/anshux1098/Nuvio-rs/release.yml?style=for-the-badge&logo=windows&label=Windows%20Builds" alt="Release Builds" />
  </a>
  <img src="https://img.shields.io/badge/Platform-Windows%20x64%20%7C%20ARM64-0078D6?style=for-the-badge&logo=windows11&logoColor=white" alt="Windows x64 and ARM64" />
  <img src="https://img.shields.io/badge/Rust%20%2B%20Tauri%20v2-DEA584?style=for-the-badge&logo=rust&logoColor=black" alt="Rust + Tauri v2" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-22C55E?style=for-the-badge" alt="MIT License" />
  </a>
</p>

<p align="center">
  <a href="#-download--install"><strong>Download</strong></a> ·
  <a href="#-quick-start">Quick Start</a> ·
  <a href="#-features">Features</a> ·
  <a href="#-keyboard-shortcuts">Shortcuts</a> ·
  <a href="#-watch-party--offline-downloads">Watch Party &amp; Offline</a> ·
  <a href="#-trakt-discord--profiles">Integrations</a> ·
  <a href="#-architecture">Architecture</a> ·
  <a href="#-faq--troubleshooting">FAQ</a> ·
  <a href="#-build-from-source">Build from Source</a>
</p>

</div>

---

## Why Nuvio?

`nuvio-rs` is a ground-up Rust desktop media center built for speed, low memory usage, and native Windows hardware integration — without Electron bloat.

| | Capability | What You Get |
| :---: | --- | --- |
| 🎬 | **Embedded `libmpv` v3 Player** | Hardware-accelerated playback behind a frameless Liquid Glass HUD with Dual Subtitles, Picture Adjustments, Audio Night Mode / Voice Boost, Mini-Player PiP, Stats for Nerds, and Screenshots. |
| 👥 | **Watch Party (`W`)** | Host a room directly on LAN via Nuvio's built-in WebSocket server or connect to any `ws://`/`wss://` relay for synced Play, Pause, Seek, Speed, and live room chat. |
| 💾 | **Offline Downloads** | Save Direct/HTTP streams (with `HTTP 206` pause & resume) or P2P streams to local disk and watch offline anytime through the loopback range bridge. |
| ⚡ | **Progressive Stremio Core + P2P** | Streams appear addon-by-addon with parsed file sizes, codec badges, Auto-Select rules, 4-hour link caching, and built-in `librqbit` sequential BitTorrent streaming. |
| 🔗 | **Native Integrations** | Two-way **Trakt** OAuth sync (DPAPI-encrypted), **Discord Rich Presence** IPC, **Windows SMTC** media keys, **IntroDB + AniSkip** skip prompts, and **External Player** handoff (VLC / mpv / MPC-HC). |
| 🖥️ | **Native Windows x64 & ARM64** | First-class builds for both `x86_64` and Snapdragon X / `aarch64` with zero `ring` / `aws-lc-sys` / `bindgen` toolchain friction and bundled `libmpv` DLLs. |

---

## 📦 Download & Install

Download the latest **`v3.0.0`** build directly from [**GitHub Releases**](https://github.com/anshux1098/Nuvio-rs/releases/tag/v3.0.0):

| Architecture | NSIS Installer (Recommended) | Portable Archive (No Install) | Checksums |
| --- | --- | --- | --- |
| **Windows x64** (`x86_64`) | [**`Nuvio_3.0.0_x64-setup.exe`**](https://github.com/anshux1098/Nuvio-rs/releases/download/v3.0.0/Nuvio_3.0.0_x64-setup.exe) | [**`Nuvio_3.0.0_x64-portable.zip`**](https://github.com/anshux1098/Nuvio-rs/releases/download/v3.0.0/Nuvio_3.0.0_x64-portable.zip) | [`SHA256SUMS.txt`](https://github.com/anshux1098/Nuvio-rs/releases/download/v3.0.0/SHA256SUMS.txt) |
| **Windows ARM64** (`aarch64` / Snapdragon X) | [**`Nuvio_3.0.0_arm64-setup.exe`**](https://github.com/anshux1098/Nuvio-rs/releases/download/v3.0.0/Nuvio_3.0.0_arm64-setup.exe) | [**`Nuvio_3.0.0_arm64-portable.zip`**](https://github.com/anshux1098/Nuvio-rs/releases/download/v3.0.0/Nuvio_3.0.0_arm64-portable.zip) | [`SHA256SUMS.txt`](https://github.com/anshux1098/Nuvio-rs/releases/download/v3.0.0/SHA256SUMS.txt) |

> [!TIP]
> **Installer vs. Portable**
> - **NSIS Installer (`*-setup.exe`)**: Recommended for most users. Installs Nuvio Desktop, creates Start Menu shortcuts, and automatically registers the `stremio://` deep-link handler.
> - **Portable ZIP (`*-portable.zip`)**: Extract anywhere and run `Nuvio.exe` immediately. Both `libmpv-2.dll` and `libmpv-wrapper.dll` are already bundled alongside the binary.

> [!NOTE]
> **Verify Checksum (Optional)** — Confirm download integrity against `SHA256SUMS.txt` in PowerShell:
> ```powershell
> Get-FileHash .\Nuvio_3.0.0_x64-setup.exe -Algorithm SHA256
> ```
> You can also check for future updates anytime from **Settings → Diagnostics → Check for Updates** (automatically matches your CPU architecture).

---

## 🚀 Quick Start

1. **Launch Nuvio**: On first startup, **Profile 1** automatically installs **Cinemeta**, so **Home**, **Discover**, **Calendar**, **Search**, and title details work out of the box.
2. **Add Your Stream Addons**:
   - Press `7` to open **Addons** and paste any Stremio addon `https://.../manifest.json` URL, **or**
   - Click any `stremio://` install link in your browser (when installed via NSIS) — Nuvio focuses automatically and prompts you to confirm installation.
3. **Explore & Organize**:
   - **Home (`1`)**: Hero spotlight carousel, Continue Watching, and customizable catalog shelves.
   - **Discover (`2`)**: Filter addon catalogs by media type, catalog, and genre/year with saved per-profile filter state.
   - **Calendar (`3`)**: See episodes airing today, upcoming releases, and recently aired episodes across your Library & Continue Watching shows.
   - **Command Palette (`Ctrl+K`)**: Instant offline FTS5 search across your library and catalogs plus quick navigation.
4. **Play, Save Offline, or Watch Together**:
   - Open any movie or episode to view trailers, cast, **More Like This** recommendations, and live-scored streams.
   - Click a stream to play in embedded `libmpv`, click **`Save ↓`** to queue an offline download, or click **`External ↗`** to open in VLC / mpv / MPC-HC.
   - Drag and drop local `.mkv` / `.mp4` / `.webm` / `.mov` / `.m4v` / `.ts` / `.avi` files anywhere onto the Nuvio window — or open HTTP/WebDAV URLs from **Library → Open File / WebDAV**.

---

## ✨ Features

### ⚡ Streaming Core & Discovery
- **Progressive Addon Fan-Out**: Streams stream in addon-by-addon as each responds instead of blocking on slow addons.
- **Smart Scoring, File Size Parsing & Auto-Select Rules**: Filter streams by `All`, `Direct / Cached`, `P2P`, `4K`, `1080p`, and `HDR / DV`, with parsed GB/MB file sizes. Configure **Auto-Select** rules in **Settings → Playback** (max resolution, max size in GB, prefer cached, exclude Dolby Vision / HDR) so clicking the Hero Play button picks your ideal stream automatically.
- **Built-in P2P BitTorrent Engine (`librqbit`)**: Sequential piece streaming over a local loopback HTTP `206 Partial Content` range bridge, persistent DHT routing table, sparse disk allocation, and live season-pack handle reuse when switching episodes.
- **Automatic Fallbacks & Pre-Fetching**: Automatically fails over to the next playable stream on load error, pre-fetches next-episode streams at ~80% completion, and caches resolved direct links for 4 hours.
- **Upcoming Calendar & More Like This**: Dedicated **Calendar** tab for show schedules plus **More Like This** recommendations (Trakt-powered with genre/franchise fallback) on every detail screen.
- **SQLite FTS5 Search & Disk Image Cache**: Fast prefix search (`Ctrl+K`) and an LRU disk cache (`500 MiB` cap) for crisp, low-RAM artwork loading.

### 🎬 Embedded `libmpv` v3 Player
- **Transparent Liquid Glass HUD**: Hardware-accelerated `libmpv` renders directly behind transparent React controls with auto-hiding chrome.
- **Dual Subtitles & Audio Enhancements (`A` / `S`)**:
  - Enable a simultaneous **Secondary Subtitle** track (`secondary-sid`) alongside your primary internal or Stremio addon subtitle.
  - Toggle **Night Mode** (`dynaudnorm` dynamic range compression) and **Dialogue Boost** (`equalizer`), plus fine-tune **Audio Delay** and **Subtitle Delay (`G` / `H`)**.
- **Picture Adjustments & Screenshots (`V` / `F12`)**: Adjust Brightness, Contrast, Saturation, Gamma, Hue, and Deinterlacing live, or save subtitle-composited `.png` frames to `Pictures\Nuvio`.
- **Mini-Player (PiP) & Always-on-Top (`P`)**: Pop into a compact `480×270` floating corner window and restore your previous full window geometry cleanly on exit.
- **Stats for Nerds (`I`)**: Live telemetry overlay displaying video/audio codecs, resolution, estimated FPS, dropped frames, `vo` / `hwdec`, demuxer cache size, bitrate, and Windows working-set RAM.
- **In-Player Drawers (`E`, `C`, `Q`)**: Switch episodes/seasons (`E`), jump chapters (`C`), or swap stream sources (`Q`) at your current timestamp without leaving playback.
- **Hold-to-2x Speed, Skip Prompts & Sleep Timer**: Hold `Space` or mouse/touch (`>= 220ms`) for temporary `2x` speed; skip Intro / Recap / Outro / Post-Credits via **IntroDB + keyless AniSkip** (`Enter`); set Sleep Timers (`15m`, `30m`, `60m`, `End of Episode`); and enjoy cross-season Next Episode auto-play.
- **Multi-GPU & HDR / RTX Support**:
  - Configurable GPU profiles (`low_memory`, `balanced`, `high_quality`) and `auto_safe` / `software` hardware decoding with automatic fallback.
  - **Dolby Vision Profile 7 Tone-Mapping** (`vo=gpu-next`, `target-colorspace-hint`, `hdr-compute-peak`).
  - **NVIDIA RTX Video Super Resolution** & **RTX Video HDR** (`d3d11vpp` upscaling & `nvidia-true-hdr` on supported RTX GPUs).

<details>
<summary><strong>Local Media, External Players & UX Polish (Click to expand)</strong></summary>

- **Drag-and-Drop Local Playback**: Drop `.mkv`, `.mp4`, `.webm`, `.mov`, `.m4v`, `.ts`, or `.avi` files anywhere onto Nuvio; filenames are automatically parsed for title and `SxxExx` episode info.
- **HTTP / WebDAV Launcher**: Open direct network URLs or authenticated WebDAV streams (Basic Auth) from **Library → Open File / WebDAV**.
- **External Player Handoff**: Configure **VLC**, **mpv**, **MPC-HC**, or a custom executable path in **Settings → Playback**, then click **`External ↗`** on any stream card.
- **Unwatched Episode Spoiler Blur**: Optional toggle in Settings to blur episode thumbnails and hide synopses until watched.
- **Ambient Idle Screensaver**: Fades into a clean backdrop slideshow when idle on browse screens (configurable in Settings).
- **Windows SMTC Integration**: Hardware media keys and the Windows flyout control Play, Pause, Stop, Next, and Seek natively.

</details>

---

## 👥 Watch Party & Offline Downloads

### Watch Party (`W` inside Player)
Watch movies and shows in sync with friends — no third-party account required:
1. Open any video in Nuvio and press **`W`** (or click **Party** in the bottom bar).
2. **Host a Room**: Enter a nickname (and optional custom room code) and click **Host Room**. Nuvio starts a lightweight built-in WebSocket room server and displays your shareable `ws://<lan-ip>:<port>/ws` address and room code (**Copy** with one click).
3. **Join a Room**: Friends paste the host's `ws://` address (or any self-hosted `wss://` relay URL) + room code and click **Join Room**.
4. **Stay in Sync**: Play, Pause, Seek (`←`/`→`, scrubber, chapters), and Speed changes broadcast automatically (with late-join catch-up and live room chat).

> [!TIP]
> Save your preferred default nickname and relay server URL in **Settings → Integrations → Watch Party Defaults** so they pre-fill automatically.

### Offline Downloads (`6` / Downloads Tab)
- Click **`Save ↓`** on any Direct/HTTP or enabled P2P stream card on a title's Detail page.
- Track real-time transfer progress, **Pause**, **Resume** (with verified HTTP `206` byte-range resumption and P2P offset resumption), **Remove**, or **Open Folder ↗** from the **Downloads (`6`)** tab.
- Click **Play Offline** on any completed download to stream locally via Nuvio's loopback range bridge — even with no internet connection.

---

## ⌨️ Keyboard Shortcuts

### Global & Navigation
| Shortcut | Action |
| --- | --- |
| `Ctrl+K` / `Cmd+K` | Open **Command Palette** (instant search & quick actions) |
| `/` | Jump to **Search** tab |
| `1` – `8` | Switch tabs: `1` Home · `2` Discover · `3` Calendar · `4` Search · `5` Library · `6` Downloads · `7` Addons · `8` Settings |
| `Esc` | Close active modal / Return from Detail view |

### Inside Video Player
| Shortcut | Action |
| --- | --- |
| `Space` (tap) | Play / Pause |
| `Space` or Mouse/Touch (hold `>= 220ms`) | Temporary **2x Speed** (release to restore) |
| `←` / `→` | Seek `-10s` / `+10s` |
| `M` | Toggle Mute |
| `F` | Toggle Fullscreen |
| `P` | Toggle **Mini-Player (PiP)** |
| `I` | Toggle **Stats for Nerds** telemetry |
| `V` | Open **Picture Adjustments** popover |
| `W` | Open **Watch Party** popover & chat |
| `A` | Audio Tracks, Night Mode, Dialogue Boost & Audio Delay |
| `S` | Primary & Dual Subtitles + Subtitle Delay |
| `E` | Episodes Drawer |
| `C` | Chapters Drawer |
| `Q` | In-Player Source Switcher |
| `G` / `H` | Adjust Subtitle Delay (`-0.1s` / `+0.1s`) |
| `F12` | Save `.png` Screenshot to `Pictures\Nuvio` |
| `Enter` | Skip active Intro / Recap / Outro / Post-Credits prompt |
| `N` / `Shift+N` | Play Next Episode (when prompt active / anytime) |
| `Esc` | Close active popover or exit player |

---

## 🔄 Trakt, Discord & Profiles

### Two-Way Trakt Sync
Connect in **Settings → Integrations** via **Device Code OAuth**:
- Enter your Trakt Client ID & Secret in Settings (or set `NUVIO_TRAKT_CLIENT_ID` / `NUVIO_TRAKT_CLIENT_SECRET`). Tokens are encrypted at rest with **Windows DPAPI**.
- **Automatic Scrobbling**: Sends `start`, `pause`, and `stop` scrobbles with duplicate suppression.
- **Two-Way Sync (`Sync Two-Way Now`)**: Pulls remote watched history & watchlist into local SQLite and pushes local completions & IMDb library saves back to Trakt.

### Discord Rich Presence
- Toggle **Discord Rich Presence** in **Settings → Integrations** to broadcast your current movie/episode and remaining playback time over Discord's local IPC named pipe (pure Rust, zero external daemons). Optionally override the Discord Application ID.

### Multi-Profile Storage & Backups
- Create up to **6 isolated profiles**, each with independent watch progress, library, offline downloads, subtitle styling, per-show track memory, and Trakt tokens (with optional shared addons from Profile 1).
- Export and import **non-secret JSON backups** from **Settings → Profiles** (OAuth secrets are never written to backup files).

---

## 📺 Android TV (`apps/nuvio-android-tv`)

Nuvio also ships a native **Android TV** Leanback client (`minSdk 26`, `targetSdk 35`, 16 KB ELF page-aligned for `arm64-v8a` & `armeabi-v7a`) sharing the exact same Rust core via [`crates/nuvio-mobile-ffi`](crates/nuvio-mobile-ffi):

- **10-Foot Compose for TV UI**: Collapsible navigation rail, spotlight Hero carousel, Continue Watching, Discover filters, Release Calendar, FTS5 + addon search, Detail with spoiler blur & More Like This, Addons, Offline Downloads, and Settings.
- **QR Companion (`/pair`)**: Built-in Axum LAN web input lets you scan a QR code from your phone to send addon URLs, direct network/WebDAV links, or search queries without typing on a TV remote.
- **Stream-Optimized Media3 Engine**: RAM-adaptive 3-tier (`Low-RAM` / `Standard` / `4K Shield`) and loopback `DefaultLoadControl`, `org.jellyfin.media3:media3-ffmpeg-decoder` software audio (DTS / TrueHD / AC3 / EAC3), Dolby Vision Profile 7 → HEVC fallback selector, Auto Frame Rate (AFR) display mode matching, `DynamicsProcessing` Night Mode & Dialogue Boost, PCM audio sync offset, Media3 video picture adjustments, dual subtitles, IntroDB/AniSkip, Trakt scrobbling, Watch Party sync/chat, and external player handoff (VLC / Kodi / Just Player / MX / Nova).

---

## 🏗️ Architecture

`nuvio-rs` enforces strict separation between UI-agnostic Rust crates and thin native adapters for desktop (`nuvio-tauri`) and Android TV (`nuvio-android-tv`):

```mermaid
flowchart LR
    UI["React 19 + TypeScript + Tailwind\n(Browse Shell + Transparent PlayerOverlay)"]
    IPC["apps/nuvio-tauri/src-tauri\nThin Tauri v2 IPC + SMTC + Discord RPC"]
    TVUI["apps/nuvio-android-tv\nCompose for TV + Media3 + Jellyfin FFmpeg"]
    JNI["crates/nuvio-mobile-ffi\n16KB JNI Async JSON-RPC + LAN /pair"]

    CORE["crates/nuvio-core\nStremio Addons · Scorer · Trakt · IntroDB/AniSkip · Discord Frames"]
    STORAGE["crates/nuvio-storage\nSQLite WAL · FTS5 · Downloads · DPAPI Secrets · Profiles"]
    ENGINE["crates/nuvio-engine\nlibrqbit P2P · HTTP 206 Bridge · DownloadEngine · Watch Party WS"]
    PLAYER["crates/nuvio-player\nlibmpv Config · Tracks/Chapters · Audio/Video Filters · Telemetry"]

    UI <-->|"Tauri invoke / events"| IPC
    TVUI <-->|"JNI async RPC / events"| JNI
    IPC --> CORE
    IPC --> STORAGE
    IPC --> ENGINE
    IPC --> PLAYER
    JNI --> CORE
    JNI --> STORAGE
    JNI --> ENGINE
```

| Crate / App | Responsibility |
| --- | --- |
| [`crates/nuvio-core`](crates/nuvio-core) | Stremio addon HTTP client (`manifest`, `catalog`, `meta`, `stream`, `subtitles`), `AddonAggregator` progressive fan-out, stream & size scoring, IntroDB & keyless AniSkip (`arm.haglund.dev`), Discord IPC frame encoding, and Trakt OAuth + related titles + scrobbling + two-way sync. |
| [`crates/nuvio-storage`](crates/nuvio-storage) | Async SQLite persistence (`rusqlite` via `tokio::task::spawn_blocking`) for 6 profiles, addons, watch progress, library items, offline downloads metadata, per-show track prefs, FTS5 local search index, LRU image cache index, DPAPI-encrypted Trakt secrets, and JSON backups. |
| [`crates/nuvio-engine`](crates/nuvio-engine) | `librqbit` P2P torrent engine (persistent DHT, sequential streaming, season-pack reuse), async HTTP Range & P2P `DownloadEngine`, Watch Party WebSocket host & client (`axum` + `tokio-tungstenite`), `LocalFileRangeSource`, and loopback HTTP `206` bridge. |
| [`crates/nuvio-player`](crates/nuvio-player) | UI-agnostic `libmpv` config (multi-GPU profiles, DV7 tone-mapping, RTX VSR/HDR), subtitle styling, dual subtitles, audio filter graphs, video adjustments, track/chapter parsing, and telemetry snapshots. |
| [`crates/nuvio-mobile-ffi`](crates/nuvio-mobile-ffi) | Android JNI bridge (`jni` 0.22), async Tokio JSON-RPC dispatcher, 16 KB ELF page alignment, `rustls-platform-verifier` integration, and `/pair` LAN companion server. |
| [`apps/nuvio-tauri`](apps/nuvio-tauri) | Thin Tauri v2 IPC adapter (`src-tauri`) + React/TypeScript/Tailwind frontend (`src`) with Home, Discover, Calendar, Search, Detail, Library, Downloads, Addons, Settings, and transparent `PlayerOverlay` views. |
| [`apps/nuvio-android-tv`](apps/nuvio-android-tv) | Native Kotlin + Jetpack Compose for TV + Media3 ExoPlayer app (`arm64-v8a` & `armeabi-v7a`) with D-pad HUD, hardware/loopback buffer tuning, and background engine service. |

---

## ❓ FAQ & Troubleshooting

<details>
<summary><strong>Windows SmartScreen shows "Windows protected your PC" on first install</strong></summary>

Community builds are currently unsigned unless you sign locally with your own code-signing certificate. Click **More info → Run anyway**, and verify the file hash against [`SHA256SUMS.txt`](https://github.com/anshux1098/Nuvio-rs/releases/download/v3.0.0/SHA256SUMS.txt) before running.

</details>

<details>
<summary><strong>Video shows an error about missing <code>libmpv-2.dll</code> or <code>libmpv-wrapper.dll</code></strong></summary>

Release installers and portable ZIPs bundle both DLLs automatically. If you built from source, run `.\scripts\fetch-mpv.ps1 -CopyToDebug` so the architecture-matched DLLs (`x64` or `arm64`) are placed alongside your compiled executable.

</details>

<details>
<summary><strong>Watch Party: Friends on another network can't reach my <code>ws://192.168.x.x</code> host URL</strong></summary>

The built-in **Host Room** server binds on your local network (ideal for LAN, Tailscale, ZeroTier, or port-forwarded setups). For friends over the open internet without port forwarding, either tunnel your host port or paste any self-hosted `wss://` WebSocket relay URL into **Server WebSocket URL**.

</details>

<details>
<summary><strong>Where are logs, downloads, and cache files stored?</strong></summary>

- **Logs**: Rotate daily in `<app_data_dir>\logs` (retaining 5 files) with automatic panic capture. Open **Settings → Diagnostics → Open Logs Folder** for one-click access.
- **Offline Downloads**: Stored in `<app_data_dir>\downloads` (accessible via **Downloads → Open Folder ↗**).
- **Torrent Cache**: Stored in `<app_cache_dir>\torrents` and can be cleared anytime from **Settings → Diagnostics → Clear Torrent Cache** or the **Command Palette (`Ctrl+K`)**.

</details>

---

## 🛠️ Build from Source

<details>
<summary><strong>Prerequisites, Local Dev, Packaging & CI Verification (Click to expand)</strong></summary>

### Prerequisites (Windows x64 or ARM64)
- **Rust** stable toolchain (`rustup`) targeting `x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`
- **Node.js 22+** and `npm`
- **Visual Studio 2022/2026 Build Tools** with C++ Desktop workload (MSVC) and Windows SDK

### 1. Fetch `libmpv` Runtime DLLs
Download and verify pinned `libmpv-wrapper.dll` and `libmpv-2.dll` (checked via SHA-256 and PE machine headers `0x8664` / `0xAA64`; excluded from Git):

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
cargo check --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo tree -i ring
cargo tree -i aws-lc-sys
```

### 5. Dual-Arch GitHub Releases CI

[`.github/workflows/release.yml`](.github/workflows/release.yml) builds both **x64** (`windows-latest` / `x86_64-pc-windows-msvc`) and **ARM64** (`windows-11-vs2026-arm` / `aarch64-pc-windows-msvc`), enforces tag-vs-`tauri.conf.json` version parity, verifies DLL PE headers and zero `ring` / `aws-lc-sys` / `bindgen` dependencies, and publishes NSIS installers, portable ZIPs, and `SHA256SUMS.txt`:

- **Manual dry-run**: `Actions → Release Windows Installers → Run workflow` (`gh workflow run release.yml`).
- **Tagged release**: `git tag -a v3.0.0 -m "Release v3.0.0" && git push origin v3.0.0`.
- **Signed Auto-Updater (`latest.json`)**: Generate keys via `npm --prefix apps/nuvio-tauri run tauri signer generate` and add `TAURI_SIGNING_PRIVATE_KEY`, `TAURI_SIGNING_PUBLIC_KEY` (and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` if needed) in **Repository Settings → Secrets and variables → Actions**.

### 6. Build & Release Android TV APK

Requires **JDK 17**, **Android SDK (API 35)**, **NDK r29 (`29.0.14206865`)**, `cargo-ndk`, and Rust targets `aarch64-linux-android` + `armv7-linux-androideabi`:

```powershell
$env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\29.0.14206865"
cargo ndk -t arm64-v8a -t armeabi-v7a -P 26 -o apps/nuvio-android-tv/app/src/main/jniLibs build --release -p nuvio-mobile-ffi
Push-Location apps/nuvio-android-tv
.\gradlew.bat testDebugUnitTest assembleRelease
Pop-Location
```

[`.github/workflows/release-android-tv.yml`](.github/workflows/release-android-tv.yml) automatically builds and uploads `app-release.apk` on `workflow_dispatch` or `v*` tag pushes.

</details>

---

## 📄 License

Distributed under the **MIT License**.

<p align="right">(<a href="#readme-top">back to top ↑</a>)</p>
