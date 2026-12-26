//! System-wide scheduler facts and knobs.

use serde::{Deserialize, Serialize};
use std::fs;
use std::io;

const AUTOGROUP: &str = "/proc/sys/kernel/sched_autogroup_enabled";

pub fn autogroup() -> Option<bool> {
    fs::read_to_string(AUTOGROUP)
        .ok()
        .map(|s| s.trim() != "0")
}

pub fn set_autogroup(enabled: bool) -> io::Result<()> {
    fs::write(AUTOGROUP, if enabled { "1" } else { "0" })
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SchedExt {
    /// `enabled`, `disabled`, `enabling`, `disabling`.
    pub state: String,
    /// Name of the loaded BPF scheduler, when there is one.
    pub ops: Option<String>,
}

impl SchedExt {
    pub fn is_active(&self) -> bool {
        self.state == "enabled"
    }
}

/// `None` when the kernel has no sched_ext support.
pub fn sched_ext() -> Option<SchedExt> {
    let state = crate::procfs::read_small("/sys/kernel/sched_ext/state").ok()?;
    let ops = crate::procfs::read_small("/sys/kernel/sched_ext/root/ops")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    Some(SchedExt {
        state: state.trim().to_owned(),
        ops,
    })
}

/// The distinct cpufreq governors in use, e.g. `["powersave"]`.
pub fn cpu_governors() -> Vec<String> {
    let Ok(entries) = fs::read_dir("/sys/devices/system/cpu/cpufreq") else {
        return Vec::new();
    };
    let mut govs: Vec<String> = entries
        .flatten()
        .filter_map(|e| fs::read_to_string(e.path().join("scaling_governor")).ok())
        .map(|g| g.trim().to_owned())
        .collect();
    govs.sort();
    govs.dedup();
    govs
}

/// The cpufreq driver, e.g. `intel_pstate`, and its energy/performance
/// preference when it has one.
pub fn cpufreq_driver() -> Option<(String, Option<String>)> {
    let dir = std::path::Path::new("/sys/devices/system/cpu/cpu0/cpufreq");
    let read = |f: &str| fs::read_to_string(dir.join(f)).ok().map(|s| s.trim().to_owned());
    Some((read("scaling_driver")?, read("energy_performance_preference")))
}

/// Why uclamp has no effect with this cpufreq driver, if the driver says.
/// Active-mode pstate drivers pick frequencies in hardware (HWP); the
/// governor name doesn't mean what it does under acpi-cpufreq.
pub fn pstate_picks_frequency(driver: Option<&(String, Option<String>)>) -> Option<String> {
    let (name, epp) = driver?;
    (name == "intel_pstate" || name == "amd-pstate-epp").then(|| {
        let epp = epp.as_deref().map(|e| format!(" (EPP {e})")).unwrap_or_default();
        format!("{name} picks frequencies itself{epp}")
    })
}

/// `some avg10` from a /proc/pressure file (`cpu`, `memory`, `io`), in percent.
pub fn psi_some_avg10(resource: &str) -> Option<f64> {
    parse_psi_some_avg10(&crate::procfs::read_small(format!("/proc/pressure/{resource}")).ok()?)
}

pub(crate) fn parse_psi_some_avg10(s: &str) -> Option<f64> {
    let line = s.lines().find(|l| l.starts_with("some "))?;
    line.split_ascii_whitespace()
        .find_map(|f| f.strip_prefix("avg10="))?
        .parse()
        .ok()
}

/// uclamp only steers CPU frequency under the schedutil governor.
pub fn uclamp_effective() -> bool {
    cpu_governors().iter().any(|g| g == "schedutil")
}

const IOCOST_QOS: &str = "/sys/fs/cgroup/io.cost.qos";

/// Whether `uid`'s user manager hands the io controller to its units;
/// without it, `IOWeight=` on apps is accepted and does nothing. `None`
/// when that manager isn't running.
pub fn user_io_delegated(uid: u32) -> Option<bool> {
    let path = format!("/sys/fs/cgroup/user.slice/user-{uid}.slice/user@{uid}.service/cgroup.subtree_control");
    fs::read_to_string(path).ok().map(|s| s.split_ascii_whitespace().any(|c| c == "io"))
}

/// Kernel memory-management settings that shape how the desktop feels
/// under memory pressure, as one line for `status`.
pub fn memory_facts() -> Option<String> {
    let read = |p: &str| fs::read_to_string(p).ok().map(|s| s.trim().to_owned());
    let mut parts = Vec::new();
    if let Some(mask) = read("/sys/kernel/mm/lru_gen/enabled") {
        let on = u32::from_str_radix(mask.trim_start_matches("0x"), 16).is_ok_and(|m| m != 0);
        let ttl = read("/sys/kernel/mm/lru_gen/min_ttl_ms").unwrap_or_else(|| "?".into());
        parts.push(if on { format!("MGLRU on, working set kept {ttl} ms") } else { "MGLRU off".into() });
    }
    let thp = |f: &str| read(&format!("/sys/kernel/mm/transparent_hugepage/{f}")).and_then(|s| active_io_scheduler(&s));
    if let (Some(en), Some(defrag)) = (thp("enabled"), thp("defrag")) {
        parts.push(format!("THP {en}, defrag {defrag}"));
    }
    if let Some(sw) = read("/proc/sys/vm/swappiness") {
        parts.push(format!("swappiness {sw}"));
    }
    (!parts.is_empty()).then(|| parts.join("; "))
}

/// A whole block device and which I/O priority levers it honours.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Disk {
    pub name: String,
    /// `MAJ:MIN`
    pub dev: String,
    pub scheduler: String,
    pub iocost: bool,
}

impl Disk {
    /// Per-task `io` priorities: bfq honours the class and the level,
    /// mq-deadline the class only (rt before be before idle). `none` and
    /// kyber ignore them.
    pub fn honours_ioprio(&self) -> bool {
        matches!(self.scheduler.as_str(), "bfq" | "mq-deadline")
    }

    /// `IOWeight=` works under bfq or with iocost enabled.
    pub fn honours_io_weight(&self) -> bool {
        self.scheduler == "bfq" || self.iocost
    }

    pub fn lever(&self) -> &'static str {
        match (self.scheduler.as_str(), self.iocost) {
            ("bfq", _) => "io priorities and IOWeight",
            ("mq-deadline", true) => "io priority classes (rt, be, idle) and IOWeight (iocost)",
            ("mq-deadline", false) => "io priority classes (rt, be, idle); IOWeight is ignored",
            (_, true) => "IOWeight (iocost)",
            (_, false) => "nothing: io priorities and IOWeight are ignored",
        }
    }
}

/// Real block devices (no loop, ram, zram, optical).
pub fn disks() -> Vec<Disk> {
    let Ok(entries) = fs::read_dir("/sys/block") else {
        return Vec::new();
    };
    let iocost = iocost_state();
    let mut out: Vec<Disk> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if ["loop", "ram", "zram", "sr"].iter().any(|p| name.starts_with(p)) {
                return None;
            }
            let sched = fs::read_to_string(e.path().join("queue/scheduler")).ok()?;
            let dev = fs::read_to_string(e.path().join("dev")).ok()?.trim().to_owned();
            Some(Disk {
                iocost: iocost.iter().any(|(d, on)| *d == dev && *on),
                scheduler: active_io_scheduler(&sched)?,
                name,
                dev,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn active_io_scheduler(s: &str) -> Option<String> {
    let start = s.find('[')?;
    let end = s[start..].find(']')? + start;
    Some(s[start + 1..end].to_owned())
}

/// `(MAJ:MIN, enabled)` from io.cost.qos; empty when iocost was never set up.
fn iocost_state() -> Vec<(String, bool)> {
    fs::read_to_string(IOCOST_QOS)
        .map(|s| parse_iocost_qos(&s))
        .unwrap_or_default()
}

fn parse_iocost_qos(s: &str) -> Vec<(String, bool)> {
    s.lines()
        .filter_map(|l| {
            let mut parts = l.split_ascii_whitespace();
            let dev = parts.next()?.to_owned();
            let on = parts.any(|p| p == "enable=1");
            Some((dev, on))
        })
        .collect()
}

pub fn set_iocost(dev: &str, enable: bool) -> io::Result<()> {
    fs::write(IOCOST_QOS, format!("{dev} enable={}", enable as u8))
}

/// Disks that ignore per-task I/O priorities, as "name (scheduler)".
pub fn ioprio_ignored_on() -> Vec<String> {
    disks()
        .into_iter()
        .filter(|d| !d.honours_ioprio())
        .map(|d| format!("{} ({})", d.name, d.scheduler))
        .collect()
}

/// Disks that ignore `IOWeight=`.
pub fn io_weight_ignored_on() -> Vec<String> {
    disks()
        .into_iter()
        .filter(|d| !d.honours_io_weight())
        .map(|d| format!("{} ({}, no iocost)", d.name, d.scheduler))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_active_scheduler() {
        assert_eq!(super::active_io_scheduler("[none] mq-deadline kyber bfq\n").as_deref(), Some("none"));
        assert_eq!(super::active_io_scheduler("none mq-deadline kyber [bfq]\n").as_deref(), Some("bfq"));
        assert_eq!(super::active_io_scheduler("none\n"), None);
    }

    #[test]
    fn parses_iocost_qos() {
        let qos = "259:0 enable=1 ctrl=auto rpct=0.00 rlat=250000\n8:0 enable=0 ctrl=auto\n";
        assert_eq!(
            super::parse_iocost_qos(qos),
            vec![("259:0".to_owned(), true), ("8:0".to_owned(), false)]
        );
        assert!(super::parse_iocost_qos("").is_empty());
    }

    #[test]
    fn levers_per_disk_scheduler() {
        let disk = |scheduler: &str, iocost| super::Disk { name: "x".into(), dev: "1:0".into(), scheduler: scheduler.into(), iocost };
        assert!(disk("bfq", false).honours_ioprio() && disk("bfq", false).honours_io_weight());
        // mq-deadline serves rt, then be, then idle requests; it has no weights of its own.
        assert!(disk("mq-deadline", false).honours_ioprio() && !disk("mq-deadline", false).honours_io_weight());
        assert!(disk("mq-deadline", false).lever().starts_with("io priority classes"));
        assert!(!disk("none", false).honours_ioprio() && !disk("kyber", true).honours_ioprio());
        assert_eq!(disk("none", true).lever(), "IOWeight (iocost)");
        assert!(disk("none", false).lever().starts_with("nothing"));
    }
}
