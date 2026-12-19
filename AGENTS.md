# AGENTS.md — `nuvio-rs` Workspace Engineering Rules

These rules are mandatory for all contributors and AI coding agents working in `nuvio-rs`.

## 1. Crate Isolation & Architecture Boundaries
- **Zero desktop UI or Tauri imports inside `crates/*`**: `crates/nuvio-core`, `crates/nuvio-storage`, `crates/nuvio-engine`, `crates/nuvio-player`, `crates/nuvio-mobile-ffi`, and vendored patches under `crates/vendor/` (e.g., `crates/vendor/librqbit-sha1-wrapper`) must never depend on `tauri`, `wry`, `tao`, `tauri-plugin-*`, or any frontend/GUI crate.
- **Thin Platform Adapters**: `apps/nuvio-tauri/src-tauri` (desktop Tauri IPC) and `apps/nuvio-android-tv` (Android TV app consuming `crates/nuvio-mobile-ffi` via JNI) must remain thin adapter layers over `crates/*`. Business logic, SQLite queries, addon HTTP calls, stream resolution, P2P orchestration, and player state belong in `crates/*`.

## 2. Concurrency & Runtime Discipline
- **All async I/O runs on Tokio**: Use `tokio` for network requests, HTTP bridge serving, torrent sessions, and async event loops.
- **Never block the UI thread**: Synchronous or blocking work (such as SQLite calls via `rusqlite`, filesystem I/O, or blocking FFI) must run inside `tokio::task::spawn_blocking` or dedicated worker threads, never on the Tauri UI/main thread, Android main thread, or async executor worker threads.

## 3. Clean-Room Implementation Policy
- Use external Stremio addon protocol specifications or reference implementations **only** to verify Stremio addon schemas, data flows, and UI structure — do not assume any local sibling path exists.
- Write **clean-room Rust, TypeScript, and Kotlin** — never copy-paste source files or translate code line-for-line from any reference implementation.

## 4. Phase Verification Gate
- Every phase **must** pass all of the following Rust commands cleanly before completion:
  ```sh
  cargo check --workspace
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  ```
- Frontend changes in `apps/nuvio-tauri` must also typecheck and build cleanly (`npm --prefix apps/nuvio-tauri run build`).
- Android TV or `nuvio-mobile-ffi` changes must also pass Gradle verification in `apps/nuvio-android-tv`:
  ```sh
  ./gradlew testDebugUnitTest assembleDebug --no-daemon
  ```
