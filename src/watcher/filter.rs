//! A socket filter for the proc connector, so events scdr would only throw
//! away never leave the kernel.
//!
//! The connector reports every thread: a browser or a language runtime that
//! starts, names and ends worker threads all day sends three events for each
//! (fork, comm, exit), and each one used to wake the reader thread and then
//! the main loop for nothing. scdr acts on processes, so the filter keeps:
//!
//! - exec (always of a whole process),
//! - comm and exit of a thread group's leader (`pid == tgid`),
//! - fork of a new process, and of a new thread only while a profile sets a
//!   realtime policy (see [`set_thread_forks`]),
//! - the subscription's acknowledgement.
//!
//! uid, gid, sid, ptrace and coredump events are dropped too. The kernel
//! sends one event per datagram, at fixed offsets, in host byte order;
//! classic BPF loads words big-endian, so constants are swapped to match
//! and pid/tgid pairs are only compared with each other.

use super::{CN_IDX_PROC, CN_MSG_LEN, NLMSG_HDRLEN, PROC_EVENT_HDRLEN};
use super::{PROC_EVENT_COMM, PROC_EVENT_EXEC, PROC_EVENT_EXIT, PROC_EVENT_FORK, PROC_EVENT_NONE};
use std::io;
use std::os::fd::RawFd;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// Whether new threads are reported. Off until a config asks for it.
static THREAD_FORKS: AtomicBool = AtomicBool::new(false);
/// The subscribed socket, so the filter can be swapped from another thread; -1: none.
static SOCKET: AtomicI32 = AtomicI32::new(-1);

const CB_IDX: u32 = NLMSG_HDRLEN as u32;
const WHAT: u32 = (NLMSG_HDRLEN + CN_MSG_LEN) as u32;
const DATA: u32 = WHAT + PROC_EVENT_HDRLEN as u32;

// Classic BPF opcodes (linux/filter.h, linux/bpf_common.h).
const LD_W_ABS: u16 = 0x20;
const JEQ_K: u16 = 0x15;
const JEQ_X: u16 = 0x1d;
const TAX: u16 = 0x07;
const RET_K: u16 = 0x06;

const fn stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter { code, jt: 0, jf: 0, k }
}

const fn jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

/// A host-order constant as a big-endian load sees it.
const fn host(v: u32) -> u32 {
    u32::from_be(v)
}

/// The filter program. Jump offsets count instructions skipped.
pub(super) fn program(thread_forks: bool) -> Vec<libc::sock_filter> {
    const KEEP: libc::sock_filter = stmt(RET_K, u32::MAX);
    const DROP: libc::sock_filter = stmt(RET_K, 0);
    // Accept when the two words at DATA + a and DATA + b are equal.
    let same = |a: u32, b: u32| {
        [stmt(LD_W_ABS, DATA + a), stmt(TAX, 0), stmt(LD_W_ABS, DATA + b), jump(JEQ_X, 0, 0, 1), KEEP, DROP]
    };
    let mut p = vec![
        // Not a proc connector message: let the reader see it.
        stmt(LD_W_ABS, CB_IDX),
        jump(JEQ_K, host(CN_IDX_PROC), 1, 0),
        KEEP,
        stmt(LD_W_ABS, WHAT),
        jump(JEQ_K, host(PROC_EVENT_EXEC), 0, 1),
        KEEP,
        jump(JEQ_K, host(PROC_EVENT_NONE), 0, 1),
        KEEP,
        // comm and exit: {pid, tgid} at 0 and 4. Skip to the fork check otherwise.
        jump(JEQ_K, host(PROC_EVENT_COMM), 1, 0),
        jump(JEQ_K, host(PROC_EVENT_EXIT), 0, 6),
    ];
    p.extend(same(0, 4));
    p.extend([jump(JEQ_K, host(PROC_EVENT_FORK), 1, 0), DROP]);
    if thread_forks {
        p.push(KEEP);
    } else {
        // fork: {parent_pid, parent_tgid, child_pid, child_tgid}.
        p.extend(same(8, 12));
    }
    p
}

fn attach(fd: RawFd, thread_forks: bool) -> io::Result<()> {
    let prog = program(thread_forks);
    let fprog = libc::sock_fprog { len: prog.len() as u16, filter: prog.as_ptr() as *mut _ };
    // SAFETY: fprog points at `prog`, which outlives the call; the kernel copies it.
    let ret = unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_ATTACH_FILTER,
            &fprog as *const _ as *const libc::c_void,
            std::mem::size_of::<libc::sock_fprog>() as u32,
        )
    };
    if ret < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Filters a freshly subscribed socket and remembers it for [`set_thread_forks`].
/// Without the filter everything still works: the reader ignores the extras.
pub(super) fn install(fd: RawFd) {
    SOCKET.store(fd, Ordering::Relaxed);
    if let Err(e) = attach(fd, THREAD_FORKS.load(Ordering::Relaxed)) {
        tracing::debug!("process event filter not attached ({e}); filtering in scdrd instead");
    }
}

/// The socket is being closed: stop swapping filters on its descriptor.
pub(super) fn forget() {
    SOCKET.store(-1, Ordering::Relaxed);
}

/// Whether new threads should be reported: only a realtime target needs
/// them (a thread of a realtime process starts without it, see
/// `Service::new_thread`). Safe to call from any thread, at any time.
pub fn set_thread_forks(on: bool) {
    if THREAD_FORKS.swap(on, Ordering::Relaxed) == on {
        return;
    }
    let fd = SOCKET.load(Ordering::Relaxed);
    if fd >= 0 {
        if let Err(e) = attach(fd, on) {
            tracing::debug!("process event filter not swapped ({e})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the program on a datagram the way the kernel would.
    fn keeps(prog: &[libc::sock_filter], pkt: &[u8]) -> bool {
        let word = |off: u32| -> Option<u32> {
            let o = off as usize;
            pkt.get(o..o + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()))
        };
        let (mut a, mut x, mut pc) = (0u32, 0u32, 0usize);
        loop {
            let i = prog[pc];
            pc += 1;
            match i.code {
                LD_W_ABS => match word(i.k) {
                    Some(v) => a = v,
                    None => return false, // out of range: the kernel drops
                },
                TAX => x = a,
                JEQ_K => pc += if a == i.k { i.jt } else { i.jf } as usize,
                JEQ_X => pc += if a == x { i.jt } else { i.jf } as usize,
                RET_K => return i.k != 0,
                other => panic!("unexpected opcode {other:#x}"),
            }
        }
    }

    fn event(what: u32, data: &[u32]) -> Vec<u8> {
        super::super::tests::message(what, data)
    }

    #[test]
    fn keeps_processes_and_drops_threads() {
        for forks in [false, true] {
            let p = program(forks);
            assert!(keeps(&p, &event(PROC_EVENT_EXEC, &[7, 7])));
            assert!(keeps(&p, &event(PROC_EVENT_NONE, &[0])), "the subscription ack");
            assert!(keeps(&p, &event(PROC_EVENT_COMM, &[7, 7])));
            assert!(!keeps(&p, &event(PROC_EVENT_COMM, &[8, 7])), "a thread renamed itself");
            assert!(keeps(&p, &event(PROC_EVENT_EXIT, &[7, 7, 0, 17, 1, 1])));
            assert!(!keeps(&p, &event(PROC_EVENT_EXIT, &[8, 7, 0, 17, 1, 1])), "a thread ended");
            assert!(keeps(&p, &event(PROC_EVENT_FORK, &[5, 5, 9, 9])), "a new process");
            assert_eq!(keeps(&p, &event(PROC_EVENT_FORK, &[5, 5, 9, 5])), forks, "a new thread");
            for unused in [0x4, 0x40, 0x80, 0x100, 0x4000_0000] {
                assert!(!keeps(&p, &event(unused, &[7, 7, 0, 0])), "uid, gid, sid, ptrace, coredump");
            }
            let whole = event(PROC_EVENT_EXIT, &[7, 7]);
            assert!(!keeps(&p, &whole[..whole.len() - 4]), "cut short: can't tell, so dropped");
        }
    }

    #[test]
    fn jumps_stay_inside_the_program() {
        for forks in [false, true] {
            let p = program(forks);
            for (i, ins) in p.iter().enumerate() {
                if matches!(ins.code, JEQ_K | JEQ_X) {
                    assert!(i + 1 + (ins.jt.max(ins.jf) as usize) < p.len(), "instruction {i}");
                }
            }
            assert_eq!(p.last().unwrap().code, RET_K);
        }
    }
}
