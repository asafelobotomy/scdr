//! What lets scdrd rest: its tick runs every 2 s only while something
//! needs it, and the live numbers (`Samples`) are collected and signalled
//! only while someone reads them.
//!
//! A reader shows its interest by reading the `Samples` property (or
//! `Status`); that lasts [`INTEREST`], so a live view reads again every
//! 10 s or so while it is open. Anything that changes what the tick acts
//! on calls [`kick`], so the tick runs at once instead of up to
//! [`QUIET`] later.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// How long one read keeps the live numbers coming.
pub const INTEREST: Duration = Duration::from_secs(30);
/// The tick while something is going on, and while nothing is.
pub const BUSY: Duration = Duration::from_secs(2);
pub const QUIET: Duration = Duration::from_secs(10);

static KICK: Notify = Notify::const_new();
/// Milliseconds since [`epoch`] of the last read, plus one; 0 is never.
static READ_AT: AtomicU64 = AtomicU64::new(0);

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

/// The tick should run now: something it acts on changed.
pub fn kick() {
    KICK.notify_one();
}

/// Resolves on the next [`kick`] (or at once, after one nobody waited for).
pub async fn kicked() {
    KICK.notified().await;
}

/// Set while scdrd reads the property itself, to signal it.
static OWN_READ: AtomicBool = AtomicBool::new(false);

/// Around signalling `Samples`: that reads the property too, and scdrd's
/// own read mustn't keep the numbers coming.
pub fn own_read(on: bool) {
    OWN_READ.store(on, Ordering::Relaxed);
}

/// Someone read the live numbers. The first read after a rest also kicks
/// the tick, so fresh numbers follow at once.
pub fn reader() {
    if OWN_READ.load(Ordering::Relaxed) {
        return;
    }
    let was = watched();
    READ_AT.store(epoch().elapsed().as_millis() as u64 + 1, Ordering::Relaxed);
    if !was {
        kick();
    }
}

/// Whether someone read the live numbers within [`INTEREST`].
pub fn watched() -> bool {
    match READ_AT.load(Ordering::Relaxed) {
        0 => false,
        at => epoch().elapsed().as_millis() as u64 + 1 - at < INTEREST.as_millis() as u64,
    }
}

#[cfg(test)]
pub(crate) fn forget_reader() {
    READ_AT.store(0, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_read_counts_for_a_while() {
        super::forget_reader();
        assert!(!super::watched());
        super::reader();
        assert!(super::watched());
        super::forget_reader();
        super::own_read(true);
        super::reader();
        super::own_read(false);
        assert!(!super::watched(), "scdrd's own read for the signal doesn't count");
    }
}
