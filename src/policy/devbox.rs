//! scx_devbox, scdr's own sched_ext scheduler: scdr starts and stops its
//! systemd unit (`scx_devbox.service`).

use std::time::Duration;

/// The loader's executable.
pub const NAME: &str = "scx_devbox";
const UNIT: &str = "scx_devbox.service";
/// What the kernel reports in `/sys/kernel/sched_ext/root/ops`.
const OPS: &str = "devbox";

pub fn installed() -> bool {
    crate::schedulers::on_path(NAME)
}

/// Whether the kernel runs scx_devbox now.
pub fn running() -> bool {
    crate::system::sched_ext().is_some_and(|s| is_devbox(&s))
}

pub(crate) fn is_devbox(s: &crate::system::SchedExt) -> bool {
    s.is_active() && s.ops.as_deref().is_some_and(|o| o == OPS || o.starts_with("devbox_"))
}

/// Starts the unit and waits (up to 35 s) for the kernel to run scx_devbox: loading takes a
/// second or two, and scx_devbox itself waits up to 30 s for another scheduler to let go.
/// Without the wait, the next sync would still see EEVDF and take it for a switch by hand.
pub async fn start(bus: &zbus::Connection) -> zbus::Result<()> {
    unit(bus, "StartUnit").await?;
    for _ in 0..350 {
        if running() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(zbus::Error::Failure("scx_devbox didn't load within 35 s (journalctl -u scx_devbox)".into()))
}

/// Stops the unit and waits (up to 5 s) for the kernel to let go of it.
pub async fn stop(bus: &zbus::Connection) -> zbus::Result<()> {
    unit(bus, "StopUnit").await?;
    for _ in 0..50 {
        if crate::system::sched_ext().is_none_or(|s| s.state == "disabled") {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Err(zbus::Error::Failure("scx_devbox didn't stop within 5 s".into()))
}

async fn unit(bus: &zbus::Connection, method: &str) -> zbus::Result<()> {
    bus.call_method(
        Some("org.freedesktop.systemd1"),
        "/org/freedesktop/systemd1",
        Some("org.freedesktop.systemd1.Manager"),
        method,
        &(UNIT, "replace"),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::system::SchedExt;

    #[test]
    fn recognises_devbox() {
        let ext = |state: &str, ops: &str| SchedExt { state: state.into(), ops: Some(ops.into()) };
        assert!(super::is_devbox(&ext("enabled", "devbox")));
        assert!(!super::is_devbox(&ext("enabled", "bpfland_1.1.4_x86_64_unknown_linux_gnu")));
        assert!(!super::is_devbox(&ext("disabled", "devbox")));
    }
}
