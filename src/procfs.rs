//! Reading process identity from `/proc`.

use serde::Serialize;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

/// Reads a small text file from /proc or /sys in three calls (open, one
/// read, the read that says it's over). `fs::read_to_string` asks for the
/// size first, gets 0 for these files and then grows its buffer from 32
/// bytes: ten calls for one `/proc/PID/status`, on every exec.
pub fn read_small(path: impl AsRef<Path>) -> io::Result<String> {
    String::from_utf8(read_small_bytes(path)?).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not UTF-8"))
}

/// [`read_small`] for files that needn't be text (`/proc/PID/cmdline`).
pub fn read_small_bytes(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let mut file = fs::File::open(path)?;
    let mut buf = [0u8; 4096];
    let mut out = Vec::new();
    loop {
        match file.read(&mut buf) {
            // Only a 0 means the end: a seq_file may return less than was asked for.
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

const PF_KTHREAD: u64 = 0x0020_0000;

/// The fields of `/proc/PID/stat` we care about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    pub comm: String,
    pub ppid: u32,
    pub flags: u64,
    /// Start time in clock ticks since boot. Together with the pid this
    /// identifies a process uniquely, which guards against pid reuse.
    pub start_time: u64,
}

impl Stat {
    pub fn read(pid: u32) -> io::Result<Self> {
        Self::parse(&read_small(format!("/proc/{pid}/stat"))?)
    }

    pub fn parse(s: &str) -> io::Result<Self> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "malformed /proc/PID/stat");
        // comm may contain spaces and parentheses, so split on the first '(' and last ')'.
        let open = s.find('(').ok_or_else(bad)?;
        let close = s.rfind(')').ok_or_else(bad)?;
        let comm = s.get(open + 1..close).ok_or_else(bad)?.to_owned();
        // Fields after comm start at field 3 (state), so field N is at index N - 3.
        let rest: Vec<&str> = s[close + 1..].split_ascii_whitespace().collect();
        let field = |n: usize| -> io::Result<u64> {
            rest.get(n - 3).and_then(|v| v.parse().ok()).ok_or_else(bad)
        };
        Ok(Stat {
            comm,
            ppid: field(4)? as u32,
            flags: field(9)?,
            start_time: field(22)?,
        })
    }

    pub fn is_kernel_thread(&self) -> bool {
        self.flags & PF_KTHREAD != 0
    }
}

/// Everything rules can match a process on.
#[derive(Debug, Clone, Serialize)]
pub struct ProcInfo {
    pub pid: u32,
    pub ppid: u32,
    #[serde(skip)]
    pub start_time: u64,
    pub comm: String,
    pub exe: Option<String>,
    /// The executable sits at a system path (`/usr/…`) but isn't the file
    /// this system has there: the process runs in a container or a mount
    /// namespace of its own. `exe` rules don't match it (see [`exe_foreign`]).
    #[serde(skip)]
    pub exe_foreign: bool,
    pub cmdline: Vec<String>,
    pub cgroup: String,
    pub uid: u32,
    #[serde(skip)]
    pub kthread: bool,
}

impl ProcInfo {
    pub fn read(pid: u32) -> io::Result<Self> {
        let stat = Stat::read(pid)?;
        let kthread = stat.is_kernel_thread();
        // Kernel threads (often half of all pids) are never managed: skip
        // the four other /proc reads every rescan would do for them.
        if kthread {
            return Ok(ProcInfo {
                pid,
                ppid: stat.ppid,
                start_time: stat.start_time,
                comm: stat.comm,
                exe: None,
                exe_foreign: false,
                cmdline: Vec::new(),
                cgroup: String::new(),
                uid: 0,
                kthread,
            });
        }

        let mut exe_foreign = false;
        let exe = fs::read_link(format!("/proc/{pid}/exe")).ok().map(|p| {
            let s = p.to_string_lossy().into_owned();
            let (path, deleted) = match s.strip_suffix(" (deleted)") {
                Some(stripped) => (stripped.to_owned(), true),
                None => (s, false),
            };
            exe_foreign = self::exe_foreign(pid, &path, deleted);
            path
        });

        let cmdline = read_small_bytes(format!("/proc/{pid}/cmdline"))
            .map(|raw| {
                raw.split(|&b| b == 0)
                    .filter(|a| !a.is_empty())
                    .map(|a| String::from_utf8_lossy(a).into_owned())
                    .collect()
            })
            .unwrap_or_default();

        let cgroup = cgroup_of(pid).unwrap_or_default();

        let uid = read_small(format!("/proc/{pid}/status"))
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("Uid:"))
                    .and_then(|v| v.split_ascii_whitespace().next()?.parse().ok())
            })
            .unwrap_or(u32::MAX);

        Ok(ProcInfo {
            pid,
            ppid: stat.ppid,
            start_time: stat.start_time,
            comm: stat.comm,
            exe,
            exe_foreign,
            cmdline,
            cgroup,
            uid,
            kthread,
        })
    }

    /// Names a `name =` rule is matched against: comm, the executable's file
    /// name, and argv[0]'s file name (which also covers Wine's `C:\…\game.exe`).
    pub fn names(&self) -> Vec<&str> {
        let mut names = vec![self.comm.as_str()];
        for path in [self.exe.as_deref(), self.cmdline.first().map(String::as_str)]
            .into_iter()
            .flatten()
        {
            let name = basename(path);
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    pub fn cmdline_string(&self) -> String {
        self.cmdline.join(" ")
    }
}

/// Directories only root can put a program in. Rules that raise priority
/// match on paths under them for that reason.
const SYSTEM_DIRS: [&str; 6] = ["/usr/", "/bin/", "/sbin/", "/lib/", "/lib64/", "/opt/"];

/// Whether `pid`'s executable, which its exe link shows at the system path
/// `path`, is some other file than the one this system has there.
///
/// The link is a path as the process's own mount namespace has it, so a
/// container's `/usr/bin/Hyprland`, or any file a user binds over that path
/// in a namespace of their own, reads exactly like the real one. The file
/// itself tells them apart: the real one is the same inode scdrd sees at
/// that path. A program replaced while it runs (an upgrade: the link ends
/// in " (deleted)") has no path left to compare with, so it must be on the
/// same filesystem as the directory, owned by the directory's owner and
/// writable by nobody else. Paths outside the system directories (an app in
/// /home, a Flatpak's /app) make no such promise and are never foreign.
pub fn exe_foreign(pid: u32, path: &str, deleted: bool) -> bool {
    use std::os::unix::fs::MetadataExt;
    if !SYSTEM_DIRS.iter().any(|d| path.starts_with(d)) {
        return false;
    }
    // Gone already (or not a live pid at all): nothing left to decide.
    let Ok(theirs) = fs::metadata(format!("/proc/{pid}/exe")) else {
        return false;
    };
    if !deleted {
        return !fs::metadata(path).is_ok_and(|ours| (ours.dev(), ours.ino()) == (theirs.dev(), theirs.ino()));
    }
    let Some(dir) = Path::new(path).parent().and_then(|d| fs::metadata(d).ok()) else {
        return true;
    };
    dir.dev() != theirs.dev() || dir.uid() != theirs.uid() || theirs.mode() & 0o022 != 0
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// A process's cgroup (v2) path.
pub fn cgroup_of(pid: u32) -> Option<String> {
    let text = read_small(format!("/proc/{pid}/cgroup")).ok()?;
    text.lines().find_map(|l| l.strip_prefix("0::").map(str::to_owned))
}

/// Reads just `/proc/PID/comm`; cheap enough for walking ancestors.
pub fn comm(pid: u32) -> Option<String> {
    read_small(format!("/proc/{pid}/comm"))
        .ok()
        .map(|s| s.trim_end_matches('\n').to_owned())
}

/// File name of `/proc/PID/exe`; unlike comm it is not truncated.
pub fn exe_name(pid: u32) -> Option<String> {
    let target = fs::read_link(format!("/proc/{pid}/exe")).ok()?.to_string_lossy().into_owned();
    let name = basename(target.strip_suffix(" (deleted)").unwrap_or(&target));
    (!name.is_empty()).then(|| name.to_owned())
}

fn numeric_entries(dir: &str) -> Vec<u32> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
        .collect()
}

pub fn pids() -> Vec<u32> {
    numeric_entries("/proc")
}

pub fn tids(pid: u32) -> Vec<u32> {
    numeric_entries(&format!("/proc/{pid}/task"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_stat_with_awkward_comm() {
        let line = "1234 (we(ird) n) S 1 1234 1234 0 -1 4194560 100 0 0 0 1 2 0 0 20 0 3 0 98765 1000 200 18446744073709551615";
        let st = Stat::parse(line).unwrap();
        assert_eq!(st.comm, "we(ird) n");
        assert_eq!(st.ppid, 1);
        assert_eq!(st.flags, 4194560);
        assert_eq!(st.start_time, 98765);
        assert!(!st.is_kernel_thread());
    }

    #[test]
    fn read_small_matches_a_plain_read() {
        // Longer than one buffer, so the loop runs more than once.
        let path = std::env::temp_dir().join(format!("scdr-read-small-{}", std::process::id()));
        let text = "0123456789abcdef\n".repeat(700);
        fs::write(&path, &text).unwrap();
        assert_eq!(read_small(&path).unwrap(), text);
        fs::remove_file(&path).unwrap();
        let me = std::process::id();
        assert_eq!(read_small(format!("/proc/{me}/comm")).unwrap(), fs::read_to_string(format!("/proc/{me}/comm")).unwrap());
        assert!(read_small("/proc/0/stat").is_err());
    }

    #[test]
    fn read_self() {
        let pid = std::process::id();
        let info = ProcInfo::read(pid).unwrap();
        assert_eq!(info.pid, pid);
        assert!(!info.kthread);
        assert!(info.exe.is_some());
        assert!(tids(pid).contains(&pid));
    }

    #[test]
    fn our_own_program_is_not_foreign() {
        let me = ProcInfo::read(std::process::id()).unwrap();
        assert!(!me.exe_foreign);
        // Paths outside the system directories promise nothing, and a pid
        // that isn't there has nothing to decide.
        assert!(!exe_foreign(std::process::id(), "/home/me/bin/game", false));
        assert!(!exe_foreign(0, "/usr/bin/sway", false));
        // This test binary is not what the system has at /usr/bin/env.
        assert!(exe_foreign(std::process::id(), "/usr/bin/env", false));
        assert!(exe_foreign(std::process::id(), "/usr/bin/scdr-not-installed", false));
    }

    #[test]
    fn names_cover_exe_and_wine_argv0() {
        let info = ProcInfo {
            pid: 1,
            ppid: 0,
            start_time: 0,
            comm: "wine64-preloade".into(),
            exe: Some("/usr/bin/wine64-preloader".into()),
            exe_foreign: false,
            cmdline: vec![r"C:\Games\Foo\foo.exe".into()],
            cgroup: String::new(),
            uid: 1000,
            kthread: false,
        };
        assert_eq!(info.names(), vec!["wine64-preloade", "wine64-preloader", "foo.exe"]);
    }
}
