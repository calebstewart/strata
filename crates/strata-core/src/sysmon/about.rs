//! The system monitor's About view: what this machine is, read once when
//! the view is first shown (`sysmon.about`), not with every sample.
//!
//! Everything is read from files under a root (`/` but in tests) and fails
//! soft: a fact that cannot be read is left out of the answer, and the
//! shell drops its line. Nothing is shelled out to. Hyprland's version and
//! monitors come from its socket, in `register` (mod.rs).

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

/// What `read` needs besides the files.
pub struct Inputs {
    pub root: PathBuf,
    pub uid: u32,
    /// The terminal strata starts (`terminal.command`'s program).
    pub terminal: Option<String>,
    /// strata's commit, from the package (`about.rev`).
    pub rev: Option<String>,
    /// A `pci.ids` to name GPUs from (`about.pciIds`); the usual system
    /// paths are tried after it.
    pub pci_ids: Option<PathBuf>,
    /// `$LC_ALL` or `$LANG`.
    pub locale: Option<String>,
    /// `$SHELL`, used when the passwd entry has none.
    pub shell_env: Option<String>,
}

/// Where `pci.ids` usually is, after the configured one.
const PCI_IDS: [&str; 3] = [
    "run/current-system/sw/share/hwdata/pci.ids",
    "usr/share/hwdata/pci.ids",
    "usr/share/misc/pci.ids",
];

/// At most this many disks are listed.
const MAX_DISKS: usize = 6;

/// The facts that come from files, as `sysmon.about` answers them (with
/// `hyprland` and `displays` added by the caller). Every key is optional.
pub fn read(inputs: &Inputs) -> Map<String, Value> {
    let root = inputs.root.as_path();
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap_or_default();
    let mut out = Map::new();
    let mut put = |k: &str, v: Option<Value>| {
        if let Some(v) = v {
            out.insert(k.into(), v);
        }
    };

    put("os", os_release(&read("etc/os-release")).map(Value::from));
    put(
        "kernel",
        nonempty(read("proc/sys/kernel/osrelease")).map(Value::from),
    );
    put(
        "strata",
        Some(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "rev": inputs.rev.as_deref().and_then(|r| nonempty(r.to_owned())),
        })),
    );
    let shell = passwd_shell(&read("etc/passwd"), inputs.uid)
        .or_else(|| inputs.shell_env.clone())
        .and_then(|s| program_name(&s));
    put("shell", shell.map(Value::from));
    put(
        "terminal",
        inputs
            .terminal
            .as_deref()
            .and_then(program_name)
            .map(Value::from),
    );
    put(
        "locale",
        inputs.locale.clone().and_then(nonempty).map(Value::from),
    );
    put(
        "model",
        model(
            &read("sys/class/dmi/id/sys_vendor"),
            &read("sys/class/dmi/id/product_name"),
            &read("sys/class/dmi/id/product_version"),
        )
        .map(Value::from),
    );
    put("cpu", cpu(root, &read("proc/cpuinfo")));
    put("gpus", gpus(root, inputs.pci_ids.as_deref()));
    put("memory", memory(&read("proc/meminfo"), &read("proc/swaps")));
    put("battery", battery(root));
    put(
        "disks",
        Some(Value::from(disks(&read("proc/self/mounts"), |mount| {
            statvfs(&root.join(mount.trim_start_matches('/')))
        })))
        .filter(|v| v.as_array().is_some_and(|a| !a.is_empty())),
    );
    out
}

fn nonempty(s: String) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// A program's name from its path: `/nix/store/…-zsh-5.9/bin/zsh` → `zsh`.
pub fn program_name(path: &str) -> Option<String> {
    let name = path.trim().rsplit('/').next()?.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// `/etc/os-release`'s PRETTY_NAME, else NAME and VERSION.
pub fn os_release(text: &str) -> Option<String> {
    let mut fields = BTreeMap::new();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        let v = v
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
            .unwrap_or(v);
        fields.insert(k.trim(), v.replace("\\\"", "\"").replace("\\\\", "\\"));
    }
    let get = |k: &str| fields.get(k).filter(|v| !v.trim().is_empty()).cloned();
    get("PRETTY_NAME").or_else(|| {
        let name = get("NAME")?;
        Some(match get("VERSION") {
            Some(v) => format!("{name} {v}"),
            None => name,
        })
    })
}

/// The login shell of `uid` in `/etc/passwd`.
pub fn passwd_shell(text: &str, uid: u32) -> Option<String> {
    text.lines().find_map(|line| {
        let f: Vec<&str> = line.split(':').collect();
        (f.len() >= 7 && f[2].parse::<u32>().ok() == Some(uid))
            .then(|| f[6].trim().to_owned())
            .filter(|s| !s.is_empty())
    })
}

/// What firmware fills DMI fields with when it has nothing to say.
fn placeholder(s: &str) -> bool {
    let l = s.trim().to_ascii_lowercase();
    l.is_empty()
        || [
            "to be filled by o.e.m.",
            "default string",
            "system product name",
            "system manufacturer",
            "system version",
            "not applicable",
            "not specified",
            "none",
            "o.e.m.",
            "oem",
            "unknown",
            "123456789",
        ]
        .contains(&l.as_str())
}

/// The machine's maker and model from DMI. Lenovo puts the machine type
/// (`21CB0028GE`) in product_name and the model in product_version; other
/// makers' product_version is a board revision, which is left out.
pub fn model(vendor: &str, name: &str, version: &str) -> Option<String> {
    let vendor = vendor.trim();
    let vendor = match vendor.to_ascii_lowercase().as_str() {
        "lenovo" => "Lenovo",
        "dell inc." => "Dell",
        "asustek computer inc." => "ASUS",
        "hewlett-packard" | "hp" => "HP",
        "micro-star international co., ltd." => "MSI",
        "gigabyte technology co., ltd." => "Gigabyte",
        "microsoft corporation" => "Microsoft",
        "apple inc." => "Apple",
        "acer" => "Acer",
        _ => vendor,
    };
    let vendor = (!placeholder(vendor)).then_some(vendor);
    let name = if vendor == Some("Lenovo") && !placeholder(version) {
        version.trim()
    } else {
        name.trim()
    };
    let name = (!placeholder(name)).then_some(name);
    match (vendor, name) {
        (Some(v), Some(n)) if n.to_lowercase().starts_with(&v.to_lowercase()) => Some(n.into()),
        (Some(v), Some(n)) => Some(format!("{v} {n}")),
        (None, Some(n)) => Some(n.into()),
        _ => None,
    }
}

/// The CPU's model as people name it: the trademarks, the clock and the
/// integrated graphics cut from cpuinfo's `model name`.
pub fn cpu_model(raw: &str) -> String {
    let mut s = raw
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("(tm)", "");
    for cut in [" @ ", " w/ ", " with "] {
        if let Some(i) = s.find(cut) {
            s.truncate(i);
        }
    }
    let mut words: Vec<&str> = s
        .split_whitespace()
        .filter(|w| *w != "CPU" && *w != "Processor")
        .collect();
    // "8-Core" and the like, at the end (AMD's desktop names).
    if words.last().is_some_and(|w| w.ends_with("-Core")) {
        words.pop();
    }
    words.join(" ")
}

/// `{ model, cores, threads, maxMhz }` from cpuinfo and cpufreq.
fn cpu(root: &Path, cpuinfo: &str) -> Option<Value> {
    let c = parse_cpuinfo(cpuinfo);
    let max_khz = (0..c.threads.max(1))
        .filter_map(|i| {
            std::fs::read_to_string(root.join(format!(
                "sys/devices/system/cpu/cpu{i}/cpufreq/cpuinfo_max_freq"
            )))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()
        })
        .max();
    if c.model.is_none() && c.threads == 0 {
        return None;
    }
    Some(json!({
        "model": c.model,
        "cores": (c.cores > 0).then_some(c.cores),
        "threads": (c.threads > 0).then_some(c.threads),
        "maxMhz": max_khz.map(|k| k / 1000),
    }))
}

#[derive(Debug, PartialEq, Eq, Default)]
pub struct CpuInfo {
    pub model: Option<String>,
    pub cores: usize,
    pub threads: usize,
}

/// Threads are processors; cores are the distinct (physical id, core id)
/// pairs, or the threads where cpuinfo does not say (ARM).
pub fn parse_cpuinfo(text: &str) -> CpuInfo {
    let mut out = CpuInfo::default();
    let mut cores = HashSet::new();
    let (mut phys, mut core) = (None::<String>, None::<String>);
    let mut flush = |phys: &mut Option<String>, core: &mut Option<String>| {
        if let Some(c) = core.take() {
            cores.insert((phys.take().unwrap_or_default(), c));
        }
        phys.take();
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once(':') else {
            if line.trim().is_empty() {
                flush(&mut phys, &mut core);
            }
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        match k {
            "processor" => out.threads += 1,
            "model name" | "Model" | "Hardware" if out.model.is_none() && !v.is_empty() => {
                out.model = Some(cpu_model(v));
            }
            "physical id" => phys = Some(v.into()),
            "core id" => core = Some(v.into()),
            _ => {}
        }
    }
    flush(&mut phys, &mut core);
    out.cores = if cores.is_empty() {
        out.threads
    } else {
        cores.len()
    };
    out
}

/// The short name of a GPU maker by PCI vendor id.
fn vendor_short(id: &str) -> Option<&'static str> {
    match id {
        "1002" => Some("AMD"),
        "8086" => Some("Intel"),
        "10de" => Some("NVIDIA"),
        "1af4" => Some("Virtio"),
        "15ad" => Some("VMware"),
        "1234" => Some("QEMU"),
        _ => None,
    }
}

/// The vendor's and the device's names in a `pci.ids` file, as far as it
/// has them.
pub fn pci_lookup(ids: &str, vendor: &str, device: &str) -> (Option<String>, Option<String>) {
    let mut in_vendor = false;
    let mut vendor_name = None;
    for line in ids.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if !line.starts_with('\t') {
            // A vendor line, or (at the end) a class list: "C 00  …".
            if in_vendor {
                break;
            }
            if let Some(rest) = line.strip_prefix(vendor) {
                if rest.starts_with(' ') {
                    in_vendor = true;
                    vendor_name = Some(rest.trim().to_owned());
                }
            }
        } else if in_vendor && !line.starts_with("\t\t") {
            if let Some(rest) = line[1..].strip_prefix(device) {
                if rest.starts_with(' ') {
                    return (vendor_name, Some(rest.trim().to_owned()));
                }
            }
        }
    }
    (vendor_name, None)
}

/// What a GPU is called: `pci.ids`' marketing name in brackets if it has
/// one (`Alder Lake-P GT2 [Iris Xe Graphics]` → `Iris Xe Graphics`), after
/// the maker's short name.
pub fn gpu_name(vendor_id: &str, vendor: Option<&str>, device: Option<&str>) -> Option<String> {
    let maker = vendor_short(vendor_id)
        .map(str::to_owned)
        .or_else(|| vendor.map(str::to_owned));
    let device = device.map(|d| match (d.find('['), d.rfind(']')) {
        (Some(a), Some(b)) if b > a + 1 => d[a + 1..b].trim().to_owned(),
        _ => d.trim().to_owned(),
    });
    match (maker, device) {
        (Some(m), Some(d)) if d.starts_with(&m) => Some(d),
        (Some(m), Some(d)) => Some(format!("{m} {d}")),
        (Some(m), None) => Some(m),
        (None, Some(d)) => Some(d),
        (None, None) => None,
    }
}

/// Each GPU once (a card's render and display nodes are one device):
/// `[{ name, driver }]`.
fn gpus(root: &Path, pci_ids: Option<&Path>) -> Option<Value> {
    let dir = std::fs::read_dir(root.join("sys/class/drm")).ok()?;
    let mut cards: Vec<String> = dir
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            n.strip_prefix("card")
                .is_some_and(|d| d.chars().all(|c| c.is_ascii_digit()) && !d.is_empty())
        })
        .collect();
    cards.sort_by_key(|n| n[4..].parse::<u32>().unwrap_or(u32::MAX));
    let ids: Option<String> = pci_ids
        .map(Path::to_path_buf)
        .into_iter()
        .chain(PCI_IDS.iter().map(|p| root.join(p)))
        .find_map(|p| std::fs::read_to_string(p).ok());
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for card in cards {
        let dev = root.join(format!("sys/class/drm/{card}/device"));
        let key = std::fs::canonicalize(&dev).unwrap_or_else(|_| dev.clone());
        if !seen.insert(key) {
            continue;
        }
        let hex = |f: &str| {
            std::fs::read_to_string(dev.join(f))
                .ok()
                .map(|s| s.trim().trim_start_matches("0x").to_ascii_lowercase())
                .filter(|s| !s.is_empty())
        };
        let (vendor, device) = (hex("vendor"), hex("device"));
        let driver = std::fs::read_to_string(dev.join("uevent"))
            .ok()
            .and_then(|u| {
                u.lines()
                    .find_map(|l| l.strip_prefix("DRIVER=").map(|d| d.trim().to_owned()))
            })
            .filter(|d| !d.is_empty());
        let (vname, dname) = match (&ids, &vendor, &device) {
            (Some(ids), Some(v), Some(d)) => pci_lookup(ids, v, d),
            _ => (None, None),
        };
        let name = vendor
            .as_deref()
            .and_then(|v| gpu_name(v, vname.as_deref(), dname.as_deref()));
        if name.is_none() && driver.is_none() {
            continue;
        }
        out.push(json!({ "name": name, "driver": driver }));
    }
    (!out.is_empty()).then(|| Value::from(out))
}

/// `{ total, swapTotal, zram }`.
fn memory(meminfo: &str, swaps: &str) -> Option<Value> {
    let m = super::parse::meminfo(meminfo);
    if m.total == 0 {
        return None;
    }
    let zram = swaps.lines().skip(1).any(|l| {
        l.split_whitespace()
            .next()
            .is_some_and(|d| d.starts_with("/dev/zram"))
    });
    Some(json!({
        "total": m.total,
        "swapTotal": (m.swap_total > 0).then_some(m.swap_total),
        "zram": zram,
    }))
}

/// The first system battery's wear: `{ health, cycles, designWh }`. The
/// charge is the overlay's, not repeated here. Peripherals' batteries
/// (`scope` Device: a mouse, a headset) are skipped.
fn battery(root: &Path) -> Option<Value> {
    let base = root.join("sys/class/power_supply");
    let mut names: Vec<String> = std::fs::read_dir(&base)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    names.sort();
    for name in names {
        let dir = base.join(&name);
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
        let num = |f: &str| read(f).trim().parse::<f64>().ok().filter(|n| *n > 0.0);
        if read("type").trim() != "Battery" || read("scope").trim() == "Device" {
            continue;
        }
        let (full, design) = match (num("energy_full"), num("energy_full_design")) {
            (Some(f), Some(d)) => (Some(f), Some(d)),
            _ => (num("charge_full"), num("charge_full_design")),
        };
        let health = full.zip(design).map(|(f, d)| f / d);
        let design_wh = num("energy_full_design")
            .map(|e| e / 1e6)
            .or_else(|| Some(num("charge_full_design")? * num("voltage_min_design")? / 1e12));
        let cycles = num("cycle_count").map(|c| c as u64);
        if health.is_none() && design_wh.is_none() && cycles.is_none() {
            continue;
        }
        return Some(json!({
            "health": health,
            "cycles": cycles,
            "designWh": design_wh.map(|w| (w * 10.0).round() / 10.0),
        }));
    }
    None
}

/// A mount table's escapes undone: `\040` is a space.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() {
            let oct = &b[i + 1..i + 4];
            if oct.iter().all(|c| (b'0'..=b'7').contains(c)) {
                let n = oct.iter().fold(0u32, |n, c| n * 8 + u32::from(c - b'0'));
                out.push(u8::try_from(n).unwrap_or(b'?'));
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Filesystems on block devices, one per device: its shortest mount point
/// (`/` over `/nix/store`, a btrfs volume's top over its subvolumes),
/// `/` first, then by mount point. `stat` gives a mount's (size, free)
/// bytes. `[{ mount, fs, size, free }]`.
pub fn disks(mounts: &str, stat: impl Fn(&str) -> Option<(u64, u64)>) -> Vec<Value> {
    let mut by_device: BTreeMap<String, (String, String)> = BTreeMap::new();
    for line in mounts.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        let [dev, mount, fs, ..] = f[..] else {
            continue;
        };
        if !dev.starts_with("/dev/") || dev.starts_with("/dev/loop") || fs == "squashfs" {
            continue;
        }
        let mount = unescape(mount);
        let entry = by_device
            .entry(dev.to_owned())
            .or_insert_with(|| (mount.clone(), fs.to_owned()));
        if mount.len() < entry.0.len() {
            *entry = (mount, fs.to_owned());
        }
    }
    let mut list: Vec<(String, String)> = by_device.into_values().collect();
    list.sort_by(|a, b| (a.0 != "/", &a.0).cmp(&(b.0 != "/", &b.0)));
    list.into_iter()
        .filter_map(|(mount, fs)| {
            let (size, free) = stat(&mount)?;
            (size > 0).then(|| json!({ "mount": mount, "fs": fs, "size": size, "free": free }))
        })
        .take(MAX_DISKS)
        .collect()
}

fn statvfs(path: &Path) -> Option<(u64, u64)> {
    let s = rustix::fs::statvfs(path).ok()?;
    let block = s.f_frsize.max(1);
    Some((s.f_blocks * block, s.f_bavail * block))
}

/// Hyprland's version from `j/version`: `version`, else `tag` without its
/// `v`.
pub fn hyprland_version(v: &Value) -> Option<String> {
    v["version"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            v["tag"]
                .as_str()
                .map(|t| t.trim_start_matches('v').to_owned())
                .filter(|s| !s.is_empty())
        })
}

/// The enabled monitors from `j/monitors`:
/// `[{ name, width, height, hz, scale, model }]`.
pub fn displays(monitors: &[crate::hypr::Monitor]) -> Vec<Value> {
    monitors
        .iter()
        .filter(|m| !m.disabled && m.width > 0 && m.height > 0)
        .map(|m| {
            let model = [m.make.trim(), m.model.trim()]
                .iter()
                .filter(|s| !s.is_empty())
                .copied()
                .collect::<Vec<_>>();
            // "Dell Inc. DELL U2723QE": the model alone when it names the
            // maker already.
            let model = match model[..] {
                [make, model]
                    if model.to_lowercase().starts_with(
                        &make.split_whitespace().next().unwrap_or("").to_lowercase(),
                    ) =>
                {
                    model.to_owned()
                }
                _ => model.join(" "),
            };
            json!({
                "name": m.name,
                "width": m.width,
                "height": m.height,
                "hz": (m.refresh_rate > 0.0).then(|| (m.refresh_rate * 100.0).round() / 100.0),
                "scale": (m.scale > 0.0).then_some(m.scale),
                "model": (!model.is_empty()).then_some(model),
            })
        })
        .collect()
}
