// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-ipc: Unix-socket, length-prefixed JSON IPC between Markhor components.
//!
//! Wire format: u32 little-endian length followed by that many bytes of
//! UTF-8 JSON. One request -> one response per connection (request/response
//! is all the shell needs; components keep no cross-request state on a
//! connection).

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

pub fn socket_path(component: &str) -> PathBuf {
    let mut p = markhor_core::runtime_dir();
    p.push(format!("{}.sock", component));
    p
}

pub fn write_frame(stream: &mut UnixStream, value: &serde_json::Value) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(value).unwrap_or_default();
    stream.write_all(&(bytes.len() as u32).to_le_bytes())?;
    stream.write_all(&bytes)?;
    stream.flush()
}

pub fn read_frame(stream: &mut UnixStream) -> std::io::Result<serde_json::Value> {
    let mut len = [0u8; 4];
    stream.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > 16 * 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "frame too large",
        ));
    }
    let mut buf = vec![0u8; n];
    stream.read_exact(&mut buf)?;
    serde_json::from_slice(&buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))
}

/// One-shot client call: connect, send `request`, return the response.
pub fn call(component: &str, request: &serde_json::Value) -> std::io::Result<serde_json::Value> {
    let path = socket_path(component);
    let mut stream = UnixStream::connect(&path)?;
    write_frame(&mut stream, request)?;
    read_frame(&mut stream)
}

/// Bind a component socket and serve forever on the calling thread.
/// `handler` maps a request JSON to a response JSON.
pub fn serve<F>(component: &str, handler: F) -> std::io::Result<()>
where
    F: Fn(serde_json::Value) -> serde_json::Value + Send + Sync + 'static,
{
    let path = socket_path(component);
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    let handler = std::sync::Arc::new(handler);
    for stream in listener.incoming() {
        match stream {
            Ok(mut s) => {
                let h = handler.clone();
                std::thread::spawn(move || {
                    if let Ok(req) = read_frame(&mut s) {
                        let resp = h(req);
                        let _ = write_frame(&mut s, &resp);
                    }
                });
            }
            // Never busy-spin on a broken listener (e.g.
            // EMFILE): back off briefly before retrying.
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    Ok(())
}

/// Spawn `serve` on a background thread (components embed their IPC server).
pub fn serve_background<F>(component: &str, handler: F)
where
    F: Fn(serde_json::Value) -> serde_json::Value + Send + Sync + 'static,
{
    let name = component.to_string();
    std::thread::spawn(move || {
        if let Err(e) = serve(&name, handler) {
            markhor_core::log("markhor-ipc", &format!("serve {} failed: {}", name, e));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_roundtrip_via_socketpair() {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        let v = serde_json::json!({"cmd": "ping", "n": 42});
        write_frame(&mut a, &v).unwrap();
        let got = read_frame(&mut b).unwrap();
        assert_eq!(got, v);
    }

    #[test]
    fn oversized_frame_rejected() {
        let (mut a, mut b) = UnixStream::pair().unwrap();
        a.write_all(&u32::MAX.to_le_bytes()).unwrap();
        assert!(read_frame(&mut b).is_err());
    }
}
