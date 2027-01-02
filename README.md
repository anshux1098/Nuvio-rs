<div align="center">

<a id="readme-top"></a>

<img src="apps/nuvio-tauri/public/nuvio-logo.png" alt="Nuvio logo" width="96" height="96" />

# Nuvio

**Your movies, shows, and local files — in one fast, clean app for Windows & Android TV.**

Apple TV–inspired browsing · Zero bloat · Built-in hardware video player · Offline downloads · Watch Party · Bring your own addons

<p align="center">
  <a href="https://github.com/anshux1098/Nuvio-rs/releases/latest">
    <img src="https://img.shields.io/github/v/release/anshux1098/Nuvio-rs?style=for-the-badge&logo=github&label=Release&color=0A84FF" alt="Latest Release" />
  </a>
  <a href="https://github.com/anshux1098/Nuvio-rs/actions/workflows/ci.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/anshux1098/Nuvio-rs/ci.yml?branch=main&style=for-the-badge&logo=githubactions&label=CI" alt="CI Status" />
  </a>
  <a href="https://github.com/anshux1098/Nuvio-rs/actions/workflows/release.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/anshux1098/Nuvio-rs/release.yml?style=for-the-badge&logo=windows&label=Windows" alt="Windows Builds" />
  </a>
  <a href="https://github.com/anshux1098/Nuvio-rs/actions/workflows/release-android-tv.yml">
    <img src="https://img.shields.io/github/actions/workflow/status/anshux1098/Nuvio-rs/release-android-tv.yml?style=for-the-badge&logo=android&label=Android%20TV" alt="Android TV Build" />
  </a>
  <img src="https://img.shields.io/badge/License-MIT-22C55E?style=for-the-badge" alt="MIT License" />
</p>

<p align="center">
  <a href="#what-is-nuvio"><strong>What is Nuvio?</strong></a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#download">Download</a> ·
  <a href="#quick-start">Quick Start</a> ·
  <a href="#features">Features</a> ·
  <a href="#shortcuts">Shortcuts</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="#for-developers">For Developers</a> ·
  <a href="https://github.com/anshux1098/Nuvio-rs/issues/new/choose">Report Bug / Feedback</a>
</p>

</div>

---

> [!IMPORTANT]
> **Disclaimer — Nuvio does NOT support piracy.**
>
> **Nuvio is just a media player shell.** It does not host, stream, store, link to, or promote any copyrighted movies, TV shows, or piracy sources, and it does not ship with any streaming/piracy addons.
>
> On first launch, only **Cinemeta** is included so you can browse public movie/show titles, posters, and episode lists — it provides **metadata only, no video streams**.
>
> You are in full control of what you play: your own local video files, your own WebDAV/media server, or Stremio-compatible addons that you choose to install and have the legal right to use. Please respect copyright laws in your country.

---

<a id="what-is-nuvio"></a>

## What is Nuvio?

Think of **Nuvio** as a fast, modern **shell** for your media — inspired by the calm, visual feel of Apple TV, rebuilt in **Rust** so it starts fast, stays light on RAM, and plays almost any video file smoothly without the heaviness of Electron web wrappers.

- **On Windows (x64 & ARM64):** A sleek frameless desktop app with a translucent glass video player powered by `libmpv`.
- **On Android TV / Google TV / Fire TV:** A native 10-foot TV app with smooth D-pad navigation, phone QR pairing, and a hardware-tuned Media3/ExoPlayer + FFmpeg audio engine.
- **Same core everywhere:** Both apps share the same Rust backbone for profiles, catalogs, search, Trakt sync, subtitles, downloads, and Watch Party.

*(Nuvio is an independent open-source project and is not affiliated with Stremio or Apple.)*

---

<a id="screenshots"></a>

## Screenshots

| Home & Spotlight | Title Detail & Actions |
| :---: | :---: |
| <img src="docs/screenshots/desktop-home.png" alt="Nuvio Home screen with spotlight hero, Continue Watching, and filter pills" width="100%" /> | <img src="docs/screenshots/desktop-detail.png" alt="Nuvio Title Detail screen with Mark as Watched and metadata" width="100%" /> |

| Library & Watched Tracking | Addons & Starter Public Directory |
| :---: | :---: |
| <img src="docs/screenshots/desktop-library.png" alt="Nuvio Library with Watched badges, progress pills, and sorting" width="100%" /> | <img src="docs/screenshots/desktop-addons.png" alt="Nuvio Addons page with legal Starter Public Addons shelf" width="100%" /> |

<sub>Captured from the Windows React UI with public Cinemeta metadata (no streaming/piracy addons bundled).</sub>

---

<a id="download"></a>

## Download

Grab the latest release (**v4.3.2**) from [**GitHub Releases**](https://github.com/anshux1098/Nuvio-rs/releases/latest):

| Platform | Recommended Download | Alternative | Notes |
| --- | --- | --- | --- |
| **Windows PC (most laptops & desktops)** | [**`Nuvio_4.3.2_x64-setup.exe`**](https://github.com/anshux1098/Nuvio-rs/releases/latest/download/Nuvio_4.3.2_x64-setup.exe) | [**Portable ZIP**](https://github.com/anshux1098/Nuvio-rs/releases/latest/download/Nuvio_4.3.2_x64-portable.zip) | Installer adds Start Menu entry & `stremio://` link support |
| **Windows ARM64 (Snapdragon X laptops)** | [**`Nuvio_4.3.2_arm64-setup.exe`**](https://github.com/anshux1098/Nuvio-rs/releases/latest/download/Nuvio_4.3.2_arm64-setup.exe) | [**Portable ZIP**](https://github.com/anshux1098/Nuvio-rs/releases/latest/download/Nuvio_4.3.2_arm64-portable.zip) | Native ARM64 build — no emulation needed |
| **Android TV / Google TV / Fire TV** | [**`NuvioTV_4.3.2.apk`**](https://github.com/anshux1098/Nuvio-rs/releases/latest/download/NuvioTV_4.3.2.apk) | — | Android 8.0+ (`arm64-v8a` & `armeabi-v7a`, 16 KB aligned) |
| **Checksums (Windows & Android TV)** | [**`SHA256SUMS.txt`**](https://github.com/anshux1098/Nuvio-rs/releases/latest/download/SHA256SUMS.txt) | [**`NuvioTV-SHA256SUMS.txt`**](https://github.com/anshux1098/Nuvio-rs/releases/latest/download/NuvioTV-SHA256SUMS.txt) | Verify file integrity before installing |

<details>
<summary><strong>First-time install tips (Windows SmartScreen & Android TV sideloading)</strong></summary>

- **Windows SmartScreen:** Community builds are currently unsigned, so Windows may show *"Windows protected your PC"*. Click **More info → Run anyway** (you can optionally verify the SHA-256 hash against `SHA256SUMS.txt` first).
- **Installer vs. Portable ZIP:** Pick the **`*-setup.exe`** installer if you want normal installation and `stremio://` links. Pick the **`*-portable.zip`** if you just want to unzip and run `Nuvio.exe` with no install.
- **Android TV sideloading:** Transfer `NuvioTV_4.3.2.apk` to your TV using **Downloader**, **Send Files to TV**, or `adb install NuvioTV_4.3.2.apk`, allow *Install unknown apps* for that app, and open it. Note that CI APKs are currently debug-signed, so Play Protect may show a standard sideload warning.
- **Not sure if your PC is x64 or ARM64?** Almost all Intel/AMD Windows PCs are **x64**. Only Snapdragon / ARM laptops need **ARM64**.

</details>

---

<a id="quick-start"></a>

## Quick Start

1. **Install & open Nuvio** on Windows or Android TV. You can immediately browse titles, trailers, ratings, and release info (powered by public Cinemeta metadata — no streams included).
2. **Add your own media sources:**
   - **Local files (Windows):** Just drag & drop any `.mkv`, `.mp4`, `.avi`, `.mov`, `.webm`, `.m4v`, or `.ts` file onto the window — or open a direct HTTP / WebDAV link from **Library**.
   - **Compatible addons:** Open **Addons** and paste a `manifest.json` link you own or have the right to use (or click a `stremio://` link on Windows).
   - **On Android TV:** Tap **QR Pair** and scan with your phone so you never have to type long URLs with a TV remote.
3. **Hit Play & customize:** Pick your preferred audio/subtitle languages once in **Settings → Subtitles & Audio**, adjust subtitle size/style with live preview, and enjoy smooth hardware playback.
4. **Optional extras:**
   - Connect **Trakt** in **Settings → Accounts & Profiles** to keep watched history in sync.
   - Turn on **Discord Status** (Windows) to show what you're watching.
   - Press **`W`** inside the desktop player to start a **Watch Party** on your Wi-Fi or relay.

---

## What's New in v4.3.2

- **Even Leaner Desktop Idle RAM (Full Hardware Smoothness):** Added `ICoreWebView2_3::TrySuspend` / `Resume` when minimized (automatically skipped during playback), lazy-mounted offscreen Home shelves (`useState(false)` until intersecting), and tightened WebView2 GPU/V8 caps (`--force-gpu-mem-available-mb=32`, `--js-flags=--max-old-space-size=96`) while keeping full hardware GPU compositing.
- **Co-op P2P Polish & Apache-2.0 Attribution:** Added `CANCEL` broadcast to co-op peers upon piece completion, avoided disconnecting an innocent final peer on multi-peer co-op SHA-1 mismatches, and included full upstream Apache-2.0 `LICENSE` and `NOTICE` files in `crates/vendor/librqbit/`.

<details>
<summary><strong>Previous release highlights (v4.3.1)</strong></summary>

- **ARM64 `libmpv` Crash Fix:** Switched `demuxer-cache-state` property reads from `"node"` to JSON `"string"` parsing, eliminating the `0xC0000005` crash on Windows ARM64 and restoring accurate live cache telemetry in **Stats for Nerds**.
- **2×–4× Faster 4K P2P Startup (Multi-Peer Co-op Block Downloading):** Vendored `librqbit` now splits large head-of-line streaming pieces (`≥ 512 KiB`) across multiple peers in `1 MiB` batches with `1s` endgame hedging, strict deadlock-free lock ordering, co-prioritized tail metadata (`Cues`/`moov`), and duplicate-request filtering — cutting `20 GiB` `16 MiB`-piece startup from `33.9 s` → **`14.5 s`** live (`466 ms` tail seek, `0 ms` post-tail resume). Reverted Windows listener to `TcpOnly` to avoid `librqbit-utp` `os error 10054` dispatcher failures.
- **Massive Idle RAM Reduction (-58% Total Working Set):** Capped WebView2 GPU/JS/disk caches (`--force-gpu-mem-available-mb=64`, `--js-flags=--max-old-space-size=128`, `--disk-cache-size=10485760`), enabled `ICoreWebView2_19::SetMemoryUsageTargetLevel(Low)` when minimized/unfocused, removed full-surface `backdrop-filter: blur(32px)` and full-screen loading blurs, added `contentVisibility: "auto"` on Home shelves, and tuned TMDB backdrops to `w780` — dropping total idle Working Set from **`707 MiB` → `297 MiB`** (`~41 MiB` private Rust backend).
- **Pre-Release Stability & Security Audit:** Bumped addon stream timeout back to `15s` (so slower local companions never time out early), fixed UTF-8 slicing panic in `p2p.rs`, added concurrent torrent stream cap + `spawn_blocking` disk checks + disk-space guard for `AlreadyManaged` torrents, hardened `range_ring.rs` SSRF/redirect/206 validation and pin fast-path, stopped circuit breaker tripping on `404`/`400`, skipped caching incomplete stream results, and fixed player close/ghost-init edge cases.

</details>

<details>
<summary><strong>Previous release highlights (v4.3.0)</strong></summary>

- **In-Process 8-Worker Parallel 4K HTTP Range Proxy:** Remote non-HLS HTTP(S) 4K streams (including Continue Watching resumes) automatically flow through a bounded-RAM **`64 MiB`** ring buffer with **8 parallel `2 MiB` Range workers**, pinned **MKV head (`2 MiB`) + tail (`2–4 MiB`)** seek windows, **`seek_epoch` rapid-seek cancellation**, strict **`206` Range validation**, SSRF/HTTPS-downgrade redirect protection, `429`/`503` backoff, idle session reaping, and zero-buffer passthrough fallback when upstream doesn't support `Range`.
- **Zero Double-Buffering for Local Addons:** Loopback/RFC1918 `stremio://` addon links now normalize to `http://` cleanly, `localhost` canonicalizes to `127.0.0.1` at request time (no Windows IPv6 delay), `mpv` automatically shrinks to **`24 / 8 MiB / 10s`** behind local proxies instead of double-buffering, and ephemeral `/play/` / `/hls/` tokens are never stale-cached. Also sends `X-Veloce-Client: nuvio-rs` on loopback addons for seamless companion negotiation.
- **`4K Direct` Tab, Pinned Picks & Per-Addon Pills:** The title Sources picker now features a dedicated **`4K Direct`** tab, a pinned **`4K Direct Picks`** section above P2P lists (with full `Save ↓`, `External ↗`, and `Pack` parity), and one-click **Addons** filter pills with duplicate-name disambiguation. Deduplication runs **per-addon** so a faster addon never hides another addon's streams.
- **Faster, Safer 4K P2P:** Desktop peer limit raised to **120** (32 on Android TV), `4s`/`8s` dead-peer timeouts, UPnP TCP listener, **14** fallback trackers, **`1 MiB`** HTTP bridge chunks, **`150 / 50 MiB / 30s`** large-file buffer auto-bump (respecting explicit `LowMemory` mode), **persistent DHT ephemeral-port auto-retry + tracker-only fallback** (fixes Windows Hyper-V `os error 10013`), and a **Win32 free-disk-space preflight guard** before allocating huge 80–90 GB torrents.
- **Dead-Addon Circuit Breaker & Real Telemetry:** Stream fetch timeout tightened to **`6s`** with a per-addon circuit breaker (2 failures → 60s cooldown so dead addons stop delaying loads), two-tier RAM **`DashMap` SWR cache + singleflight coalescing** (respecting `Cache-Control: no-store`), fast `lavf` probing (`1 MiB` / `1.5s`), Windows `d3d11-flip=yes`, real `demuxer-cache-state` node telemetry, and `PlayerOverlay` proxy-session leak fixes.

</details>

<details>
<summary><strong>Previous release highlights (v4.2.0)</strong></summary>

- **Watched Library & Smart Continue Watching:** Titles reaching **90% completion** (or marked watched manually) automatically appear in **Library → Watched** with reversible 1-click toggles for movies, episodes, and full seasons. Home deduplicates Continue Watching to one card per show, adds `All · Movies · Series` filter pills, Hero resume labels (`Resume S1E3 · Xm left`), and a **Recently Watched** row.
- **Smoother, Faster Playback:** Opaque cinema loading curtain on Windows (zero wallpaper bleed before frame 1), fast-start & reconnect `libmpv` defaults, parallel metadata lookups, lower Android TV startup buffers (`1.2–1.8s`), and remembered volume per desktop profile.
- **Live Subtitle Size & Audio-Only Mode:** Resize subtitles live (`S / M / L / XL` + `− / +`) directly inside the player on both Windows and Android TV, or switch to **Audio-Only Mode** to blank the screen and stop video decoding while keeping audio & sleep timer running.
- **Smarter Stream Switching & Season Packs:** One-click **Try Next Source** on playback errors, subtle **Fallback Reason Chips** explaining why a stream switched, Android TV stream filter chips (`All · 4K · 1080p · Cached · Direct`), and **`⚡ Instant Pack` / `Pack`** badges for multi-episode season packs.
- **Downloads Overhaul & Starter Public Addons:** Live speed (`MB/s`), ETA, storage bar, **Pause All / Resume All / Clear Completed**, **Retry**, delete confirmation, and **Download Season** batch queueing — plus a one-click **Starter Public Addons** shelf.

</details>

---

<a id="features"></a>

## Features

| | Feature | What it actually does for you |
| :---: | --- | --- |
| 🎨 | **Apple TV–Style Browse** | Full-bleed spotlight hero, deduplicated Continue Watching, `All · Movies · Series` filters, **Top 10**, mood-based rows, "Because You Watched" picks, **Recently Watched**, and **Surprise Me**. |
| ✅ | **Auto-Watched Library** | Movies & episodes auto-move to **Library → Watched** at **90%** completion, with 1-click reversible **Mark as Watched** toggles for movies, episodes, and full seasons. |
| 🎬 | **Fast Native Playback** | Hardware-accelerated `libmpv` on Windows (opaque loading curtain, HDR/DV options, screenshots, mini-player PiP, picture tuning, remembered volume, Night Mode & Voice Boost) and Media3 + FFmpeg audio on Android TV. |
| 🎧 | **Audio-Only Mode** | One-tap toggle inside the player to pause video decoding and blank the screen for documentaries, concerts, or stand-up specials while keeping audio & sleep timer running. |
| 💬 | **Subtitles Done Right** | Live in-player **Text Size** (`S / M / L / XL` + `− / +`), clean color/box presets, **dual subtitles** (two languages at once), delay nudge (`G`/`H`), and **Smart Rewind** (auto-turns subtitles on for 15s when you jump back 10s). |
| ⚡ | **Parallel 4K Range Proxy** | Built-in 8-worker HTTP Range ring buffer (`64 MiB` cap, pinned MKV head/tail, rapid-seek cancellation) plus automatic zero-double-buffer `24 / 8 MiB` `mpv` tuning behind local addons. |
| 🔀 | **4K Direct & Addon Filters** | Dedicated **`4K Direct`** tab, pinned **`4K Direct Picks`**, per-addon filter pills, **`⚡ Instant Pack` / `Pack`** badges, one-click **Try Next Source**, and Fallback Reason Chips. |
| ⏭️ | **Skip Intros & Auto-Next** | One-click or automatic skipping for intros, recaps, and credits (IntroDB + AniSkip), plus seamless next-episode playback. |
| 💾 | **Downloads Overhaul** | Save direct HTTP/P2P streams or queue entire seasons with live speed (`MB/s`), ETA, storage bar, **Pause All / Resume All / Clear Completed**, **Retry**, and delete confirmation. |
| 🧩 | **Starter Public Addons** | Optional one-click shelf for official public metadata/subtitle/free-catalog addons (Cinemeta, OpenSubtitles v3, Public Domain Movies, WatchHub) — zero piracy addons — plus addon health badges, Copy URL & Edit URL. |
| 👥 | **Watch Party & Profiles** | Up to **6 separate profiles** with their own history, library, and subtitle settings — plus synced Watch Party rooms with live chat on LAN or a relay. |
| 📡 | **PC ↔ TV Handoff** | Beam an active stream (and exact timestamp) from Windows to Android TV or back over your home Wi-Fi. |
| 🙈 | **Spoiler Protection** | Optional toggle to blur episode thumbnails and hide descriptions until you've watched them. |
| 🔗 | **Trakt, Discord & Keys** | Two-way **Trakt** sync (device code login), **Discord Rich Presence**, **Windows media keys (SMTC)**, and **External Player** handoff (VLC, mpv, MPC-HC, Kodi, etc.). |
| ⚙️ | **Calm, Simple Settings** | Organized into 5 clear tabs (**General**, **Subtitles & Audio**, **Accounts & Profiles**, **About & Updates**, and a tucked-away **Advanced** section) so everyday options stay clutter-free. |

---

<a id="shortcuts"></a>

## Keyboard Shortcuts (Windows)

<details>
<summary><strong>Navigation & Player Controls (Click to expand)</strong></summary>

### Navigation
| Key | Action |
| --- | --- |
| `Ctrl+K` | Open instant search & quick commands |
| `/` | Jump to Search |
| `1` – `8` | Home · Discover · Calendar · Search · Library · Downloads · Addons · Settings |
| `Esc` | Close modal / Go back |

### Video Player
| Key | Action |
| --- | --- |
| `Space` (tap) | Play / Pause |
| `Space` (hold) | Temporary **2x speed** (release to return to normal) |
| `←` / `→` | Seek `-10s` / `+10s` (`←` triggers Smart Rewind subtitles if enabled) |
| `M` | Mute / Unmute |
| `F` | Fullscreen |
| `P` | Mini-Player (Picture-in-Picture) |
| `A` / `S` | Audio / Subtitles menu |
| `E` / `C` / `Q` | Episodes / Chapters / Switch Source |
| `G` / `H` | Subtitle delay `-0.1s` / `+0.1s` |
| `V` / `W` / `I` | Picture adjustments / Watch Party / Stats for Nerds |
| `F12` | Save screenshot to `Pictures\Nuvio` |
| `Enter` / `N` | Skip active intro / Play next episode |

</details>

---

<a id="faq"></a>

## FAQ

<details>
<summary><strong>Does Nuvio include free movies or shows?</strong></summary>

**No.** Nuvio is strictly a **media player shell**. It doesn't host media or include any streaming/piracy addons. You provide your own local files, WebDAV servers, or compatible addons that you're legally allowed to use.

</details>

<details>
<summary><strong>Is Nuvio free and open source?</strong></summary>

Yes — Nuvio is free, has no ads or tracking accounts, and is licensed under the MIT License.

</details>

<details>
<summary><strong>Why does Windows SmartScreen or Play Protect show a warning?</strong></summary>

We currently publish community builds without a paid code-signing certificate. On Windows, click **More info → Run anyway** (and verify against `SHA256SUMS.txt` if you'd like). On Android TV, Play Protect flags sideloaded debug-signed APKs by default.

</details>

<details>
<summary><strong>How do Watch Party & PC ↔ TV Handoff work?</strong></summary>

Both work out of the box on your home Wi-Fi (or Tailscale / ZeroTier). To host a Watch Party for friends over the open internet without port forwarding, enter any self-hosted `wss://` relay URL in **Settings → Advanced → Connections**.

</details>

<details>
<summary><strong>Where does Nuvio store my downloads, cache, and logs?</strong></summary>

- **Downloads:** `<app_data_dir>\downloads` (open anytime from **Downloads → Open Folder**)
- **Temporary streaming cache:** `<app_cache_dir>\torrents` (clear anytime from **Settings → About & Updates** or **Advanced**)
- **Logs:** `<app_data_dir>\logs` (accessible via **Settings → Advanced → Backup & Diagnostics**)

</details>

<details>
<summary><strong>Are updates automatic?</strong></summary>

You can check for new releases anytime in **Settings → About & Updates → Check for Updates**. When signing secrets are configured on a release, Nuvio supports signed in-app updates; otherwise it opens the matching GitHub Release download directly.

</details>

---

<a id="for-developers"></a>

## For Developers

<details>
<summary><strong>Architecture, Crate Layout & Build From Source (Click to expand)</strong></summary>

### Architecture

`nuvio-rs` keeps all business logic in UI-agnostic Rust crates, with thin native shells for Windows (`nuvio-tauri`) and Android TV (`nuvio-android-tv`).

```mermaid
flowchart LR
    UI["React 19 + TypeScript + Tailwind\n(apps/nuvio-tauri/src)"]
    IPC["Thin Tauri v2 IPC + SMTC + Discord RPC\n(apps/nuvio-tauri/src-tauri)"]
    TVUI["Compose for TV + Media3 + FFmpeg Audio\n(apps/nuvio-android-tv)"]
    JNI["16 KB ELF JNI Bridge + LAN /pair\n(crates/nuvio-mobile-ffi)"]

    CORE["crates/nuvio-core\nAddons · SWR Cache · Circuit Breaker · Scorer · Trakt · IntroDB/AniSkip"]
    STORAGE["crates/nuvio-storage\nSQLite WAL · FTS5 · Profiles · DPAPI · Backups"]
    ENGINE["crates/nuvio-engine\n8-Worker Range Proxy · librqbit (120 peers + DHT fallback + disk guard) · Bridge · Watch Party"]
    PLAYER["crates/nuvio-player\nlibmpv Config · Dynamic Proxy Buffers · Tracks/Chapters · Telemetry"]

    UI <-->|"Tauri IPC / events"| IPC
    TVUI <-->|"JNI async RPC / events"| JNI
    IPC --> CORE & STORAGE & ENGINE & PLAYER
    JNI --> CORE & STORAGE & ENGINE
```

### Build Windows Desktop (x64 or ARM64)

Prerequisites: **Rust (stable)**, **Node.js 22+**, **VS 2022/2026 Build Tools (MSVC + Windows SDK)**, and **7-Zip** (for extracting `libmpv` `.7z` archives).

```powershell
# 1. Fetch & verify pinned libmpv DLLs (SHA-256 + PE header check)
.\scripts\fetch-mpv.ps1 -CopyToDebug

# 2. Install frontend deps & run in dev
npm --prefix apps/nuvio-tauri install
npm --prefix apps/nuvio-tauri run tauri dev

# 3. Build NSIS installer
npm --prefix apps/nuvio-tauri run tauri:build:x64   # or tauri:build:arm64
```

### Build Android TV APK

Prerequisites: **JDK 17**, **Android SDK (API 35)**, **NDK r29 (`29.0.14206865`)**, `cargo-ndk`, and Rust targets `aarch64-linux-android` + `armv7-linux-androideabi`.

```powershell
$env:ANDROID_NDK_HOME = "$env:ANDROID_HOME\ndk\29.0.14206865"
cargo ndk -t arm64-v8a -t armeabi-v7a -P 26 -o apps/nuvio-android-tv/app/src/main/jniLibs build --release -p nuvio-mobile-ffi
Push-Location apps/nuvio-android-tv
.\gradlew.bat testDebugUnitTest assembleRelease
Pop-Location
```

### Verification Gate

```powershell
npm --prefix apps/nuvio-tauri run build
cargo check --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo tree -i ring
cargo tree -i aws-lc-sys
```

</details>

---

## Feedback & Contributing

Found a bug, glitch, or rough edge? [**Open an issue**](https://github.com/anshux1098/Nuvio-rs/issues/new/choose) using the Bug Report or Feature Request template — early feedback from real setups directly shapes the next release.

---

## License

Licensed under the **MIT License**. Built with Rust, Tauri v2, `libmpv`, React, Kotlin, Jetpack Compose for TV, and AndroidX Media3.

<p align="right">(<a href="#readme-top">back to top ↑</a>)</p>
