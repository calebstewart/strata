//! hyprsunset's socket: `$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/
//! .hyprsunset.sock`, or `$XDG_RUNTIME_DIR/hypr/.hyprsunset.sock` when it
//! was started without the signature. One request a connection: a line
//! such as `temperature 4000`, `identity` or `identity get`, answered with
//! `ok`, a value, or an error message.

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use crate::hypr::Locator;

/// How long a request may take, connecting included.
const TIMEOUT: Duration = Duration::from_secs(2);

pub type Reply<'a> = Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;

/// Sends hyprsunset a request (its socket in the daemon, a fake in tests).
pub trait Sunset: Send + Sync {
    fn request(&self, line: String) -> Reply<'_>;
}

pub struct Socket;

fn candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(dir) = Locator::Env.dir() {
        out.push(dir.join(".hyprsunset.sock"));
    }
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        out.push(PathBuf::from(runtime).join("hypr/.hyprsunset.sock"));
    }
    out
}

async fn ask(line: String) -> Result<String, String> {
    let mut last = "hyprsunset is not running".to_owned();
    for path in candidates() {
        let mut stream = match UnixStream::connect(&path).await {
            Ok(s) => s,
            Err(err) => {
                if path.exists() {
                    last = format!("cannot reach hyprsunset at {}: {err}", path.display());
                }
                continue;
            }
        };
        stream
            .write_all(line.as_bytes())
            .await
            .map_err(|e| format!("cannot write to hyprsunset: {e}"))?;
        // hyprsunset answers with one write and keeps the connection open
        // for another request, so read once rather than to the end.
        let mut buf = vec![0u8; 1024];
        let n = stream
            .read(&mut buf)
            .await
            .map_err(|e| format!("cannot read from hyprsunset: {e}"))?;
        return Ok(String::from_utf8_lossy(&buf[..n]).trim().to_owned());
    }
    Err(last)
}

impl Sunset for Socket {
    fn request(&self, line: String) -> Reply<'_> {
        Box::pin(async move {
            tokio::time::timeout(TIMEOUT, ask(line))
                .await
                .unwrap_or_else(|_| Err("hyprsunset did not answer".into()))
        })
    }
}
