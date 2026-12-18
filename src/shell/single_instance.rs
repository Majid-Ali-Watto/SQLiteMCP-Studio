//! One running app per user: a second launch asks the running one to show its window and
//! exits, instead of starting another MCP server on the same port.

use super::paths::runtime_dir;
use super::Shell;
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

const SHOW: &[u8] = b"show\n";

fn socket_path() -> PathBuf {
    runtime_dir().join("sqlitemcp-studio.sock")
}

/// The running instance was told to show itself; this process should exit.
pub struct AlreadyRunning;

/// Becomes the single instance (`Some` listener), or tells the existing one to show its window.
/// `Ok(None)`: the socket cannot be created; the app runs without the guard.
pub fn claim() -> Result<Option<UnixListener>, AlreadyRunning> {
    let path = socket_path();
    if let Ok(mut stream) = UnixStream::connect(&path) {
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        if stream.write_all(SHOW).is_ok() {
            return Err(AlreadyRunning);
        }
    }
    // Nobody answers: a stale socket from a crashed run.
    let _ = std::fs::remove_file(&path);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match UnixListener::bind(&path) {
        Ok(listener) => Ok(Some(listener)),
        Err(e) => {
            eprintln!("Single-instance socket unavailable ({e}); continuing without it");
            Ok(None)
        }
    }
}

/// Shows the window whenever another launch knocks.
pub fn listen(listener: UnixListener, shell: Shell) {
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0u8; 16];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                if let Ok(n) = stream.read(&mut buf) {
                    if &buf[..n] == SHOW {
                        shell.show();
                    }
                }
            }
        })
        .map(|_| ())
        .unwrap_or_else(|e| eprintln!("Cannot start single-instance listener: {e}"));
}

/// Removes the socket on exit so the next launch does not try to talk to it.
pub fn release() {
    let _ = std::fs::remove_file(socket_path());
}
