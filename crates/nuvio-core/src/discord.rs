//! Pure-Rust Discord Rich Presence (IPC) frame encoding and activity payload builders.
//!
//! OS pipe/socket transport lives in `apps/nuvio-tauri` so `nuvio-core` stays platform-agnostic.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Standard Discord IPC wire opcodes.
pub const DISCORD_OPCODE_HANDSHAKE: u32 = 0;
pub const DISCORD_OPCODE_FRAME: u32 = 1;
pub const DISCORD_OPCODE_CLOSE: u32 = 2;

/// Built-in fallback Discord Application ID for Nuvio Desktop Rich Presence.
pub const DEFAULT_DISCORD_CLIENT_ID: &str = "1315946738022027274";

/// Playback activity metadata rendered in Discord Rich Presence (`Watching ...`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DiscordActivityInput {
    pub details: String,
    pub state: Option<String>,
    pub large_image: Option<String>,
    pub large_text: Option<String>,
    pub start_epoch_sec: Option<i64>,
    pub end_epoch_sec: Option<i64>,
}

/// Encodes a binary Discord IPC frame (`[u32 LE opcode][u32 LE len][utf-8 payload]`).
pub fn encode_ipc_frame(opcode: u32, payload: &Value) -> Result<Vec<u8>, serde_json::Error> {
    let body = serde_json::to_vec(payload)?;
    let mut buf = Vec::with_capacity(8 + body.len());
    buf.extend_from_slice(&opcode.to_le_bytes());
    buf.extend_from_slice(&(body.len() as u32).to_le_bytes());
    buf.extend_from_slice(&body);
    Ok(buf)
}

/// Builds the Discord IPC v1 handshake payload.
pub fn build_handshake_payload(client_id: &str) -> Value {
    json!({
        "v": 1,
        "client_id": client_id.trim(),
    })
}

/// Builds a `SET_ACTIVITY` Discord IPC command payload (`activity: None` clears presence).
pub fn build_set_activity_payload(
    pid: u32,
    activity: Option<&DiscordActivityInput>,
    nonce: &str,
) -> Value {
    let activity_json = match activity {
        Some(act) => {
            let mut obj = serde_json::Map::new();
            // ActivityType::Watching = 3
            obj.insert("type".to_string(), json!(3));
            let details = act.details.trim();
            if !details.is_empty() {
                obj.insert("details".to_string(), json!(details));
            }
            if let Some(st) = act.state.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("state".to_string(), json!(st));
            }
            if let (Some(start), Some(end)) = (act.start_epoch_sec, act.end_epoch_sec) {
                if end > start {
                    obj.insert(
                        "timestamps".to_string(),
                        json!({
                            "start": start,
                            "end": end,
                        }),
                    );
                }
            } else if let Some(start) = act.start_epoch_sec {
                obj.insert("timestamps".to_string(), json!({ "start": start }));
            }

            let mut assets = serde_json::Map::new();
            if let Some(img) = act
                .large_image
                .as_deref()
                .map(str::trim)
                .filter(|s| s.starts_with("https://") || s.starts_with("http://"))
            {
                assets.insert("large_image".to_string(), json!(img));
            }
            if let Some(txt) = act
                .large_text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                assets.insert("large_text".to_string(), json!(txt));
            }
            if !assets.is_empty() {
                obj.insert("assets".to_string(), Value::Object(assets));
            }
            Value::Object(obj)
        }
        None => Value::Null,
    };

    json!({
        "cmd": "SET_ACTIVITY",
        "args": {
            "pid": pid,
            "activity": activity_json,
        },
        "nonce": nonce,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        build_handshake_payload, build_set_activity_payload, encode_ipc_frame,
        DiscordActivityInput, DISCORD_OPCODE_FRAME, DISCORD_OPCODE_HANDSHAKE,
    };

    #[test]
    fn encodes_handshake_and_watching_activity_frames() {
        let hs = build_handshake_payload("123456");
        let hs_frame = encode_ipc_frame(DISCORD_OPCODE_HANDSHAKE, &hs).unwrap();
        assert_eq!(u32::from_le_bytes(hs_frame[0..4].try_into().unwrap()), 0);
        let len = u32::from_le_bytes(hs_frame[4..8].try_into().unwrap()) as usize;
        assert_eq!(hs_frame.len(), 8 + len);

        let payload = build_set_activity_payload(
            4242,
            Some(&DiscordActivityInput {
                details: "Severance".into(),
                state: Some("S02E01 · Hello, Ms. Cobel".into()),
                large_image: Some("https://images.metahub.space/poster/medium/tt11280740/img".into()),
                large_text: Some("Nuvio Desktop".into()),
                start_epoch_sec: Some(1_700_000_000),
                end_epoch_sec: Some(1_700_003_000),
            }),
            "nonce-1",
        );
        assert_eq!(payload["cmd"], "SET_ACTIVITY");
        assert_eq!(payload["args"]["activity"]["type"], 3);
        assert_eq!(payload["args"]["activity"]["details"], "Severance");
        let frame = encode_ipc_frame(DISCORD_OPCODE_FRAME, &payload).unwrap();
        assert_eq!(u32::from_le_bytes(frame[0..4].try_into().unwrap()), 1);

        let cleared = build_set_activity_payload(4242, None, "nonce-2");
        assert!(cleared["args"]["activity"].is_null());
    }
}
