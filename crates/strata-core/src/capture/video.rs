//! Cameras opened directly through V4L2: many apps (Electron, Chromium and
//! Firefox by default) open `/dev/video*` themselves and never appear in
//! PipeWire's graph.
//!
//! inotify on each `/dev/video*` says when one is opened or closed, and on
//! `/dev` when one is plugged in; each change starts a scan of
//! `/proc/*/fd` for who holds one now. PipeWire and WirePlumber hold the
//! device for apps that read the camera through PipeWire: those are found
//! in the graph instead, so they are left out here.

use std::collections::BTreeMap;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::Duration;

use rustix::fs::inotify;
use tokio::io::unix::AsyncFd;
use tokio::sync::mpsc;

/// A process holding a video device open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub pid: u32,
    /// `/proc/<pid>/comm`: the program's name, as the kernel keeps it.
    pub comm: String,
    /// The device's name for people, from sysfs ("Laptop Webcam Module").
    pub device: Option<String>,
}

/// How long to let opens and closes settle before scanning.
const SETTLE: Duration = Duration::from_millis(150);

/// Programs whose hold on a camera is someone else's (read through
/// PipeWire).
fn is_pipewire(comm: &str) -> bool {
    let comm = comm.trim_start_matches('.');
    comm.starts_with("pipewire") || comm.starts_with("wireplumber")
}

/// Every process under `proc` holding a `/dev/video*` open, by pid, but
/// PipeWire's own and `own_pid`. `sys` is sysfs's root, for the devices'
/// names. Blocking: reads /proc.
pub fn scan(proc: &Path, sys: &Path, own_pid: u32) -> Vec<Holder> {
    let mut found: BTreeMap<u32, Holder> = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(proc) else {
        return Vec::new();
    };
    for entry in entries.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        if pid == own_pid {
            continue;
        }
        // Another user's process cannot be read: skipped.
        let Ok(fds) = std::fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        let device = fds.flatten().find_map(|fd| {
            let target = std::fs::read_link(fd.path()).ok()?;
            let name = target.to_str()?.strip_prefix("/dev/")?;
            name.starts_with("video").then(|| name.to_owned())
        });
        let Some(device) = device else {
            continue;
        };
        let comm = std::fs::read_to_string(entry.path().join("comm"))
            .map(|c| c.trim_end().to_owned())
            .unwrap_or_default();
        if is_pipewire(&comm) {
            continue;
        }
        let name =
            std::fs::read_to_string(sys.join("class/video4linux").join(&device).join("name"))
                .ok()
                // Some drivers end it with a colon.
                .map(|n| n.trim().trim_end_matches(':').trim_end().to_owned())
                .filter(|n| !n.is_empty());
        found.insert(
            pid,
            Holder {
                pid,
                comm,
                device: name,
            },
        );
    }
    found.into_values().collect()
}

/// Watches `/dev` for cameras: every `/dev/video*` for opens and closes,
/// and `/dev` itself for new ones.
struct Watch {
    fd: AsyncFd<OwnedFd>,
}

impl Watch {
    fn new() -> std::io::Result<Self> {
        let fd = inotify::init(inotify::CreateFlags::NONBLOCK | inotify::CreateFlags::CLOEXEC)?;
        inotify::add_watch(&fd, "/dev", inotify::WatchFlags::CREATE)?;
        // Deprecated because a `T` could hand out another fd than the one
        // registered; an `OwnedFd` cannot, and the replacement is unsafe.
        #[allow(deprecated)]
        let fd = AsyncFd::new(fd)?;
        let watch = Self { fd };
        watch.watch_devices();
        Ok(watch)
    }

    /// Watches each `/dev/video*` (again: watching one twice is harmless).
    fn watch_devices(&self) {
        let Ok(entries) = std::fs::read_dir("/dev") else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with("video") {
                continue;
            }
            let flags = inotify::WatchFlags::OPEN | inotify::WatchFlags::CLOSE;
            if let Err(err) = inotify::add_watch(self.fd.get_ref(), entry.path(), flags) {
                tracing::debug!("capture: cannot watch {}: {err}", entry.path().display());
            }
        }
    }

    /// Waits for a camera to be opened, closed or plugged in.
    async fn changed(&self) -> std::io::Result<()> {
        let mut buf = [MaybeUninit::<u8>::uninit(); 4096];
        loop {
            let mut guard = self.fd.readable().await?;
            let mut relevant = false;
            let mut plugged = false;
            let mut reader = inotify::Reader::new(self.fd.get_ref(), &mut buf);
            loop {
                match reader.next() {
                    Ok(event) => {
                        // Events on /dev itself are named; a device's own
                        // are not.
                        match event.file_name() {
                            Some(name) if name.to_bytes().starts_with(b"video") => {
                                plugged = true;
                                relevant = true;
                            }
                            Some(_) => {}
                            None => relevant = true,
                        }
                    }
                    Err(e) if e == rustix::io::Errno::WOULDBLOCK => break,
                    Err(e) if e == rustix::io::Errno::INTR => continue,
                    Err(e) => return Err(e.into()),
                }
            }
            guard.clear_ready();
            if plugged {
                // Let udev set its permissions first.
                tokio::time::sleep(SETTLE).await;
                self.watch_devices();
            }
            if relevant {
                return Ok(());
            }
        }
    }
}

/// Sends who holds a camera, at start and whenever it changes. Returns if
/// `tx` goes away, or cannot watch at all (no inotify, no /dev).
pub async fn run(tx: mpsc::Sender<Vec<Holder>>) {
    let watch = match Watch::new() {
        Ok(w) => w,
        Err(err) => {
            tracing::warn!("capture: cannot watch cameras ({err}); only PipeWire's are seen");
            return;
        }
    };
    let own = std::process::id();
    let mut last = None;
    loop {
        let holders =
            tokio::task::spawn_blocking(move || scan(Path::new("/proc"), Path::new("/sys"), own))
                .await
                .unwrap_or_default();
        if last.as_ref() != Some(&holders) {
            if tx.send(holders.clone()).await.is_err() {
                return;
            }
            last = Some(holders);
        }
        if let Err(err) = watch.changed().await {
            tracing::warn!("capture: watching cameras failed ({err})");
            return;
        }
        // Opens and closes come in bursts (an app probing every device).
        tokio::time::sleep(SETTLE).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn scan_finds_holders_but_pipewire_and_us() {
        let root = tempfile::tempdir().unwrap();
        let proc = root.path().join("proc");
        let sys = root.path().join("sys");
        let process = |pid: u32, comm: &str, targets: &[&str]| {
            let dir = proc.join(pid.to_string());
            std::fs::create_dir_all(dir.join("fd")).unwrap();
            std::fs::write(dir.join("comm"), format!("{comm}\n")).unwrap();
            for (i, t) in targets.iter().enumerate() {
                symlink(t, dir.join("fd").join(i.to_string())).unwrap();
            }
        };
        process(10, "Discord", &["/dev/null", "/dev/video0"]);
        process(11, "pipewire", &["/dev/video0"]);
        process(12, ".wireplumber-wr", &["/dev/video2"]);
        process(13, "bash", &["/dev/pts/1"]);
        process(14, "strata-core", &["/dev/video0"]);
        process(15, "obs", &["/dev/video2"]);
        std::fs::create_dir_all(proc.join("self")).unwrap();
        let name = sys.join("class/video4linux/video0");
        std::fs::create_dir_all(&name).unwrap();
        std::fs::write(name.join("name"), "Laptop Webcam Module:\n").unwrap();

        assert_eq!(
            scan(&proc, &sys, 14),
            vec![
                Holder {
                    pid: 10,
                    comm: "Discord".into(),
                    device: Some("Laptop Webcam Module".into()),
                },
                Holder {
                    pid: 15,
                    comm: "obs".into(),
                    device: None,
                },
            ]
        );
    }

    #[test]
    fn scan_of_nothing_is_empty() {
        assert_eq!(
            scan(Path::new("/nonexistent"), Path::new("/nonexistent"), 1),
            vec![]
        );
    }
}
