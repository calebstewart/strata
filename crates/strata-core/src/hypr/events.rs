//! The event socket (`.socket2.sock`): one `EVENT>>DATA` line per event.
//!
//! [`run`] keeps a connection open for the daemon's lifetime, reconnecting
//! when Hyprland is not (yet) there, and reports both events and the
//! connection state, since losing the socket usually means the compositor is
//! going away (see the terminal removal grace period in `project`).

use std::time::Duration;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

use super::Locator;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub data: String,
}

impl Event {
    pub fn parse(line: &str) -> Option<Self> {
        let (name, data) = line.split_once(">>")?;
        Some(Self {
            name: name.to_owned(),
            data: data.to_owned(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    Connected,
    Event(Event),
    Disconnected,
}

const RETRY: Duration = Duration::from_secs(1);

/// Streams Hyprland events into `tx` until the receiver goes away.
pub async fn run(locator: Locator, tx: mpsc::Sender<Signal>) {
    let mut logged_failure = false;
    loop {
        let stream = match locator.dir() {
            Ok(dir) => UnixStream::connect(dir.join(".socket2.sock"))
                .await
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let stream = match stream {
            Ok(stream) => stream,
            Err(err) => {
                // Once per outage, not once a second.
                if !logged_failure {
                    tracing::warn!("cannot reach Hyprland's event socket: {err}; retrying");
                    logged_failure = true;
                }
                tokio::time::sleep(RETRY).await;
                if tx.is_closed() {
                    return;
                }
                continue;
            }
        };
        logged_failure = false;
        tracing::info!("connected to Hyprland's event socket");
        if tx.send(Signal::Connected).await.is_err() {
            return;
        }

        let mut reader = BufReader::new(stream);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            // Not `lines()`: Hyprland cuts event data at 1024 bytes, which
            // can split a UTF-8 character in a long title, and `lines()`
            // treats that as a fatal error (dropping the connection, and
            // with it the pending terminal removals).
            let line = String::from_utf8_lossy(&buf);
            if let Some(event) = Event::parse(line.trim_end_matches('\n')) {
                if tx.send(Signal::Event(event)).await.is_err() {
                    return;
                }
            }
        }
        tracing::warn!("Hyprland's event socket closed");
        if tx.send(Signal::Disconnected).await.is_err() {
            return;
        }
        tokio::time::sleep(RETRY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn invalid_utf8_does_not_drop_the_connection() {
        use tokio::io::AsyncWriteExt;

        let dir = tempfile::tempdir().unwrap();
        let listener = tokio::net::UnixListener::bind(dir.path().join(".socket2.sock")).unwrap();
        let (tx, mut rx) = mpsc::channel(16);
        tokio::spawn(run(Locator::Dir(dir.path().to_owned()), tx));
        let (mut stream, _) = listener.accept().await.unwrap();
        assert_eq!(rx.recv().await, Some(Signal::Connected));
        // A title truncated in the middle of a multi-byte character.
        let mut bytes = b"windowtitlev2>>abc,caf".to_vec();
        bytes.push("\u{e9}".as_bytes()[0]);
        bytes.extend_from_slice(b"\nopenwindow>>def,1,Alacritty,x\n");
        stream.write_all(&bytes).await.unwrap();
        let first = rx.recv().await.unwrap();
        assert!(matches!(first, Signal::Event(ref e) if e.name == "windowtitlev2"));
        assert_eq!(
            rx.recv().await,
            Some(Signal::Event(Event {
                name: "openwindow".into(),
                data: "def,1,Alacritty,x".into()
            }))
        );
    }

    #[test]
    fn parses_events() {
        assert_eq!(
            Event::parse("openwindow>>5c2e12c94360,strata,Alacritty,~/src/strata"),
            Some(Event {
                name: "openwindow".into(),
                data: "5c2e12c94360,strata,Alacritty,~/src/strata".into()
            })
        );
        // Titles may contain the separator; only the first split counts.
        assert_eq!(
            Event::parse("windowtitlev2>>abc,a>>b").unwrap().data,
            "abc,a>>b"
        );
        assert_eq!(Event::parse("garbage"), None);
    }
}
