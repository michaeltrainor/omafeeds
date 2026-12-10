use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

const MAX_IPC_LINE_BYTES: usize = 4096;
const CLIENT_TIMEOUT: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum IpcCommand {
    OpenArticle { article_id: i64 },
    OpenNav { nav: String },
    Focus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl IpcResponse {
    pub fn ok() -> Self {
        Self {
            ok: true,
            error: None,
        }
    }

    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(msg.into()),
        }
    }
}

/// Returns the default per-user Unix domain socket path for single-instance IPC.
pub fn default_socket_path() -> PathBuf {
    if let Ok(runtime_dir) = std::env::var("XDG_RUNTIME_DIR") {
        let trimmed = runtime_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("omafeeds.sock");
        }
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    PathBuf::from(format!("/tmp/omafeeds-{user}.sock"))
}

/// Attempts to deliver an IPC command to an already-running Omafeeds instance.
/// Returns `true` if the running instance accepted and acknowledged the command.
pub fn try_send_to_running_instance(cmd: &IpcCommand) -> bool {
    try_send_to_socket(&default_socket_path(), cmd)
}

/// Attempts to deliver an IPC command to a specific Unix socket path.
pub fn try_send_to_socket(path: &Path, cmd: &IpcCommand) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));

    let Ok(mut payload) = serde_json::to_string(cmd) else {
        return false;
    };
    payload.push('\n');
    if stream.write_all(payload.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return false;
    }
    serde_json::from_str::<IpcResponse>(line.trim())
        .map(|r| r.ok)
        .unwrap_or(false)
}

/// RAII guard that stops the IPC listener thread and removes the socket file on drop.
pub struct IpcServerGuard {
    socket_path: PathBuf,
    shutdown: Arc<AtomicBool>,
}

impl Drop for IpcServerGuard {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        // Wake up the blocking accept() call if the listener is still waiting.
        let _ = UnixStream::connect(&self.socket_path);
        let _ = fs::remove_file(&self.socket_path);
    }
}

/// Starts the single-instance Unix socket server at the default socket path.
pub fn spawn_ipc_server(tx: mpsc::Sender<IpcCommand>) -> Result<IpcServerGuard> {
    spawn_ipc_server_at(default_socket_path(), tx)
}

/// Starts a Unix socket IPC server at `socket_path`, removing any stale socket file first.
pub fn spawn_ipc_server_at(
    socket_path: PathBuf,
    tx: mpsc::Sender<IpcCommand>,
) -> Result<IpcServerGuard> {
    if let Some(parent) = socket_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("creating IPC socket directory {}", parent.display()))?;
    }

    if socket_path.exists() {
        // If another live instance is listening, do not hijack its socket.
        if UnixStream::connect(&socket_path).is_ok() {
            anyhow::bail!(
                "another Omafeeds instance is already listening on {}",
                socket_path.display()
            );
        }
        let _ = fs::remove_file(&socket_path);
    }

    let listener = UnixListener::bind(&socket_path)
        .with_context(|| format!("binding IPC socket at {}", socket_path.display()))?;
    let _ = fs::set_permissions(&socket_path, fs::Permissions::from_mode(0o600));

    let shutdown = Arc::new(AtomicBool::new(false));
    let shutdown_bg = shutdown.clone();
    let path_for_log = socket_path.clone();

    thread::Builder::new()
        .name("omafeeds-ipc".into())
        .spawn(move || {
            for stream_res in listener.incoming() {
                if shutdown_bg.load(Ordering::SeqCst) {
                    break;
                }
                match stream_res {
                    Ok(stream) => handle_client(stream, &tx),
                    Err(err) => {
                        log::warn!(
                            "IPC accept error on {}: {err}",
                            path_for_log.display()
                        );
                    }
                }
            }
        })
        .context("spawning IPC listener thread")?;

    Ok(IpcServerGuard {
        socket_path,
        shutdown,
    })
}

fn handle_client(mut stream: UnixStream, tx: &mpsc::Sender<IpcCommand>) {
    let _ = stream.set_read_timeout(Some(CLIENT_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_TIMEOUT));

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    while raw.len() < MAX_IPC_LINE_BYTES {
        match std::io::Read::read(&mut reader, &mut byte) {
            Ok(0) => break,
            Ok(_) => {
                if byte[0] == b'\n' {
                    break;
                }
                raw.push(byte[0]);
            }
            Err(_) => return,
        }
    }

    if raw.is_empty() {
        return;
    }

    let response = match std::str::from_utf8(&raw)
        .ok()
        .and_then(|s| serde_json::from_str::<IpcCommand>(s.trim()).ok())
    {
        Some(cmd) => {
            if tx.send(cmd).is_ok() {
                IpcResponse::ok()
            } else {
                IpcResponse::err("application channel closed")
            }
        }
        None => IpcResponse::err("invalid IPC command"),
    };

    if let Ok(mut out) = serde_json::to_string(&response) {
        out.push('\n');
        let _ = stream.write_all(out.as_bytes());
        let _ = stream.flush();
    }
}
