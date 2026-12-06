//! Windows / Unix Discord Rich Presence IPC client using pure-Rust named pipes.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nuvio_core::{
    build_handshake_payload, build_set_activity_payload, encode_ipc_frame, DiscordActivityInput,
    DISCORD_OPCODE_FRAME, DISCORD_OPCODE_HANDSHAKE,
};

struct PipeSession {
    client_id: String,
    #[cfg(windows)]
    stream: std::fs::File,
    #[cfg(unix)]
    stream: std::os::unix::net::UnixStream,
}

#[derive(Clone, Default)]
pub struct DiscordRpcController {
    session: Arc<Mutex<Option<PipeSession>>>,
    op_lock: Arc<tokio::sync::Mutex<()>>,
}

fn read_frame_response(stream: &mut impl Read) {
    let mut header = [0u8; 8];
    if stream.read_exact(&mut header).is_ok() {
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > 0 && len <= 64 * 1024 {
            let mut discard = vec![0u8; len];
            let _ = stream.read_exact(&mut discard);
        }
    }
}

#[cfg(windows)]
fn open_discord_pipe() -> Option<std::fs::File> {
    for idx in 0..10 {
        let pipe_path = format!(r"\\.\pipe\discord-ipc-{idx}");
        if let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&pipe_path)
        {
            return Some(file);
        }
    }
    None
}

#[cfg(unix)]
fn open_discord_pipe() -> Option<std::os::unix::net::UnixStream> {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .or_else(|| std::env::var_os("TMPDIR"))
        .unwrap_or_else(|| std::ffi::OsString::from("/tmp"));
    let base = std::path::PathBuf::from(runtime_dir);
    for idx in 0..10 {
        let sock = base.join(format!("discord-ipc-{idx}"));
        if let Ok(stream) = std::os::unix::net::UnixStream::connect(&sock) {
            return Some(stream);
        }
    }
    None
}

fn send_activity_sync(
    session_arc: &Mutex<Option<PipeSession>>,
    client_id: &str,
    activity: Option<&DiscordActivityInput>,
) {
    let clean_id = client_id.trim();
    if clean_id.is_empty() {
        return;
    }

    let Ok(mut guard) = session_arc.lock() else {
        return;
    };

    if guard
        .as_ref()
        .is_some_and(|s| s.client_id != clean_id)
    {
        *guard = None;
    }

    if guard.is_none() {
        if activity.is_none() {
            return;
        }
        let Some(mut stream) = open_discord_pipe() else {
            return;
        };
        let hs = build_handshake_payload(clean_id);
        let Ok(frame) = encode_ipc_frame(DISCORD_OPCODE_HANDSHAKE, &hs) else {
            return;
        };
        if stream.write_all(&frame).is_err() {
            return;
        }
        let _ = stream.flush();
        read_frame_response(&mut stream);
        *guard = Some(PipeSession {
            client_id: clean_id.to_string(),
            stream,
        });
    }

    let nonce_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let payload = build_set_activity_payload(
        std::process::id(),
        activity,
        &format!("nuvio-{nonce_ms}"),
    );
    let Ok(frame) = encode_ipc_frame(DISCORD_OPCODE_FRAME, &payload) else {
        return;
    };

    let mut failed = false;
    if let Some(ref mut active) = *guard {
        if active.stream.write_all(&frame).is_err() || active.stream.flush().is_err() {
            failed = true;
        } else {
            read_frame_response(&mut active.stream);
        }
    }
    if failed || activity.is_none() {
        *guard = None;
    }
}

impl DiscordRpcController {
    /// Updates or clears Discord Rich Presence strictly in call order without blocking UI/executor threads.
    pub fn update_async(&self, client_id: String, activity: Option<DiscordActivityInput>) {
        let controller = self.clone();
        tokio::spawn(async move {
            let _op = controller.op_lock.lock().await;
            let session = Arc::clone(&controller.session);
            let _ = tokio::time::timeout(
                Duration::from_secs(3),
                tokio::task::spawn_blocking(move || {
                    send_activity_sync(&session, &client_id, activity.as_ref());
                }),
            )
            .await;
        });
    }

    /// Clears active Discord Rich Presence and returns once finished or timed out.
    pub async fn clear_async(&self) {
        let _op = self.op_lock.lock().await;
        let session = Arc::clone(&self.session);
        let _ = tokio::time::timeout(
            Duration::from_millis(800),
            tokio::task::spawn_blocking(move || {
                let existing_id = session
                    .lock()
                    .ok()
                    .and_then(|guard| guard.as_ref().map(|s| s.client_id.clone()));
                if let Some(cid) = existing_id {
                    send_activity_sync(&session, &cid, None);
                }
            }),
        )
        .await;
    }

    /// Fires async Discord Rich Presence clear cleanly in background.
    pub fn clear(&self) {
        let controller = self.clone();
        tokio::spawn(async move {
            controller.clear_async().await;
        });
    }
}
