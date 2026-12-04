use crate::dispatch::handle_command;
use crate::state::EngineState;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_REQUEST_BYTES: usize = 1_048_576;
pub const MAX_RESPONSE_BYTES: usize = 4_194_304;

#[derive(Debug, Clone)]
pub enum TransportConfig {
    Unix(PathBuf),
    Tcp { port: u16, token: String },
}

pub struct IpcServerHandle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    socket_path: Option<PathBuf>,
    bound_port: Option<u16>,
}

impl IpcServerHandle {
    pub fn bound_port(&self) -> Option<u16> {
        self.bound_port
    }

    pub fn socket_path(&self) -> Option<&PathBuf> {
        self.socket_path.as_ref()
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Poke listener to unblock accept if needed
        if let Some(port) = self.bound_port {
            let _ = TcpStream::connect(("127.0.0.1", port));
        }
        #[cfg(unix)]
        if let Some(ref p) = self.socket_path {
            let _ = UnixStream::connect(p);
        }
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
        if let Some(ref p) = self.socket_path {
            let _ = fs::remove_file(p);
        }
    }
}

impl Drop for IpcServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn default_unix_socket_path() -> PathBuf {
    if let Ok(custom) = std::env::var("HAUMEA_ENGINE_SOCKET")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".cache").join("haumea-agent.sock")
}

pub fn start_ipc_server(
    state: Arc<Mutex<EngineState>>,
    config: TransportConfig,
) -> io::Result<IpcServerHandle> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    match config {
        TransportConfig::Unix(path) => {
            #[cfg(unix)]
            {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let _ = fs::remove_file(&path);
                let listener = UnixListener::bind(&path)?;
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
                listener.set_nonblocking(true)?;
                if let Ok(mut g) = state.lock() {
                    g.transport_name = "unix-stream-framed-v1".into();
                }

                let join = thread::spawn(move || {
                    while !stop_flag.load(Ordering::SeqCst) {
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                let _ = stream.set_nonblocking(false);
                                let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                                let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                                let _ = serve_stream(&mut stream, &state, None);
                            }
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                                thread::sleep(Duration::from_millis(10));
                            }
                            Err(_) => break,
                        }
                    }
                });

                Ok(IpcServerHandle {
                    stop,
                    join: Some(join),
                    socket_path: Some(path),
                    bound_port: None,
                })
            }
            #[cfg(not(unix))]
            {
                let _ = path;
                Err(io::Error::new(
                    io::ErrorKind::Unsupported,
                    "AF_UNIX sockets require Unix",
                ))
            }
        }
        TransportConfig::Tcp { port, token } => {
            let listener = TcpListener::bind(("127.0.0.1", port))?;
            let bound_port = listener.local_addr()?.port();
            listener.set_nonblocking(true)?;
            if let Ok(mut g) = state.lock() {
                g.transport_name = "tcp-loopback-auth-framed-v1".into();
            }

            let join = thread::spawn(move || {
                while !stop_flag.load(Ordering::SeqCst) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
                            let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                            let _ = serve_stream(&mut stream, &state, Some(token.as_str()));
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });

            Ok(IpcServerHandle {
                stop,
                join: Some(join),
                socket_path: None,
                bound_port: Some(bound_port),
            })
        }
    }
}

fn serve_stream<S: Read + Write>(
    stream: &mut S,
    state: &Arc<Mutex<EngineState>>,
    required_token: Option<&str>,
) -> io::Result<()> {
    let mut header = [0u8; 4];
    stream.read_exact(&mut header)?;
    let size = u32::from_be_bytes(header) as usize;
    if size == 0 || size > MAX_REQUEST_BYTES {
        return Ok(());
    }
    let mut payload = vec![0u8; size];
    stream.read_exact(&mut payload)?;

    let text = String::from_utf8_lossy(&payload);
    let response_json = process_request_text(&text, state, required_token);
    let mut response_bytes = serde_json::to_vec(&response_json).unwrap_or_else(|_| {
        b"{\"protocol_version\":1,\"scene_revision\":0,\"request_id\":\"unknown\",\"ok\":false,\"error\":\"serialization failure\"}".to_vec()
    });
    response_bytes.push(b'\n');

    if response_bytes.len() > MAX_RESPONSE_BYTES {
        let fallback = serde_json::json!({
            "protocol_version": PROTOCOL_VERSION,
            "scene_revision": 0,
            "request_id": response_json.get("request_id").and_then(|v| v.as_str()).unwrap_or("unknown"),
            "ok": false,
            "error": "response exceeds 4 MiB framing limit",
        });
        response_bytes = serde_json::to_vec(&fallback).unwrap_or_default();
        response_bytes.push(b'\n');
    }

    let len = (response_bytes.len() as u32).to_be_bytes();
    stream.write_all(&len)?;
    stream.write_all(&response_bytes)?;
    stream.flush()
}

pub fn process_request_text(
    text: &str,
    state: &Arc<Mutex<EngineState>>,
    required_token: Option<&str>,
) -> serde_json::Value {
    let mut lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();

    if let Some(expected) = required_token {
        let auth_ok = lines
            .first()
            .and_then(|l| l.strip_prefix("HAUMEA_AUTH/1 "))
            .is_some_and(|tok| constant_time_eq(tok.as_bytes(), expected.as_bytes()));
        if !auth_ok {
            let rev = state.lock().map(|g| g.scene_revision).unwrap_or(0);
            return serde_json::json!({
                "protocol_version": PROTOCOL_VERSION,
                "scene_revision": rev,
                "request_id": "unknown",
                "ok": false,
                "error": "authentication failed",
            });
        }
        lines.remove(0);
    }

    if lines.first().copied() != Some("HAUMEA_IPC/1") {
        let rev = state.lock().map(|g| g.scene_revision).unwrap_or(0);
        return serde_json::json!({
            "protocol_version": PROTOCOL_VERSION,
            "scene_revision": rev,
            "request_id": "unknown",
            "ok": false,
            "error": "expected HAUMEA_IPC/1 header",
        });
    }

    if lines.len() < 3 {
        let rev = state.lock().map(|g| g.scene_revision).unwrap_or(0);
        return serde_json::json!({
            "protocol_version": PROTOCOL_VERSION,
            "scene_revision": rev,
            "request_id": lines.get(1).copied().unwrap_or("unknown"),
            "ok": false,
            "error": "incomplete IPC request",
        });
    }

    let request_id = lines[1];
    let command = lines[2];
    let fields = &lines[3..];
    let agent = request_id
        .split_once('@')
        .map(|(_, a)| a)
        .unwrap_or("");

    let Ok(mut guard) = state.lock() else {
        return serde_json::json!({
            "protocol_version": PROTOCOL_VERSION,
            "scene_revision": 0,
            "request_id": request_id,
            "ok": false,
            "error": "engine state lock poisoned",
        });
    };

    handle_command(&mut guard, request_id, agent, command, fields)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Decodes backslash-escaped agent text fields (`\\`, `\n`, `\r`, `\t`, `\xHH`).
pub fn decode_agent_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'\\' => {
                    out.push('\\');
                    i += 2;
                    continue;
                }
                b'n' => {
                    out.push('\n');
                    i += 2;
                    continue;
                }
                b'r' => {
                    out.push('\r');
                    i += 2;
                    continue;
                }
                b't' => {
                    out.push('\t');
                    i += 2;
                    continue;
                }
                b'x' if i + 3 < bytes.len() => {
                    if let Ok(hex) = std::str::from_utf8(&bytes[i + 2..i + 4])
                        && let Ok(val) = u8::from_str_radix(hex, 16)
                    {
                        out.push(val as char);
                        i += 4;
                        continue;
                    }
                }
                _ => {}
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
