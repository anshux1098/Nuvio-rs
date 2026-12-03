# AGENTS.md — `nuvio-rs` Workspace Engineering Rules

These rules are mandatory for all contributors and AI coding agents working in `nuvio-rs`.

## 1. Crate Isolation & Architecture Boundaries
- **Zero UI or Tauri imports inside `crates/*`**: `crates/nuvio-core`, `crates/nuvio-storage`, `crates/nuvio-engine`, and `crates/nuvio-player` must never depend on `tauri`, `wry`, `tao`, `tauri-plugin-*`, or any frontend/GUI crate.
- **Thin IPC Adapter**: `apps/nuvio-tauri/src-tauri` must remain a thin IPC layer translating Tauri commands/events to calls into `crates/*`. Business logic, SQLite queries, addon HTTP calls, stream resolution, P2P orchestration, and player state belong in `crates/*`.

## 2. Concurrency & Runtime Discipline
- **All async I/O runs on Tokio**: Use `tokio` for network requests, HTTP bridge serving, torrent sessions, and async event loops.
- **Never block the UI thread**: Synchronous or blocking work (such as SQLite calls via `rusqlite`, filesystem I/O, or blocking FFI) must run inside `tokio::task::spawn_blocking` or dedicated worker threads, never on the Tauri UI/main thread or async executor worker threads.

## 3. Clean-Room Implementation Policy
- Use `../nuvio-ref/composeApp/src/commonMain` **only** to verify Stremio addon schemas, data flows, and UI structure.
- Write **clean-room Rust and TypeScript** — never copy-paste source files or translate code line-for-line from the reference implementation.

## 4. Phase Verification Gate
- Every phase **must** pass both of the following commands cleanly before completion:
  ```sh
  cargo check --workspace
  cargo test --workspace
  ```
- Frontend changes in `apps/nuvio-tauri` must also typecheck and build cleanly (`npm run build`).
