//! strata-remote: approve strata's hosted agents' requests from a phone,
//! through a private Discord server (docs/proposals/phone-approvals.md).
//!
//! A client of strata-core's socket like any other. It reads the bot's
//! token from the login keyring, connects out to Discord's gateway (no
//! port is opened), and answers requests with `agent.request.answer`.
//!
//! - `core`: the connection to strata-core.
//! - `bridge`: what to post, settle and answer.
//! - `discord`: twilight: the server, channels, cards and clicks.
//! - `members`: who else is in the server and whether setup goes on with
//!   them, and which categories are this bot's.
//! - `card`, `policy`, `click`: what a card shows, when it offers Allow,
//!   and when a click is applied.
//! - `relay`, `render`, `posts`: what of a conversation is posted, as
//!   Discord markdown, and the messages and intake cards it makes.

mod bridge;
mod card;
mod click;
mod core;
mod discord;
mod members;
mod policy;
mod posts;
mod relay;
mod render;
mod request;
mod secret;

use std::time::Duration;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "strata_remote=info".into()),
        )
        .init();
    let path = match strata_ipc::socket_path() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("strata-remote: {err}");
            std::process::exit(1);
        }
    };
    let mut backoff = Duration::from_secs(1);
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => return,
            _ = async {
                match core::Core::connect(&path).await {
                    Ok((core, updates)) => {
                        backoff = Duration::from_secs(1);
                        tracing::info!("connected to strata-core");
                        bridge::Bridge::run(core, updates).await;
                        tracing::warn!("strata-core went away");
                    }
                    Err(err) => tracing::warn!("{err}"),
                }
                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(30));
            } => {}
        }
    }
}
