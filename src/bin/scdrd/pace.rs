//! When the tick runs. Every 2 s while something is going on: CPU
//! pressure, someone reading the live numbers, a change that was just
//! made. Every 10 s otherwise, which needs the kernel to say when CPU
//! pressure starts: a PSI trigger on /proc/pressure/cpu. Where that
//! can't be set (no PSI, an old kernel), the tick stays at 2 s.

use scdr::wake::{BUSY, QUIET};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::time::Duration;
use tokio::io::Interest;
use tokio::io::unix::AsyncFd;
use tokio::time::Instant;

const PSI_CPU: &str = "/proc/pressure/cpu";
/// The trigger's window. Pressure averages move every 2 s too.
const WINDOW: Duration = Duration::from_secs(2);
/// How long a kick or a trigger keeps the tick short.
const LINGER: Duration = Duration::from_secs(6);
/// A tick asked for runs this much later, so changes made together share one.
const SETTLE: Duration = Duration::from_millis(100);

pub struct Pace {
    trigger: Option<AsyncFd<File>>,
    /// `[pressure] high` the trigger was set for.
    high: f64,
    pub next: Instant,
    busy_until: Instant,
}

/// The trigger line for `[pressure] high` percent: half of it, stalled
/// within one window. The 10 s average can't reach `high` before some
/// window had at least that much, so nothing is missed while resting.
fn trigger_line(high: f64) -> String {
    let stall_us = (WINDOW.as_micros() as f64 * high / 200.0).clamp(20_000.0, 1_000_000.0) as u64;
    format!("some {stall_us} {}", WINDOW.as_micros())
}

fn arm(path: &str, high: f64) -> std::io::Result<AsyncFd<File>> {
    let mut file = OpenOptions::new().read(true).write(true).custom_flags(libc::O_NONBLOCK).open(path)?;
    // With its NUL: the kernel ends the line at the last byte written.
    file.write_all(format!("{}\0", trigger_line(high)).as_bytes())?;
    // SAFETY: the file is open and owned by the AsyncFd from here on.
    unsafe { AsyncFd::register_with_interest(file, Interest::PRIORITY) }.map_err(|e| e.into_parts().1)
}

impl Pace {
    pub fn new(high: f64) -> Pace {
        let now = Instant::now();
        let mut pace = Pace { trigger: None, high: f64::NAN, next: now + BUSY, busy_until: now + LINGER };
        pace.set_high(high);
        pace
    }

    /// Sets the trigger for this `[pressure] high` (again after a reload
    /// that changed it).
    pub fn set_high(&mut self, high: f64) {
        if high == self.high {
            return;
        }
        self.high = high;
        self.trigger = None; // closing the file removes the old trigger
        match arm(PSI_CPU, high) {
            Ok(t) => {
                tracing::debug!("CPU pressure trigger set ({}): resting between ticks", trigger_line(high));
                self.trigger = Some(t);
            }
            Err(e) => tracing::debug!("no CPU pressure trigger ({e}): checking every {} s", BUSY.as_secs()),
        }
    }

    /// Resolves when the kernel reports CPU pressure; never without a trigger.
    pub async fn pressure(&self) {
        match &self.trigger {
            Some(fd) => match fd.ready(Interest::PRIORITY).await {
                Ok(mut guard) => guard.clear_ready(),
                // The file went bad: the short sleep keeps this from spinning.
                Err(_) => tokio::time::sleep(BUSY).await,
            },
            None => std::future::pending().await,
        }
    }

    /// Something changed: tick soon, and stay at the short tick for a while.
    pub fn hurry(&mut self) {
        let now = Instant::now();
        self.next = self.next.min(now + SETTLE);
        self.busy_until = now + LINGER;
    }

    /// After a tick: when the next one is due. `active` is whether
    /// anything is known to need the short tick.
    pub fn ticked(&mut self, active: bool) {
        let now = Instant::now();
        self.next = now + period(self.trigger.is_some(), active, now < self.busy_until);
    }
}

fn period(trigger: bool, active: bool, lingering: bool) -> Duration {
    if trigger && !active && !lingering { QUIET } else { BUSY }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigger_is_half_of_high() {
        assert_eq!(trigger_line(20.0), "some 200000 2000000");
        assert_eq!(trigger_line(0.5), "some 20000 2000000");
        assert_eq!(trigger_line(100.0), "some 1000000 2000000");
    }

    #[test]
    fn rests_only_with_a_trigger_and_nothing_going_on() {
        assert_eq!(period(false, false, false), BUSY, "no trigger: the short tick");
        assert_eq!(period(true, true, false), BUSY, "something is going on");
        assert_eq!(period(true, false, true), BUSY, "a change lingers");
        assert_eq!(period(true, false, false), QUIET);
    }
}
