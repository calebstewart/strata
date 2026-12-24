//! polkit's helper, which checks the password (#359).
//!
//! Done as libpolkit-agent does it (polkitagentsession.c), so no PAM code
//! is strata's: with polkit 126 and later the helper is a socket-activated
//! root service (`polkit-agent-helper.socket`, on
//! `/run/polkit/agent-helper.socket`), which takes the user to authenticate
//! as on its first line and finds the agent's pid and uid from the socket.
//! Without the socket, the setuid `polkit-agent-helper-1 <user>` is
//! spawned (the first of the configured paths that exists). Either way the
//! cookie goes next, on stdin (never in argv, where other users would see
//! it), and then the PAM conversation runs line by line: the helper writes
//!
//! ```text
//! PAM_PROMPT_ECHO_OFF <prompt>    a hidden answer is wanted
//! PAM_PROMPT_ECHO_ON <prompt>     a visible one
//! PAM_ERROR_MSG <text>
//! PAM_TEXT_INFO <text>
//! SUCCESS | FAILURE
//! ```
//!
//! with the text escaped as `g_strescape` does, and reads each answer as a
//! line. On SUCCESS it has already told polkitd.

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;

use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The socket-activated helper's socket (polkit 126+).
pub const SOCKET: &str = "/run/polkit/agent-helper.socket";

/// One line from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Prompt {
        text: String,
        echo: bool,
    },
    Error(String),
    Info(String),
    Success,
    /// FAILURE, or a line the protocol does not have (libpolkit-agent ends
    /// the session on one too).
    Failure,
}

impl Line {
    pub fn parse(line: &str) -> Self {
        let line = line.strip_suffix('\n').unwrap_or(line);
        let line = unescape(line);
        let rest = |prefix: &str| line.strip_prefix(prefix).map(str::to_owned);
        if let Some(text) = rest("PAM_PROMPT_ECHO_OFF ") {
            Self::Prompt { text, echo: false }
        } else if let Some(text) = rest("PAM_PROMPT_ECHO_ON ") {
            Self::Prompt { text, echo: true }
        } else if let Some(text) = rest("PAM_ERROR_MSG ") {
            Self::Error(text)
        } else if let Some(text) = rest("PAM_TEXT_INFO ") {
            Self::Info(text)
        } else if line.starts_with("SUCCESS") {
            Self::Success
        } else {
            Self::Failure
        }
    }
}

/// Undoes `g_strescape`, as `g_strcompress` does: `\b \f \n \r \t \v \\ \"`,
/// up to three octal digits, and any other escaped character as itself.
pub fn unescape(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b != b'\\' || i + 1 >= bytes.len() {
            out.push(b);
            i += 1;
            continue;
        }
        let c = bytes[i + 1];
        i += 2;
        match c {
            b'0'..=b'7' => {
                let mut v: u32 = u32::from(c - b'0');
                let mut n = 1;
                while n < 3 && i < bytes.len() && (b'0'..=b'7').contains(&bytes[i]) {
                    v = v * 8 + u32::from(bytes[i] - b'0');
                    i += 1;
                    n += 1;
                }
                out.push((v & 0xff) as u8);
            }
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'v' => out.push(0x0b),
            other => out.push(other),
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Starts helper sessions (the real helper in the daemon, a fake in tests).
pub trait Helper: Send + Sync {
    /// A helper session authenticating `user` for `cookie`, which has been
    /// sent both.
    fn open<'a>(&'a self, user: &'a str, cookie: &'a str) -> BoxFuture<'a, io::Result<Session>>;
}

/// One helper session. Dropping it closes the helper's input (and kills a
/// spawned helper), which ends its PAM conversation.
pub struct Session {
    lines: mpsc::Receiver<Line>,
    writer: Pin<Box<dyn AsyncWrite + Send>>,
    reader: JoinHandle<()>,
    _child: Option<tokio::process::Child>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl Session {
    /// Starts a session over a helper's output and input: writes `user`
    /// first when `send_user`, then `cookie`.
    pub async fn start(
        reader: impl tokio::io::AsyncRead + Send + Unpin + 'static,
        writer: impl AsyncWrite + Send + 'static,
        child: Option<tokio::process::Child>,
        user: Option<&str>,
        cookie: &str,
    ) -> io::Result<Self> {
        let mut writer: Pin<Box<dyn AsyncWrite + Send>> = Box::pin(writer);
        if let Some(user) = user {
            writer.write_all(format!("{user}\n").as_bytes()).await?;
        }
        writer.write_all(format!("{cookie}\n").as_bytes()).await?;
        writer.flush().await?;
        // Lines are read in a task of their own: read_line is not cancel
        // safe, and the conversation selects on the next line.
        let (tx, lines) = mpsc::channel(8);
        let reader = tokio::spawn(async move {
            let mut reader = BufReader::new(reader);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line).await {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {
                        let parsed = Line::parse(&line);
                        let end = matches!(parsed, Line::Success | Line::Failure);
                        if tx.send(parsed).await.is_err() || end {
                            return;
                        }
                    }
                }
            }
        });
        Ok(Self {
            lines,
            writer,
            reader,
            _child: child,
        })
    }

    /// The next line, or None once the helper is gone.
    pub async fn next(&mut self) -> Option<Line> {
        self.lines.recv().await
    }

    /// Answers the prompt. A newline in `text` would end the answer early
    /// and start another, so the answer ends at the first one.
    pub async fn reply(&mut self, text: &str) -> io::Result<()> {
        let text = text.split(['\n', '\r']).next().unwrap_or("");
        // One write, so the answer is not split over two from here.
        let mut line = Vec::with_capacity(text.len() + 1);
        line.extend_from_slice(text.as_bytes());
        line.push(b'\n');
        let result = self.writer.write_all(&line).await;
        line.iter_mut()
            .for_each(|b| unsafe { std::ptr::write_volatile(b, 0) });
        result?;
        self.writer.flush().await
    }
}

/// polkit's own helper: the socket, else the first setuid helper found.
pub struct PolkitHelper {
    pub socket: PathBuf,
    pub programs: Vec<PathBuf>,
}

impl Helper for PolkitHelper {
    fn open<'a>(&'a self, user: &'a str, cookie: &'a str) -> BoxFuture<'a, io::Result<Session>> {
        Box::pin(async move {
            if self.socket.exists() {
                match tokio::net::UnixStream::connect(&self.socket).await {
                    Ok(stream) => {
                        let (read, write) = stream.into_split();
                        return Session::start(read, write, None, Some(user), cookie).await;
                    }
                    Err(err) => tracing::warn!(
                        "polkit: cannot connect to {} ({err}); trying the setuid helper",
                        self.socket.display()
                    ),
                }
            }
            let program = self
                .programs
                .iter()
                .find(|p| Path::new(p).exists())
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        format!(
                            "no {} and no polkit-agent-helper-1 (is polkit enabled?)",
                            self.socket.display()
                        ),
                    )
                })?;
            let mut child = tokio::process::Command::new(program)
                .arg(user)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                // PAM modules' diagnostics: to the journal, not into the
                // protocol.
                .stderr(Stdio::inherit())
                .kill_on_drop(true)
                .spawn()?;
            let stdin = child
                .stdin
                .take()
                .ok_or_else(|| io::Error::other("no stdin"))?;
            let stdout = child
                .stdout
                .take()
                .ok_or_else(|| io::Error::other("no stdout"))?;
            Session::start(stdout, stdin, Some(child), None, cookie).await
        })
    }
}

/// The login and GECOS names of `uid`, from the user database (NSS).
pub fn passwd(uid: u32) -> Option<(String, String)> {
    let mut buf = vec![0 as libc::c_char; 4096];
    loop {
        let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        let rc =
            unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut result) };
        if rc == libc::ERANGE && buf.len() < 1 << 20 {
            buf.resize(buf.len() * 2, 0);
            continue;
        }
        if rc != 0 || result.is_null() {
            return None;
        }
        let text = |p: *const libc::c_char| {
            if p.is_null() {
                String::new()
            } else {
                unsafe { std::ffi::CStr::from_ptr(p) }
                    .to_string_lossy()
                    .into_owned()
            }
        };
        let name = text(pwd.pw_name);
        // GECOS is "Full Name,room,phone,…": the name is the first field.
        let gecos = text(pwd.pw_gecos);
        let real = gecos.split(',').next().unwrap_or("").trim().to_owned();
        return (!name.is_empty()).then_some((name, real));
    }
}
