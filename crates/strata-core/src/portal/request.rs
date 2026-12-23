//! `org.freedesktop.impl.portal.Request`: one per method call that waits on
//! the user.
//!
//! The frontend passes a `handle` object path with each such call; the
//! backend exports a Request there for as long as the call runs, so the
//! frontend can `Close` it when the app gives up. [`run`] does both: it
//! exports the object, runs the call's work, and drops the work (which
//! takes its dialog down) on `Close` from the connection that made the
//! call (anyone else's is ignored: handles are predictable). Per the spec nothing more is sent
//! after a `Close`; the call itself still returns, with [`Response::Other`].

#![allow(dead_code)] // The interfaces to come use these; the tests do now.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use tokio::sync::Notify;
use zbus::message::Header;
use zbus::object_server::ObjectServer;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

/// How a call ended, as the frontend reads it: 0 with results, 1 when the
/// user cancelled, 2 for anything else (closed, failed, no shell).
#[derive(Debug, PartialEq)]
pub enum Response {
    Success(HashMap<String, OwnedValue>),
    Cancelled,
    Other,
}

impl Response {
    pub fn code(&self) -> u32 {
        match self {
            Self::Success(_) => 0,
            Self::Cancelled => 1,
            Self::Other => 2,
        }
    }

    /// The `(u, a{sv})` every request method replies with.
    pub fn into_reply(self) -> (u32, HashMap<String, OwnedValue>) {
        let code = self.code();
        match self {
            Self::Success(results) => (code, results),
            _ => (code, HashMap::new()),
        }
    }
}

/// The exported object.
struct Request {
    closed: Arc<Notify>,
    /// The unique name of the frontend connection that made the call.
    owner: Option<String>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Request")]
impl Request {
    /// Ends the call: its work is dropped, and whatever it showed with it.
    async fn close(&self, #[zbus(header)] header: Header<'_>) {
        if !from_owner(&header, self.owner.as_deref()) {
            tracing::warn!("portal: Close on a request from another connection; ignored");
            return;
        }
        // notify_one keeps the permit, so a Close that comes before `run`
        // waits still counts.
        self.closed.notify_one();
    }
}

/// Whether a call came from `owner` (any sender when there is none).
pub(super) fn from_owner(header: &Header<'_>, owner: Option<&str>) -> bool {
    owner.is_none_or(|owner| header.sender().is_some_and(|s| s.as_str() == owner))
}

/// Exports a Request at `handle`, runs `work` until it ends or the
/// frontend (`owner`, the call's sender) closes the request, and removes
/// the object again. A handle that
/// cannot be exported (in use, not a valid path) answers [`Response::Other`]
/// without running `work`.
pub async fn run<F>(
    server: &ObjectServer,
    handle: OwnedObjectPath,
    owner: Option<String>,
    work: F,
) -> Response
where
    F: Future<Output = Response>,
{
    let closed = Arc::new(Notify::new());
    match server
        .at(
            &handle,
            Request {
                closed: closed.clone(),
                owner,
            },
        )
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            tracing::warn!("portal: request handle {handle} is in use");
            return Response::Other;
        }
        Err(err) => {
            tracing::warn!("portal: cannot export request {handle}: {err}");
            return Response::Other;
        }
    }
    let response = tokio::select! {
        response = work => response,
        _ = closed.notified() => {
            tracing::debug!("portal: request {handle} closed by the frontend");
            Response::Other
        }
    };
    if let Err(err) = server.remove::<Request, _>(&handle).await {
        tracing::debug!("portal: removing request {handle}: {err}");
    }
    response
}
