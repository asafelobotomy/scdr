//! What the settings pages show about scdr's scheduler: whether scx_devbox
//! is installed and can run here, and what each of its modes is for.

use crate::config::policy::Mode;
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct SchedulerInfo {
    /// Short name as the config takes it.
    pub name: &'static str,
    pub installed: bool,
    /// The kernel can run sched_ext schedulers.
    pub supported: bool,
    pub description: &'static str,
    pub modes: Vec<ModeInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModeInfo {
    pub name: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

pub fn inventory() -> SchedulerInfo {
    SchedulerInfo {
        name: "devbox",
        installed: crate::policy::devbox::installed(),
        supported: crate::system::sched_ext().is_some(),
        description: "scdr's own scheduler: the focused app and short tasks first, builds and indexers wait, \
                      and it follows what scdr knows about each program. Its mode changes on the fly.",
        modes: Mode::ALL.iter().map(|m| mode_info(*m)).collect(),
    }
}

pub fn mode_info(m: Mode) -> ModeInfo {
    let (label, description) = match m {
        Mode::Auto => ("Automatic", "scdr picks: gaming while a game runs, power saving on the power-saver profile, throughput while the screen is locked, desktop otherwise."),
        Mode::Desktop => ("Desktop", "Balanced: the focused app and short tasks stay quick while builds use what is left."),
        Mode::Gaming => ("Gaming", "Shorter slices and a higher frequency floor for the game; background work waits longer."),
        Mode::Throughput => ("Throughput", "Longer slices and fewer preemptions so builds and batch jobs finish sooner."),
        Mode::Powersave => ("Power saving", "Lower frequency targets and fewer wake-ups; still keeps the focused app ahead."),
        Mode::Lowlatency => ("Low latency", "The shortest slices and quickest preemption, for audio work; costs some throughput."),
    };
    ModeInfo { name: m.name(), label, description }
}

/// Whether an executable of this name is in `$PATH` (or /usr/bin).
pub fn on_path(bin: &str) -> bool {
    // A service can run without PATH: the usual folders still count then.
    crate::uq_fs::on_path(bin) || crate::uq_fs::find_on_path_in(bin, std::ffi::OsStr::new("/usr/local/bin:/usr/bin")).is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_mode_is_described() {
        let inv = super::inventory();
        assert_eq!(inv.modes.len(), crate::config::policy::MODES.len());
        assert!(inv.modes.iter().all(|m| !m.label.is_empty() && !m.description.is_empty()));
    }
}
