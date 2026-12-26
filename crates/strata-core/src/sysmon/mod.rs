//! The system monitor's samples (#397): CPU, memory, network and
//! processes, read from `/proc` and `/sys`, and killing a process.
//!
//! Nothing runs until the popup asks: `sysmon.watch` starts sampling for
//! its connection, a baseline at once and the next 250 ms later (so CPU
//! shares have two samples to compare), then once a second, each sent to
//! that connection alone as a `sysmon.sample` notification. It stops on
//! `sysmon.unwatch` or when the connection goes away. History is the
//! shell's: strata-core keeps only the previous sample's counters.
//!
//! `sysmon.kill` signals one of the user's own processes, never another
//! user's, through a pidfd opened after checking the start time, so a PID
//! the kernel reused is never hit. Guarded processes (strata's own, the
//! compositor, the user's service manager) need `guarded: true`.
//!
//! `sysmon.about` answers the About view once: what the machine is (OS,
//! kernel, versions, CPU, GPUs, memory, disks, battery wear, displays),
//! each fact left out when it cannot be read (about.rs).

pub mod about;
mod parse;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::RpcError;
use tokio::task::JoinHandle;

use crate::rpc::{Peer, Registry};
use parse::{CpuTimes, Guard};

/// The first sample after the baseline: soon, so the popup has CPU shares
/// almost at once.
const FIRST: Duration = Duration::from_millis(250);
const EVERY: Duration = Duration::from_secs(1);

/// Reads samples from a root (`/` but in tests), keeping what the next
/// sample's rates and shares are measured against.
pub struct Sampler {
    root: PathBuf,
    own_pid: u32,
    own_uid: u32,
    users: HashMap<u32, String>,
    prev: Option<Previous>,
}

struct Previous {
    at: Instant,
    cpu: CpuTimes,
    cores: Vec<CpuTimes>,
    net: HashMap<String, (u64, u64)>,
    /// Process ticks by (pid, start).
    procs: HashMap<(u32, u64), u64>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Process {
    pub pid: u32,
    pub start: u64,
    pub name: String,
    pub args: String,
    pub uid: u32,
    pub user: String,
    pub own: bool,
    pub guard: Option<&'static str>,
    /// Share of the whole machine since the last sample, 0..1; `None` on
    /// the baseline and for a process new since it.
    pub cpu: Option<f64>,
    pub rss: u64,
}

impl Sampler {
    pub fn new(root: impl Into<PathBuf>, own_pid: u32, own_uid: u32) -> Self {
        let root = root.into();
        let users = std::fs::read_to_string(root.join("etc/passwd"))
            .map(|t| parse::passwd(&t))
            .unwrap_or_default();
        Self {
            root,
            own_pid,
            own_uid,
            users,
            prev: None,
        }
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.join(path)).unwrap_or_default()
    }

    fn exists(&self, path: &str) -> bool {
        self.root.join(path).exists()
    }

    /// One sample, as the `sysmon.sample` notification carries it.
    pub fn sample(&mut self, now: Instant) -> Value {
        let (cpu, cores) = parse::stat(&self.read("proc/stat"));
        let prev = self.prev.as_ref();
        let total_share = prev.and_then(|p| cpu.share_since(&p.cpu));
        let core_shares: Vec<Option<f64>> = cores
            .iter()
            .enumerate()
            .map(|(i, c)| prev.and_then(|p| c.share_since(p.cores.get(i)?)))
            .collect();
        // Ticks of all CPUs together, which a process's ticks are a share
        // of.
        let all_ticks = prev
            .and_then(|p| cpu.total.checked_sub(p.cpu.total))
            .filter(|t| *t > 0);

        let secs = prev
            .map(|p| now.duration_since(p.at).as_secs_f64())
            .filter(|s| *s > 0.0);
        let counters = parse::net_dev(&self.read("proc/net/dev"));
        let mut net = Vec::new();
        for (name, rx, tx) in &counters {
            if name == "lo" {
                continue;
            }
            let dir = format!("sys/class/net/{name}");
            let state = self.read(&format!("{dir}/operstate"));
            if state.trim() == "down" {
                continue;
            }
            let rate = |now: u64, then: Option<u64>| -> Option<f64> {
                Some(now.checked_sub(then?)? as f64 / secs?)
            };
            let before = prev.and_then(|p| p.net.get(name));
            net.push(json!({
                "name": name,
                "kind": self.net_kind(&dir),
                "rx": rate(*rx, before.map(|b| b.0)),
                "tx": rate(*tx, before.map(|b| b.1)),
            }));
        }
        // Busiest first; by name among equals.
        let traffic = |v: &Value| v["rx"].as_f64().unwrap_or(0.0) + v["tx"].as_f64().unwrap_or(0.0);
        net.sort_by(|a, b| {
            traffic(b)
                .total_cmp(&traffic(a))
                .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
        });

        let (processes, ticks) = self.processes(prev.map(|p| &p.procs), all_ticks);

        let memory = parse::meminfo(&self.read("proc/meminfo"));
        let load = parse::loadavg(&self.read("proc/loadavg"));
        let uptime = self
            .read("proc/uptime")
            .split_ascii_whitespace()
            .next()
            .and_then(|s| s.parse::<f64>().ok());
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        let value = json!({
            "at": at,
            "host": self.read("proc/sys/kernel/hostname").trim(),
            "uptime": uptime.map(|u| u as u64),
            "cpu": {
                "total": total_share,
                "cores": core_shares,
                "load": load,
                "mhz": self.mhz(cores.len()),
                "celsius": self.celsius(),
            },
            "memory": {
                "total": memory.total,
                "used": memory.used,
                "cached": memory.cached,
                "free": memory.free,
                "swapTotal": memory.swap_total,
                "swapUsed": memory.swap_used,
            },
            "net": net,
            "processes": processes,
        });

        self.prev = Some(Previous {
            at: now,
            cpu,
            cores,
            net: counters
                .into_iter()
                .map(|(n, rx, tx)| (n, (rx, tx)))
                .collect(),
            procs: ticks,
        });
        value
    }

    fn processes(
        &self,
        prev: Option<&HashMap<(u32, u64), u64>>,
        all_ticks: Option<u64>,
    ) -> (Vec<Process>, HashMap<(u32, u64), u64>) {
        let mut out = Vec::new();
        let mut ticks = HashMap::new();
        let Ok(dir) = std::fs::read_dir(self.root.join("proc")) else {
            return (out, ticks);
        };
        for entry in dir.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            // A process that exits while being read is skipped.
            let Some(stat) = parse::pid_stat(&self.read(&format!("proc/{pid}/stat"))) else {
                continue;
            };
            // A zombie has exited: it is not listed, so a terminated
            // process its parent has not reaped yet is gone here too.
            if stat.kernel_thread || stat.exited {
                continue;
            }
            let (uid, rss) = parse::pid_status(&self.read(&format!("proc/{pid}/status")));
            let Some(uid) = uid else { continue };
            let cmdline =
                std::fs::read(self.root.join(format!("proc/{pid}/cmdline"))).unwrap_or_default();
            let (program, args) = parse::cmdline(&cmdline);
            let own = uid == self.own_uid;
            let cpu = match (prev.and_then(|p| p.get(&(pid, stat.start))), all_ticks) {
                (Some(before), Some(all)) => {
                    Some((stat.ticks.saturating_sub(*before) as f64 / all as f64).clamp(0.0, 1.0))
                }
                _ => None,
            };
            ticks.insert((pid, stat.start), stat.ticks);
            out.push(Process {
                pid,
                start: stat.start,
                guard: own
                    .then(|| parse::guard(pid, self.own_pid, &stat.comm, &program))
                    .flatten()
                    .map(Guard::name),
                name: stat.comm,
                args,
                uid,
                user: self
                    .users
                    .get(&uid)
                    .cloned()
                    .unwrap_or_else(|| uid.to_string()),
                own,
                cpu,
                rss,
            });
        }
        (out, ticks)
    }

    fn net_kind(&self, dir: &str) -> &'static str {
        if self.exists(&format!("{dir}/wireless")) || self.exists(&format!("{dir}/phy80211")) {
            "wifi"
        } else if self.exists(&format!("{dir}/bridge")) {
            "bridge"
        } else if self.exists(&format!("{dir}/tun_flags")) {
            "tunnel"
        } else if self.exists(&format!("{dir}/device")) {
            "ethernet"
        } else {
            "virtual"
        }
    }

    /// The mean current frequency of the cores that report one.
    fn mhz(&self, cores: usize) -> Option<u64> {
        let khz: Vec<u64> = (0..cores)
            .filter_map(|i| {
                self.read(&format!(
                    "sys/devices/system/cpu/cpu{i}/cpufreq/scaling_cur_freq"
                ))
                .trim()
                .parse()
                .ok()
            })
            .collect();
        (!khz.is_empty()).then(|| khz.iter().sum::<u64>() / khz.len() as u64 / 1000)
    }

    /// The CPU package's temperature: Intel's coretemp package sensor,
    /// AMD's k10temp Tctl, else the first ACPI thermal zone.
    fn celsius(&self) -> Option<f64> {
        let Ok(dir) = std::fs::read_dir(self.root.join("sys/class/hwmon")) else {
            return None;
        };
        let mut found: HashMap<&str, f64> = HashMap::new();
        for entry in dir.flatten() {
            let name = entry.file_name();
            let base = format!("sys/class/hwmon/{}", name.to_string_lossy());
            let chip = self.read(&format!("{base}/name"));
            let (chip, label) = match chip.trim() {
                "coretemp" => ("coretemp", "Package id 0"),
                "k10temp" => ("k10temp", "Tctl"),
                "acpitz" => ("acpitz", ""),
                _ => continue,
            };
            for i in 1..=64 {
                let input = self.read(&format!("{base}/temp{i}_input"));
                if input.is_empty() {
                    continue;
                }
                let this = self.read(&format!("{base}/temp{i}_label"));
                if label.is_empty() || this.trim() == label {
                    if let Ok(milli) = input.trim().parse::<f64>() {
                        found.entry(chip).or_insert(milli / 1000.0);
                    }
                    break;
                }
            }
        }
        ["coretemp", "k10temp", "acpitz"]
            .iter()
            .find_map(|c| found.get(c).copied())
    }
}

/// What a kill came to.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    Sent,
    /// Exited already (or the PID is another process's now).
    Gone,
    /// Another user's process (PID 1 included): never signalled.
    NotYours,
    /// Guarded, and the call did not say `guarded: true`.
    Guarded,
    /// The kernel refused (EPERM).
    NotPermitted,
}

/// Sends SIGTERM (or SIGKILL with `force`) to process `pid` if it is still
/// the one that started at `start`, is the user's own, and is not guarded
/// unless `guarded`.
pub fn kill(
    root: &Path,
    own_pid: u32,
    own_uid: u32,
    pid: u32,
    start: u64,
    force: bool,
    guarded: bool,
) -> Outcome {
    use rustix::io::Errno;
    use rustix::process::{pidfd_open, pidfd_send_signal, Pid, PidfdFlags, Signal};

    if pid <= 1 {
        return Outcome::NotYours;
    }
    let Some(raw) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return Outcome::Gone;
    };
    // Opened first: from here the fd names this process even if it exits
    // and its PID is reused, so the checks below are about what is
    // signalled.
    let fd = match pidfd_open(raw, PidfdFlags::empty()) {
        Ok(fd) => fd,
        Err(Errno::SRCH) => return Outcome::Gone,
        Err(Errno::PERM) => return Outcome::NotPermitted,
        Err(_) => return Outcome::Gone,
    };
    let read = |file: &str| {
        std::fs::read_to_string(root.join(format!("proc/{pid}/{file}"))).unwrap_or_default()
    };
    let Some(stat) = parse::pid_stat(&read("stat")) else {
        return Outcome::Gone;
    };
    if stat.start != start || stat.exited {
        return Outcome::Gone;
    }
    let (uid, _) = parse::pid_status(&read("status"));
    if uid != Some(own_uid) {
        return Outcome::NotYours;
    }
    let cmdline = std::fs::read(root.join(format!("proc/{pid}/cmdline"))).unwrap_or_default();
    let (program, _) = parse::cmdline(&cmdline);
    if !guarded && parse::guard(pid, own_pid, &stat.comm, &program).is_some() {
        return Outcome::Guarded;
    }
    let signal = if force { Signal::KILL } else { Signal::TERM };
    match pidfd_send_signal(&fd, signal) {
        Ok(()) => Outcome::Sent,
        Err(Errno::PERM) => Outcome::NotPermitted,
        Err(_) => Outcome::Gone,
    }
}

/// The running watches, by id.
#[derive(Default)]
pub struct Sysmon {
    next: AtomicU64,
    watches: Mutex<HashMap<u64, JoinHandle<()>>>,
}

impl Sysmon {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn watch(self: &Arc<Self>, peer: Arc<Peer>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let me = self.clone();
        let task = tokio::spawn(async move {
            tokio::select! {
                () = run(id, peer.clone()) => {}
                () = peer.closed() => {}
            }
            me.lock().remove(&id);
        });
        self.lock().insert(id, task);
        id
    }

    fn unwatch(&self, id: u64) {
        if let Some(task) = self.lock().remove(&id) {
            task.abort();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<u64, JoinHandle<()>>> {
        self.watches.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Samples until the client stops listening.
async fn run(id: u64, peer: Arc<Peer>) {
    let mut sampler = Some(Sampler::new(
        "/",
        std::process::id(),
        rustix::process::getuid().as_raw(),
    ));
    let mut wait = FIRST;
    loop {
        let Some(mut s) = sampler.take() else { return };
        let Ok((s, mut sample)) = tokio::task::spawn_blocking(move || {
            let v = s.sample(Instant::now());
            (s, v)
        })
        .await
        else {
            return;
        };
        sampler = Some(s);
        sample["watch"] = json!(id);
        if !peer.notify("sysmon.sample", sample).await {
            return;
        }
        tokio::time::sleep(wait).await;
        wait = EVERY;
    }
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchParams {
    watch: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct KillParams {
    pid: u32,
    start: u64,
    #[serde(default)]
    force: bool,
    #[serde(default)]
    guarded: bool,
}

/// What `sysmon.about` reads besides files.
pub struct AboutSources {
    pub hypr: crate::hypr::Hypr,
    /// `terminal.command`'s program.
    pub terminal: Option<String>,
    pub config: crate::config::AboutConfig,
}

/// The About view's facts: the files on a blocking thread while Hyprland
/// is asked for its version and monitors; a failure drops only its part.
async fn about_answer(sources: Arc<AboutSources>) -> Value {
    let inputs = about::Inputs {
        root: PathBuf::from("/"),
        uid: rustix::process::getuid().as_raw(),
        terminal: sources.terminal.clone(),
        rev: sources.config.rev.clone(),
        pci_ids: sources.config.pci_ids.as_ref().map(PathBuf::from),
        locale: ["LC_ALL", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())),
        shell_env: std::env::var("SHELL").ok(),
    };
    let files = tokio::task::spawn_blocking(move || about::read(&inputs));
    let (files, version, monitors) =
        tokio::join!(files, sources.hypr.version(), sources.hypr.monitors());
    let mut out = files.unwrap_or_default();
    if let Some(v) = version.ok().as_ref().and_then(about::hyprland_version) {
        out.insert("hyprland".into(), json!(v));
    }
    if let Ok(m) = monitors {
        let d = about::displays(&m);
        if !d.is_empty() {
            out.insert("displays".into(), json!(d));
        }
    }
    Value::Object(out)
}

pub fn register(registry: &mut Registry, sysmon: Arc<Sysmon>, about: AboutSources) {
    let about = Arc::new(about);
    registry.register("sysmon.about", move |_: NoParams| {
        let about = about.clone();
        async move { Ok::<_, RpcError>(about_answer(about).await) }
    });

    let s = sysmon.clone();
    registry.register_peer("sysmon.watch", move |_: NoParams, peer| {
        let id = s.watch(peer);
        async move { Ok::<_, RpcError>(json!({ "watch": id })) }
    });

    let s = sysmon;
    registry.register("sysmon.unwatch", move |p: WatchParams| {
        s.unwatch(p.watch);
        async { Ok::<_, RpcError>(Value::Null) }
    });

    registry.register("sysmon.kill", move |p: KillParams| async move {
        let outcome = tokio::task::spawn_blocking(move || {
            kill(
                Path::new("/"),
                std::process::id(),
                rustix::process::getuid().as_raw(),
                p.pid,
                p.start,
                p.force,
                p.guarded,
            )
        })
        .await
        .map_err(|e| RpcError::internal(e.to_string()))?;
        Ok::<_, RpcError>(json!({ "outcome": outcome }))
    });
}
