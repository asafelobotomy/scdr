//! System-wide scheduler policy: whether scdr's own sched_ext scheduler,
//! scx_uq, runs (from its systemd unit) and in which mode, and EEVDF's
//! own knobs while it doesn't. A scheduler someone else loaded is left
//! alone, and so is scx_uq stopped by hand (or ejected by the kernel)
//! until scdr's choice changes.

use crate::config::policy::Mode;
use crate::config::{Eevdf, EevdfConfig, SchedChoice, SchedExt};
use std::fs;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub mod scx_uq;
pub mod mode;

pub use mode::Context;

/// Set when a scheduler trial from the widget ends; the main loop then
/// calls [`Policy::forget_override`] before its next sync.
pub static FORGET_OVERRIDE: AtomicBool = AtomicBool::new(false);

/// A choice from `TryScheduler`, run instead of the config's until the
/// trial ends.
pub static TRIAL: Mutex<Option<SchedChoice>> = Mutex::new(None);

/// How long after a failed start scdr tries scx_uq again.
const RETRY: Duration = Duration::from_secs(60);

const BASE_SLICE: &str = "/sys/kernel/debug/sched/base_slice_ns";
const PREEMPT: &str = "/sys/kernel/debug/sched/preempt";

#[derive(Default)]
pub struct Policy {
    /// What scdr last brought about (or found already so).
    applied: Option<SchedChoice>,
    /// Our choice at the moment scx_uq went away without us.
    overridden: Option<SchedChoice>,
    failed_at: Option<Instant>,
    auto: mode::Auto,
    eevdf_original: Option<Eevdf>,
    eevdf_applied: Eevdf,
}

/// What a policy step decided.
#[derive(Debug, Default)]
pub struct Outcome {
    pub report: Vec<String>,
    /// The mode to send scx_uq while it runs (None: leave it at its own).
    pub mode: Option<Mode>,
}

impl Policy {
    /// Brings the system in line with the config.
    pub async fn sync(
        &mut self,
        bus: Option<&zbus::Connection>,
        sched_ext: &SchedExt,
        eevdf: &EevdfConfig,
        ctx: &Context<'_>,
    ) -> Outcome {
        let mut out = Outcome::default();
        let trial = *TRIAL.lock().unwrap();
        let want = trial.or_else(|| sched_ext.enable.then(|| sched_ext.choose(ctx.power_profile, ctx.gaming)));
        match (bus, want) {
            (Some(bus), Some(want)) => out.report.push(self.sync_scx(bus, want, trial.is_some()).await),
            (bus, None) => {
                if let Some(bus) = bus {
                    self.restore_scx(bus).await;
                }
                if let Some(line) = external_scheduler() {
                    out.report.push(line);
                }
            }
            (None, Some(_)) => out.report.push("sched_ext: unknown (no system bus; scheduler left as it is)".into()),
        }
        // Whoever started it, a running scx_uq gets a mode: the one
        // chosen, or the automatic one.
        if scx_uq::running() {
            let pinned = want.and_then(SchedChoice::mode).filter(|m| *m != Mode::Auto);
            let (m, why) = match pinned {
                Some(m) => (m, "chosen"),
                None => self.auto.pick(ctx, Instant::now()),
            };
            out.mode = Some(m);
            out.report.push(format!("scx_uq mode: {m} ({why})"));
        }
        // EEVDF knobs only matter while no sched_ext scheduler runs.
        let ext_running = crate::system::sched_ext().is_some_and(|s| s.is_active());
        let want = if ext_running { Eevdf::default() } else { eevdf.for_power(ctx.power_profile) };
        out.report.push(self.sync_eevdf(&want));
        out
    }

    async fn sync_scx(&mut self, bus: &zbus::Connection, want: SchedChoice, trial: bool) -> String {
        let kernel = crate::system::sched_ext();
        if kernel.is_none() {
            return "sched_ext: eevdf (this kernel can't run sched_ext schedulers)".into();
        }
        if let Some(line) = external_scheduler() {
            return line;
        }
        let want_uq = want != SchedChoice::Eevdf;
        // scx_uq under its old name, left running by the upgrade: starting scx_uq.service
        // replaces it (the units conflict); for EEVDF, stop it.
        if !want_uq && kernel.as_ref().is_some_and(scx_uq::is_old_name) {
            return match scx_uq::stop_old(bus).await {
                Ok(()) => "sched_ext: eevdf (stopped scx_devbox, scx_uq's old name)".into(),
                Err(e) => format!("sched_ext: scx_devbox (can't stop it: {e})"),
            };
        }
        let running = scx_uq::running();
        // scx_uq went away without us (systemctl stop, or the kernel
        // ejected it and its unit gave up): leave it until the choice changes.
        if self.applied.is_some_and(|a| a != SchedChoice::Eevdf) && want_uq && !running && !trial {
            tracing::info!("sched_ext: scx_uq stopped without scdr; leaving EEVDF until scdr's choice changes");
            self.overridden = Some(want);
            self.applied = None;
        }
        if self.overridden == Some(want) && !trial {
            return format!("sched_ext: eevdf (scx_uq stopped outside scdr; scdr would run {want})");
        }
        self.overridden = None;
        let label = if trial { "trial" } else { "by scdr" };
        if want_uq == running {
            self.applied = Some(want);
            self.failed_at = None;
            return format!("sched_ext: {} ({label})", if running { "scx_uq" } else { "eevdf" });
        }
        if want_uq && !scx_uq::installed() {
            return "sched_ext: eevdf (scx_uq isn't installed; install scx-uq)".into();
        }
        if self.failed_at.is_some_and(|t| t.elapsed() < RETRY) {
            return "sched_ext: eevdf (scx_uq didn't start; trying again in a minute)".into();
        }
        let result = if want_uq { scx_uq::start(bus).await } else { scx_uq::stop(bus).await };
        match result {
            Ok(()) => {
                tracing::info!("sched_ext: {} -> {}", if running { "scx_uq" } else { "eevdf" }, if want_uq { "scx_uq" } else { "eevdf" });
                self.applied = Some(want);
                self.failed_at = None;
                format!("sched_ext: {} ({label})", if want_uq { "scx_uq" } else { "eevdf" })
            }
            Err(e) => {
                tracing::warn!("[SCDR-002] sched_ext: can't switch to {want}: {e}");
                self.failed_at = Some(Instant::now());
                format!("sched_ext: {} (switch to {want} failed: {e})", if running { "scx_uq" } else { "eevdf" })
            }
        }
    }

    /// Stops scx_uq if scdr's choice ran it.
    async fn restore_scx(&mut self, bus: &zbus::Connection) {
        let Some(applied) = self.applied.take() else {
            return;
        };
        if applied != SchedChoice::Eevdf && scx_uq::running() {
            match scx_uq::stop(bus).await {
                Ok(()) => tracing::info!("sched_ext: stopped scx_uq"),
                Err(e) => tracing::warn!("[SCDR-003] sched_ext: can't stop scx_uq: {e}"),
            }
        }
    }

    fn sync_eevdf(&mut self, want: &Eevdf) -> String {
        let current = read_eevdf();
        let Some(current) = current else {
            return "eevdf: debugfs not available".into();
        };
        let original = self.eevdf_original.get_or_insert_with(|| current.clone()).clone();
        // Fields we no longer want go back to their original values.
        let target = Eevdf {
            base_slice_us: want.base_slice_us.or_else(|| {
                self.eevdf_applied.base_slice_us.and(original.base_slice_us)
            }),
            preempt: want.preempt.clone().or_else(|| {
                self.eevdf_applied.preempt.as_ref().and(original.preempt.clone())
            }),
        };
        write_eevdf(&current, &target);
        self.eevdf_applied = want.clone();
        let now = read_eevdf().unwrap_or_default();
        format!(
            "eevdf: base_slice={}us preempt={}{}",
            now.base_slice_us.map_or("?".into(), |s| s.to_string()),
            now.preempt.as_deref().unwrap_or("?"),
            if *want == Eevdf::default() { "" } else { " (by scdr)" }
        )
    }

    /// Forgets a hand stop (e.g. when a trial from the widget ends), so the
    /// next sync applies scdr's own choice again.
    pub fn forget_override_if_asked(&mut self) {
        if FORGET_OVERRIDE.swap(false, Ordering::Relaxed) {
            self.forget_override();
        }
    }

    pub fn forget_override(&mut self) {
        self.overridden = None;
        self.failed_at = None;
    }

    /// Puts back what scdr changed: EEVDF's knobs, and with `scheduler`
    /// (pausing) stops the scx_uq it ran. On shutdown scx_uq is left
    /// running: restarting scdrd (an upgrade) shouldn't send every task
    /// through the kernel's bypass mode twice.
    pub async fn restore(&mut self, bus: Option<&zbus::Connection>, scheduler: bool) {
        if let (Some(bus), true) = (bus, scheduler) {
            self.restore_scx(bus).await;
        }
        if let (Some(original), Some(current)) = (self.eevdf_original.take(), read_eevdf()) {
            if self.eevdf_applied != Eevdf::default() {
                write_eevdf(&current, &original);
                tracing::info!("eevdf: restored base_slice and preempt");
            }
        }
    }
}

/// The scheduler running now: scx_uq in some mode, or EEVDF.
pub fn current_scheduler() -> SchedChoice {
    if scx_uq::running() { SchedChoice::Uq(Mode::Auto) } else { SchedChoice::Eevdf }
}

/// Starts or stops scx_uq for a trial.
pub async fn switch_scheduler(bus: &zbus::Connection, to: &SchedChoice) -> zbus::Result<()> {
    if let Some(line) = external_scheduler() {
        return Err(zbus::Error::Failure(line));
    }
    match (to, scx_uq::running()) {
        (SchedChoice::Eevdf, true) => scx_uq::stop(bus).await,
        (SchedChoice::Uq(_), false) => scx_uq::start(bus).await,
        _ => Ok(()),
    }
}

/// Status line for a sched_ext scheduler other than scx_uq, which scdr
/// leaves alone.
fn external_scheduler() -> Option<String> {
    external_line(crate::system::sched_ext().as_ref())
}

fn external_line(kernel: Option<&crate::system::SchedExt>) -> Option<String> {
    let kernel = kernel.filter(|k| k.is_active())?;
    if scx_uq::is_uq(kernel) || scx_uq::is_old_name(kernel) {
        return None;
    }
    let name = kernel.ops.as_deref().unwrap_or("unknown");
    Some(format!("sched_ext: {name} (started outside scdr; left alone)"))
}

fn read_eevdf() -> Option<Eevdf> {
    let slice = fs::read_to_string(BASE_SLICE).ok()?;
    let preempt = fs::read_to_string(PREEMPT).ok();
    Some(Eevdf {
        base_slice_us: slice.trim().parse::<u32>().ok().map(|ns| ns / 1000),
        preempt: preempt.as_deref().and_then(active_preempt),
    })
}

/// `none voluntary (full) lazy` -> `full`
fn active_preempt(s: &str) -> Option<String> {
    let start = s.find('(')?;
    let end = s[start..].find(')')? + start;
    Some(s[start + 1..end].to_owned())
}

fn write_eevdf(current: &Eevdf, target: &Eevdf) {
    if let Some(us) = target.base_slice_us.filter(|t| Some(*t) != current.base_slice_us) {
        if let Err(e) = fs::write(BASE_SLICE, (u64::from(us) * 1000).to_string()) {
            tracing::warn!("[SCDR-004] eevdf: can't set base_slice_ns: {e}");
        }
    }
    if let Some(p) = target.preempt.as_ref().filter(|p| Some(*p) != current.preempt.as_ref()) {
        if let Err(e) = fs::write(PREEMPT, p) {
            tracing::warn!("[SCDR-004] eevdf: can't set preempt={p}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn parses_preempt_mode() {
        assert_eq!(super::active_preempt("none voluntary (full) lazy\n").as_deref(), Some("full"));
        assert_eq!(super::active_preempt("none"), None);
    }

    #[test]
    fn reports_scheduler_started_outside_scdr() {
        use crate::system::SchedExt;
        let ext = |state: &str, ops: Option<&str>| SchedExt {
            state: state.into(),
            ops: ops.map(Into::into),
        };
        let lavd = ext("enabled", Some("lavd_1.1.0_x86_64"));
        assert_eq!(
            super::external_line(Some(&lavd)).as_deref(),
            Some("sched_ext: lavd_1.1.0_x86_64 (started outside scdr; left alone)")
        );
        assert_eq!(super::external_line(Some(&ext("enabled", Some("uq")))), None);
        assert_eq!(super::external_line(Some(&ext("disabled", None))), None);
        assert_eq!(super::external_line(None), None);
    }
}
