//! The session bus side of badges (see [`super`]): the `Update` signals,
//! the name [`NAME`], connections leaving, and the permission store's
//! [`TABLE`].

use std::collections::HashMap;
use std::sync::Arc;

use futures_util::StreamExt;
use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::message::Type;
use zbus::zvariant::OwnedValue;
use zbus::{Connection, MatchRule, Message, MessageStream};

use super::webapp::{self, WebApps};
use super::{app_of_uri, Badges, ServerStatus, INTERFACE, MEMBER, MESSAGE_MAX, NAME, TABLE};
use crate::extapp::{self, vals, AppName, CallerOf, ClaimError};
use crate::portal::permissions::dbus::PermissionStoreProxy;

/// Reads `Update` signals, owns [`NAME`] when it is free, and follows the
/// bus and the store. Returns the connection: keep it. `None` without a
/// bus.
pub async fn start(
    builder: zbus::connection::Builder<'_>,
    badges: Arc<Badges>,
    caller_of: CallerOf,
    app_name: AppName,
    web: WebApps,
) -> Option<Connection> {
    let connection = match builder.build().await {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!("badges: no session bus ({err}); no app badges");
            badges.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    match PermissionStoreProxy::new(&connection).await {
        Ok(store) => {
            badges.attach(Arc::new(extapp::Store::new(store.clone(), TABLE)));
            tokio::spawn(follow_store(store, badges.clone()));
        }
        // Badges still show; urgent stays unapproved.
        Err(err) => tracing::warn!("badges: no permission store proxy ({err})"),
    }
    if let Some(owners) = follow_owners(connection.clone(), badges.clone()).await {
        tokio::spawn(owners);
    }
    // A broadcast matches this rule; a signal sent to the name (Thunderbird)
    // reaches this connection as its owner, and the stream's filter takes
    // it as well, as the rule names no destination.
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface(INTERFACE)
        .and_then(|b| b.member(MEMBER))
        .map(zbus::match_rule::Builder::build);
    let stream = match rule {
        Ok(rule) => MessageStream::for_match_rule(rule, &connection, Some(256)).await,
        Err(err) => Err(err),
    };
    let stream = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("badges: cannot listen for {INTERFACE} ({err})");
            badges.set_status(ServerStatus::Unavailable);
            return None;
        }
    };
    tokio::spawn(read_updates(
        stream,
        connection.clone(),
        badges.clone(),
        caller_of,
        app_name,
        web,
    ));
    // libunity sends only while the name has an owner. Another dock holding
    // it leaves strata reading the broadcasts alone.
    match connection
        .request_name_with_flags(NAME, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("badges: own {NAME}");
            badges.set_status(ServerStatus::Owned);
        }
        Ok(RequestNameReply::Exists | RequestNameReply::InQueue) | Err(zbus::Error::NameTaken) => {
            tracing::warn!("badges: another process owns {NAME}; reading broadcasts only");
            badges.set_status(ServerStatus::Taken);
        }
        Err(err) => {
            tracing::warn!("badges: cannot request {NAME}: {err}");
            badges.set_status(ServerStatus::Taken);
        }
    }
    Some(connection)
}

/// The body of an `Update`, when it is one.
fn update_of(msg: &Message) -> Option<(String, HashMap<String, OwnedValue>)> {
    msg.body().deserialize().ok()
}

async fn read_updates(
    mut stream: MessageStream,
    connection: Connection,
    badges: Arc<Badges>,
    caller_of: CallerOf,
    app_name: AppName,
    web: WebApps,
) {
    while let Some(msg) = stream.next().await {
        let Ok(msg) = msg else { continue };
        let header = msg.header();
        let Ok(sender) = extapp::sender(&header) else {
            continue;
        };
        // Our own name's signals, were anything to send them.
        if connection
            .unique_name()
            .is_some_and(|n| n.as_str() == sender)
        {
            continue;
        }
        let Some((uri, props)) = update_of(&msg) else {
            continue;
        };
        if msg.data().len() > MESSAGE_MAX {
            badges.refuse(
                &uri,
                &sender,
                &format!("an update is at most {MESSAGE_MAX} bytes"),
            );
            continue;
        }
        let Some(app) = app_of_uri(&uri) else {
            badges.refuse(&uri, &sender, "app_uri must be application://<desktop-id>");
            continue;
        };
        if !badges.verified(&sender, &app) {
            if badges.recently_refused(&sender, &app) {
                continue;
            }
            let checked = match extapp::check_claim(&connection, &sender, &app, &caller_of).await {
                // Not the sender's app: perhaps a web app of its browser.
                Err(ClaimError::Unknown(reason)) => {
                    web_app(&connection, &sender, &app, &caller_of, &web)
                        .await
                        .map_err(|e| match e {
                            ClaimError::Unknown(why) => ClaimError::Unknown(format!(
                                "{reason}; nor is it a web app of the sender's: {why}"
                            )),
                            e => e,
                        })
                }
                other => other,
            };
            match checked {
                Ok(()) => badges.mark_verified(&sender, &app),
                Err(ClaimError::Unknown(reason)) => {
                    badges.refuse(&app, &sender, &reason);
                    continue;
                }
                Err(ClaimError::Bus(err)) => {
                    tracing::warn!("badges: cannot check {sender}'s claim to {app} ({err})");
                    continue;
                }
            }
        }
        let props = vals(&props);
        let name = app_name.clone();
        let id = app.clone();
        badges
            .update(&sender, &app, move || name(&id), &props)
            .await;
    }
}

/// The web-app rule ([`webapp`]): `app`'s desktop entry runs the program
/// `sender` runs.
async fn web_app(
    connection: &Connection,
    sender: &str,
    app: &str,
    caller_of: &CallerOf,
    web: &WebApps,
) -> Result<(), ClaimError> {
    let (caller, pid) = extapp::sender_caller(connection, sender, caller_of).await?;
    extapp::not_a_snap(&caller)?;
    let web = web.clone();
    let app = app.to_owned();
    tokio::task::spawn_blocking(move || {
        let entry = (web.entry_of)(&app);
        let exe = (pid > 0).then(|| (web.exe_of)(pid)).flatten();
        webapp::check(&app, entry.as_ref(), &caller, exe.as_deref())
    })
    .await
    .unwrap_or_else(|e| Err(format!("the check did not finish ({e})")))
    .map_err(ClaimError::Unknown)
}

/// Subscribes to connections leaving the bus; the future clears their
/// badges until strata-core stops.
async fn follow_owners(
    connection: Connection,
    badges: Arc<Badges>,
) -> Option<impl std::future::Future<Output = ()>> {
    let stream = async {
        let dbus = zbus::fdo::DBusProxy::new(&connection).await?;
        dbus.receive_name_owner_changed().await
    }
    .await;
    let mut changes = match stream {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("badges: cannot follow the bus's names: {err}");
            return None;
        }
    };
    Some(async move {
        while let Some(change) = changes.next().await {
            let Ok(args) = change.args() else { continue };
            if args.new_owner().is_none() && args.name().starts_with(':') {
                badges.owner_gone(args.name());
            }
        }
    })
}

/// Follows the store's `Changed` for [`TABLE`]: an approval revoked or
/// forgotten in the palette stops the pulse at once.
async fn follow_store(store: PermissionStoreProxy<'static>, badges: Arc<Badges>) {
    let mut stream = match store.receive_changed_with_args(&[(0, TABLE)]).await {
        Ok(s) => s,
        Err(err) => {
            tracing::warn!("badges: cannot follow the permission store ({err})");
            return;
        }
    };
    while let Some(signal) = stream.next().await {
        let Ok(a) = signal.args() else { continue };
        if *a.table() != TABLE {
            continue;
        }
        let apps = (!a.deleted()).then(|| a.permissions().clone());
        badges.store_changed(a.id(), apps.as_ref());
    }
}
