//! Parsers for the `/proc` files the system monitor reads. Each is a pure
//! function over a file's text, so the tests feed them fixtures.

use std::collections::HashMap;

/// One CPU's (or all CPUs') time from a `/proc/stat` line, in USER_HZ
/// ticks. `busy` is everything but idle and iowait.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTimes {
    pub busy: u64,
    pub total: u64,
}

impl CpuTimes {
    /// The busy share of the time between `prev` and `self`, 0..1; `None`
    /// when no time passed (or the counters went backwards).
    pub fn share_since(&self, prev: &CpuTimes) -> Option<f64> {
        let total = self.total.checked_sub(prev.total)?;
        if total == 0 {
            return None;
        }
        let busy = self.busy.saturating_sub(prev.busy);
        Some((busy as f64 / total as f64).clamp(0.0, 1.0))
    }
}

/// `/proc/stat`: the `cpu` line (all CPUs) and the `cpuN` lines, in order.
pub fn stat(text: &str) -> (CpuTimes, Vec<CpuTimes>) {
    let mut all = CpuTimes::default();
    let mut cores = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_ascii_whitespace();
        let Some(name) = fields.next() else { continue };
        if !name.starts_with("cpu") {
            continue;
        }
        // user nice system idle iowait irq softirq steal; guest and
        // guest_nice are already counted in user and nice.
        let v: Vec<u64> = fields.take(8).map(|f| f.parse().unwrap_or(0)).collect();
        let total: u64 = v.iter().sum();
        let idle = v.get(3).copied().unwrap_or(0) + v.get(4).copied().unwrap_or(0);
        let times = CpuTimes {
            busy: total.saturating_sub(idle),
            total,
        };
        if name == "cpu" {
            all = times;
        } else {
            cores.push(times);
        }
    }
    (all, cores)
}

/// `/proc/loadavg`: the 1, 5 and 15 minute load averages.
pub fn loadavg(text: &str) -> [f64; 3] {
    let mut out = [0.0; 3];
    for (slot, field) in out.iter_mut().zip(text.split_ascii_whitespace()) {
        *slot = field.parse().unwrap_or(0.0);
    }
    out
}

/// Memory in bytes: `used`, `cached` and `free` add up to `total`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub total: u64,
    pub used: u64,
    pub cached: u64,
    pub free: u64,
    pub swap_total: u64,
    pub swap_used: u64,
}

/// `/proc/meminfo`. Used is what is not available; cached is the page
/// cache and reclaimable slab, less shared memory (which is not freed by
/// dropping caches, and counts as used).
pub fn meminfo(text: &str) -> Memory {
    let mut kb: HashMap<&str, u64> = HashMap::new();
    for line in text.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        if let Some(n) = rest.split_ascii_whitespace().next() {
            kb.insert(key, n.parse().unwrap_or(0));
        }
    }
    let get = |k: &str| kb.get(k).copied().unwrap_or(0) * 1024;
    let total = get("MemTotal");
    let available = if kb.contains_key("MemAvailable") {
        get("MemAvailable")
    } else {
        get("MemFree") + get("Cached")
    }
    .min(total);
    let used = total - available;
    let cached = (get("Cached") + get("SReclaimable"))
        .saturating_sub(get("Shmem"))
        .min(available);
    let swap_total = get("SwapTotal");
    Memory {
        total,
        used,
        cached,
        free: available - cached,
        swap_total,
        swap_used: swap_total.saturating_sub(get("SwapFree")),
    }
}

/// `/proc/net/dev`: each interface's received and sent byte counters.
pub fn net_dev(text: &str) -> Vec<(String, u64, u64)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let v: Vec<u64> = rest
            .split_ascii_whitespace()
            .map(|f| f.parse().unwrap_or(0))
            .collect();
        if v.len() < 9 {
            continue;
        }
        out.push((name.trim().to_owned(), v[0], v[8]));
    }
    out
}

/// What the monitor needs from `/proc/<pid>/stat`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PidStat {
    pub comm: String,
    /// utime + stime, in USER_HZ ticks.
    pub ticks: u64,
    /// Start time after boot, in ticks: with the PID, it names one process.
    pub start: u64,
    pub kernel_thread: bool,
    /// Exited and not yet reaped (state Z, or X): no signal can reach it.
    pub exited: bool,
}

const PF_KTHREAD: u64 = 0x0020_0000;

/// `/proc/<pid>/stat`. The name is in parentheses and may hold spaces and
/// parentheses itself, so the fields are counted from the last `)`.
pub fn pid_stat(text: &str) -> Option<PidStat> {
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    let comm = text.get(open + 1..close)?.to_owned();
    // After the name: state (field 3) onwards.
    let f: Vec<&str> = text.get(close + 1..)?.split_ascii_whitespace().collect();
    let num = |field: usize| -> Option<u64> { f.get(field - 3)?.parse().ok() };
    Some(PidStat {
        comm,
        ticks: num(14)? + num(15)?,
        start: num(22)?,
        kernel_thread: num(9)? & PF_KTHREAD != 0,
        exited: matches!(*f.first()?, "Z" | "X"),
    })
}

/// From `/proc/<pid>/status`: the real uid and the resident set in bytes
/// (0 when the process has none).
pub fn pid_status(text: &str) -> (Option<u32>, u64) {
    let mut uid = None;
    let mut rss = 0;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("Uid:") {
            uid = rest
                .split_ascii_whitespace()
                .next()
                .and_then(|u| u.parse().ok());
        } else if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = rest
                .split_ascii_whitespace()
                .next()
                .and_then(|n| n.parse::<u64>().ok())
                .unwrap_or(0)
                * 1024;
        }
    }
    (uid, rss)
}

/// The longest argument string sent for a process.
pub const MAX_ARGS: usize = 200;

/// `/proc/<pid>/cmdline`: the program's file name (argv[0] without its
/// directory) and the arguments after it, joined by spaces and cut to
/// `MAX_ARGS` characters.
pub fn cmdline(bytes: &[u8]) -> (String, String) {
    let text = String::from_utf8_lossy(bytes);
    let mut parts = text.split('\0').filter(|s| !s.is_empty());
    let argv0 = parts.next().unwrap_or("");
    let program = argv0.rsplit('/').next().unwrap_or(argv0).to_owned();
    let mut args = String::new();
    for part in parts {
        if !args.is_empty() {
            args.push(' ');
        }
        args.push_str(part);
        if args.chars().count() > MAX_ARGS {
            break;
        }
    }
    if args.chars().count() > MAX_ARGS {
        args = args.chars().take(MAX_ARGS).collect();
        args.push('…');
    }
    (program, args)
}

/// `/etc/passwd`: user names by uid.
pub fn passwd(text: &str) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    for line in text.lines() {
        let mut f = line.split(':');
        let (Some(name), _, Some(uid)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        if let Ok(uid) = uid.parse() {
            out.entry(uid).or_insert_with(|| name.to_owned());
        }
    }
    out
}

/// Why a process takes the extra step to kill: what killing it would take
/// down with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    /// This strata-core.
    Core,
    /// Quickshell: strata's shell.
    Shell,
    /// strata's other programs (strata-lock, the agent host, helpers).
    Strata,
    /// Hyprland: the session itself.
    Compositor,
    /// The user's service manager (`systemd --user`).
    Manager,
}

impl Guard {
    pub fn name(self) -> &'static str {
        match self {
            Guard::Core => "core",
            Guard::Shell => "shell",
            Guard::Strata => "strata",
            Guard::Compositor => "compositor",
            Guard::Manager => "manager",
        }
    }
}

/// Whether a process is guarded. `comm` is the kernel's (15-character)
/// name and `program` argv[0]'s file name; Nix wraps programs as
/// `.<name>-wrapped`, which both may show.
pub fn guard(pid: u32, own_pid: u32, comm: &str, program: &str) -> Option<Guard> {
    if pid == own_pid {
        return Some(Guard::Core);
    }
    let named = |name: &str| {
        let wrapped = format!(".{name}-wrapped");
        [comm, program]
            .iter()
            .any(|n| *n == name || *n == wrapped || (n.len() == 15 && wrapped.starts_with(*n)))
    };
    if named("quickshell") || named("qs") {
        Some(Guard::Shell)
    } else if named("Hyprland") {
        Some(Guard::Compositor)
    } else if comm == "systemd" {
        Some(Guard::Manager)
    } else if [comm, program]
        .iter()
        .any(|n| n.starts_with("strata") || n.starts_with(".strata"))
    {
        Some(Guard::Strata)
    } else {
        None
    }
}
