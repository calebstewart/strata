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

        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if let Some(event) = Event::parse(&line) {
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
