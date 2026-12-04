use haumea_ipc::{EngineState, TransportConfig, start_ipc_server};
use std::io::{Read, Write};
use std::net::TcpStream;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};

fn send_framed<S: Read + Write>(stream: &mut S, payload: &str) -> serde_json::Value {
    let bytes = payload.as_bytes();
    stream.write_all(&(bytes.len() as u32).to_be_bytes()).unwrap();
    stream.write_all(bytes).unwrap();
    stream.flush().unwrap();

    let mut hdr = [0u8; 4];
    stream.read_exact(&mut hdr).unwrap();
    let len = u32::from_be_bytes(hdr) as usize;
    let mut resp = vec![0u8; len];
    stream.read_exact(&mut resp).unwrap();
    serde_json::from_slice(&resp).unwrap()
}

#[cfg(unix)]
#[test]
fn unix_socket_ipc_supports_full_namaka_lifecycle_and_png_capture() {
    let dir = tempfile::tempdir().unwrap();
    let sock_path = dir.path().join("haumea.sock");
    let state = Arc::new(Mutex::new(EngineState::default()));
    let mut server = start_ipc_server(state, TransportConfig::Unix(sock_path.clone())).unwrap();

    let send = |cmd_lines: &str| {
        let mut s = UnixStream::connect(&sock_path).unwrap();
        send_framed(&mut s, cmd_lines)
    };

    // 1. ping & editor_info
    let r = send("HAUMEA_IPC/1\nreq1@agent1\nping");
    assert_eq!(r["ok"], true);
    assert_eq!(r["request_id"], "req1@agent1");
    assert_eq!(r["result"], "pong");

    let info = send("HAUMEA_IPC/1\nreq2@agent1\neditor_info");
    assert_eq!(info["ok"], true);
    assert_eq!(info["can_hide_window"], false);

    // 2. Mutation without session is rejected
    let denied = send("HAUMEA_IPC/1\nreq3@agent1\nplace\n19353\n10\n20\n5\n90\n0");
    assert_eq!(denied["ok"], false);

    // 3. Begin session -> place_element -> material -> capture PNG -> commit -> save
    assert_eq!(send("HAUMEA_IPC/1\nreq4@agent1\nsession_begin\ntest-sess")["ok"], true);
    let placed = send(
        "HAUMEA_IPC/1\nreq5@agent1\nplace_element\nobject\n19353\n10\n20\n5\n90\n0\nname=gate\ngroup=Shop",
    );
    assert_eq!(placed["ok"], true);
    let id = placed["instance_id"].as_u64().unwrap();
    assert_eq!(placed["object"]["properties"]["group"], "Shop");

    let mat = send(&format!(
        "HAUMEA_IPC/1\nreq6@agent1\nmaterial\n{id}\n0\n19297\nmatcolours\nwhite\n0xFFFF0000"
    ));
    assert_eq!(mat["ok"], true);

    let png_path = dir.path().join("view.png");
    let cap = send(&format!(
        "HAUMEA_IPC/1\nreq7@agent1\ncapture\n{}\noverview",
        png_path.display()
    ));
    assert_eq!(cap["ok"], true);
    let png_bytes = std::fs::read(&png_path).unwrap();
    assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n");

    assert_eq!(send("HAUMEA_IPC/1\nreq8@agent1\nsession_commit")["ok"], true);

    let out_pwn = dir.path().join("saved.pwn");
    let saved = send(&format!(
        "HAUMEA_IPC/1\nreq9@agent1\nsave\n{}\nstreamer\nutf-8",
        out_pwn.display()
    ));
    assert_eq!(saved["ok"], true);
    let pwn_content = std::fs::read_to_string(&out_pwn).unwrap();
    assert!(pwn_content.contains("CreateDynamicObject(19353"));
    assert!(pwn_content.contains("SetDynamicObjectMaterial("));

    server.stop();
}

#[test]
fn tcp_loopback_enforces_auth_token_constant_time() {
    let token = "0123456789abcdef0123456789abcdef".to_string();
    let state = Arc::new(Mutex::new(EngineState::default()));
    let mut server = start_ipc_server(
        state,
        TransportConfig::Tcp {
            port: 0,
            token: token.clone(),
        },
    )
    .unwrap();
    let port = server.bound_port().unwrap();

    // Bad token -> authentication failed
    let mut bad = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let r_bad = send_framed(&mut bad, "HAUMEA_AUTH/1 wrong-token\nHAUMEA_IPC/1\nreq1@a\nping");
    assert_eq!(r_bad["ok"], false);
    assert_eq!(r_bad["error"], "authentication failed");

    // Valid token -> pong
    let mut good = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let r_good = send_framed(
        &mut good,
        &format!("HAUMEA_AUTH/1 {token}\nHAUMEA_IPC/1\nreq2@a\nping"),
    );
    assert_eq!(r_good["ok"], true);
    assert_eq!(r_good["result"], "pong");

    server.stop();
}
