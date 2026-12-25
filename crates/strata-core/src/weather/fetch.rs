//! The one request: a GET to Open-Meteo over HTTPS. Its errors are a few
//! words of what went wrong, never ureq's own message.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The biggest answer read. Two days of the fields asked for are about
/// 4 KB.
pub const MAX_BYTES: u64 = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

pub trait Fetcher: Send + Sync {
    fn get<'a>(&'a self, url: &'a str) -> Boxed<'a, Result<String, String>>;
}

/// The real thing, through ureq on a blocking thread.
pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .https_only(true)
            .max_redirects(0)
            .user_agent("strata")
            .build()
            .new_agent();
        Self { agent }
    }
}

fn describe(e: &ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(429) => "Open-Meteo is turning requests away for now".into(),
        ureq::Error::StatusCode(code) => format!("Open-Meteo answered {code}"),
        ureq::Error::Timeout(_) => "Open-Meteo timed out".into(),
        ureq::Error::HostNotFound => "cannot find Open-Meteo (offline?)".into(),
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => {
            "cannot reach Open-Meteo (offline?)".into()
        }
        ureq::Error::BodyExceedsLimit(_) => "Open-Meteo's answer is too big".into(),
        _ => "the request failed".into(),
    }
}

impl Fetcher for Http {
    fn get<'a>(&'a self, url: &'a str) -> Boxed<'a, Result<String, String>> {
        let agent = self.agent.clone();
        let url = url.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut response = agent.get(&url).call().map_err(|e| describe(&e))?;
                response
                    .body_mut()
                    .with_config()
                    .limit(MAX_BYTES)
                    .read_to_string()
                    .map_err(|e| describe(&e))
            })
            .await
            .map_err(|_| "the request failed".to_owned())?
        })
    }
}
