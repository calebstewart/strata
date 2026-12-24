//! Downloading a feed over HTTPS. The address holds the calendar's secret,
//! so no error here says it, and none says ureq's own message (which can
//! name the host or the path): only what went wrong, in a few words.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The biggest feed read. Google's for a busy calendar with years of
/// history is a few megabytes.
pub const MAX_FEED_BYTES: u64 = 20 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

/// What the server said about the copy last read, for a conditional
/// request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    /// 304: the copy already read is current.
    NotModified,
    Body(String, Validators),
}

pub trait Fetcher: Send + Sync {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        last: &'a Validators,
    ) -> Boxed<'a, Result<Fetched, String>>;
}

/// The real thing, through ureq on a blocking thread.
pub struct Http {
    agent: ureq::Agent,
}

impl Http {
    /// `https_only` is off in tests alone, for a local server.
    pub fn new(https_only: bool) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .https_only(https_only)
            .max_redirects(5)
            .user_agent("strata")
            .build()
            .new_agent();
        Self { agent }
    }
}

fn describe(e: &ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(404 | 410) => "not found (the address may have been reset)".into(),
        ureq::Error::StatusCode(401 | 403) => "refused (the address may have been reset)".into(),
        ureq::Error::StatusCode(code) => format!("the server answered {code}"),
        ureq::Error::Timeout(_) => "timed out".into(),
        ureq::Error::HostNotFound => "cannot find the server (offline?)".into(),
        ureq::Error::ConnectionFailed | ureq::Error::Io(_) => "cannot connect (offline?)".into(),
        ureq::Error::BodyExceedsLimit(_) => "the feed is over 20 MB".into(),
        ureq::Error::RequireHttpsOnly(_) => "only https addresses are read".into(),
        ureq::Error::TooManyRedirects => "too many redirects".into(),
        _ => "the download failed".into(),
    }
}

impl Fetcher for Http {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        last: &'a Validators,
    ) -> Boxed<'a, Result<Fetched, String>> {
        let agent = self.agent.clone();
        let url = url.to_owned();
        let last = last.clone();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || {
                let mut request = agent.get(&url);
                if let Some(etag) = &last.etag {
                    request = request.header("If-None-Match", etag);
                }
                if let Some(lm) = &last.last_modified {
                    request = request.header("If-Modified-Since", lm);
                }
                let mut response = request.call().map_err(|e| describe(&e))?;
                if response.status().as_u16() == 304 {
                    return Ok(Fetched::NotModified);
                }
                let header = |name: &str| {
                    response
                        .headers()
                        .get(name)
                        .and_then(|v| v.to_str().ok())
                        .filter(|v| v.len() <= 256)
                        .map(str::to_owned)
                };
                let validators = Validators {
                    etag: header("etag"),
                    last_modified: header("last-modified"),
                };
                let text = response
                    .body_mut()
                    .with_config()
                    .limit(MAX_FEED_BYTES)
                    .read_to_vec()
                    .map_err(|e| describe(&e))?;
                Ok(Fetched::Body(super::ics::decode(&text), validators))
            })
            .await
            .map_err(|_| "the download failed".to_owned())?
        })
    }
}
