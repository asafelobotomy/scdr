//! How far below the default a value sits: higher is lower priority.
//! A process that starts below the default keeps that value.
use super::CpuState;
use crate::sched;

/// Other 0, batch 1, idle 2; realtime and sched_ext count as raised.
pub fn policy(c: &CpuState) -> i32 {
    match c.policy {
        sched::SCHED_OTHER => 0,
        sched::SCHED_BATCH => 1,
        sched::SCHED_IDLE => 2,
        _ => -1,
    }
}

/// "none" (no class set) behaves like best-effort 4.
pub const IO_DEFAULT: i32 = 4;

/// Realtime below 0, best-effort 0..7, idle 8.
pub fn io(v: u32) -> i32 {
    let level = (v & 0x7) as i32;
    match v >> 13 {
        1 => level - 8,
        2 => level,
        3 => 8,
        _ => IO_DEFAULT,
    }
}
