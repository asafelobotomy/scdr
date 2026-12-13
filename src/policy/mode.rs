//! scx_devbox's automatic mode: which of its modes fits what the machine is
//! doing now. A mode is a set of tunables the running scheduler takes at
//! once (scdr writes `mode <name>` to the hints file), so switching costs
//! nothing like a scheduler switch: no reload, no trip through the kernel's
//! bypass mode, and every task keeps what the scheduler learnt about it.
//!
//! Order: a game runs -> gaming; the power-saver profile -> powersave;
//! every session locked for a while -> throughput; otherwise desktop.
//! lowlatency is never picked on its own: it costs throughput, so it is
//! for people who pin it (music production).

use crate::config::policy::Mode;
use std::time::{Duration, Instant};

/// What the automatic mode looks at.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context<'a> {
    pub power_profile: Option<&'a str>,
    /// A GameMode-registered game (or what it started) runs.
    pub gaming: bool,
    /// Every session's screen is locked.
    pub away: bool,
}

/// How long every screen must stay locked before builds get the machine:
/// a quick lock and unlock shouldn't change anything.
pub const AWAY_HOLD: Duration = Duration::from_secs(30);

/// The mode for `ctx`, and why, ignoring how long it has held.
pub fn wanted(ctx: &Context) -> (Mode, &'static str) {
    if ctx.gaming {
        (Mode::Gaming, "a game runs")
    } else if ctx.power_profile == Some("power-saver") {
        (Mode::Powersave, "power-saver profile")
    } else if ctx.away {
        (Mode::Throughput, "screen locked")
    } else {
        (Mode::Desktop, "desktop")
    }
}

/// The automatic mode with its hold times: switching into throughput waits
/// for [`AWAY_HOLD`]; every other switch is immediate (coming back to the
/// screen, a game starting, the power profile changing).
#[derive(Debug, Default)]
pub struct Auto {
    current: Option<(Mode, &'static str)>,
    away_since: Option<Instant>,
}

impl Auto {
    pub fn pick(&mut self, ctx: &Context, now: Instant) -> (Mode, &'static str) {
        let want = wanted(ctx);
        if want.0 == Mode::Throughput {
            let since = *self.away_since.get_or_insert(now);
            if now.duration_since(since) < AWAY_HOLD {
                // Not yet: what applied before, or desktop.
                return *self.current.get_or_insert((Mode::Desktop, "desktop"));
            }
        } else {
            self.away_since = None;
        }
        self.current = Some(want);
        want
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_in_order() {
        let ctx = |p: Option<&'static str>, gaming, away| Context { power_profile: p, gaming, away };
        assert_eq!(wanted(&ctx(Some("power-saver"), true, true)).0, Mode::Gaming);
        assert_eq!(wanted(&ctx(Some("power-saver"), false, true)).0, Mode::Powersave);
        assert_eq!(wanted(&ctx(Some("balanced"), false, true)).0, Mode::Throughput);
        assert_eq!(wanted(&ctx(None, false, false)).0, Mode::Desktop);
    }

    #[test]
    fn throughput_waits_for_the_hold() {
        let mut auto = Auto::default();
        let t0 = Instant::now();
        let away = Context { away: true, ..Default::default() };
        assert_eq!(auto.pick(&Context::default(), t0).0, Mode::Desktop);
        assert_eq!(auto.pick(&away, t0 + Duration::from_secs(1)).0, Mode::Desktop);
        assert_eq!(auto.pick(&away, t0 + Duration::from_secs(20)).0, Mode::Desktop);
        assert_eq!(auto.pick(&away, t0 + Duration::from_secs(32)).0, Mode::Throughput);
        // Back at the screen: desktop at once, and the hold starts over.
        assert_eq!(auto.pick(&Context::default(), t0 + Duration::from_secs(33)).0, Mode::Desktop);
        assert_eq!(auto.pick(&away, t0 + Duration::from_secs(34)).0, Mode::Desktop);
        // A game starting while away wins at once.
        let game = Context { away: true, gaming: true, ..Default::default() };
        assert_eq!(auto.pick(&game, t0 + Duration::from_secs(35)).0, Mode::Gaming);
    }
}
