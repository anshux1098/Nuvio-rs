//! Rotating daily file logging, panic hook capture, and diagnostics helpers.

use std::fs::{create_dir_all, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use nuvio_player::{GraphicsProfile, HwdecMode};
use serde::{Deserialize, Serialize};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;

/// Maximum number of daily rotating log files retained in `<app_data_dir>/logs`.
pub const MAX_LOG_FILES: usize = 5;

/// Initializes daily rotating tracing logs (`<log_dir>/nuvio.<YYYY-MM-DD>.log`, keeping 5 files).
pub fn init_logging(log_dir: &Path) -> Result<WorkerGuard, String> {
    create_dir_all(log_dir)
        .map_err(|e| format!("failed to create log directory {}: {e}", log_dir.display()))?;

    let appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("nuvio")
        .filename_suffix("log")
        .max_log_files(MAX_LOG_FILES)
        .build(log_dir)
        .map_err(|e| format!("failed to initialize rolling log appender: {e}"))?;

    let (non_blocking, guard) = tracing_appender::non_blocking(appender);
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,librqbit=warn,hyper=warn"));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(non_blocking)
        .with_ansi(false)
        .try_init();

    Ok(guard)
}

/// Installs a global panic hook that records panic details to the tracing log and panic file.
pub fn install_panic_hook(log_dir: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown>".to_string());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "<non-string panic payload>".to_string()
        };

        let message = format!("PANIC at {location}: {payload}");
        tracing::error!("{message}");

        if create_dir_all(&log_dir).is_ok() {
            let panic_path = log_dir.join("nuvio-panic.log");
            if let Ok(mut file) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(panic_path)
            {
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let _ = writeln!(file, "[{ts}] {message}");
            }
        }

        previous(info);
    }));
}

/// Diagnostic snapshot exposed to the Settings -> Diagnostics UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiagnosticsSummary {
    pub app_version: String,
    pub target_arch: String,
    pub target_os: String,
    pub graphics_profile: GraphicsProfile,
    pub hwdec_mode: HwdecMode,
    pub log_dir: String,
    pub cache_dir: String,
    pub cache_size_bytes: u64,
}

/// Opens a local directory in the OS file manager without invoking a shell.
pub fn open_directory(dir: &Path) -> Result<(), String> {
    create_dir_all(dir)
        .map_err(|e| format!("failed to prepare directory {}: {e}", dir.display()))?;

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(dir)
            .spawn()
            .map_err(|e| format!("failed to open {}: {e}", dir.display()))?;
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = dir;
        Err("Open directory is only supported on Windows".to_string())
    }
}
