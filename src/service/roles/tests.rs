use crate::config::Config;
use crate::service::Service;

#[test]
fn agents_of_one_user_keep_their_own_sessions() {
    let mut svc = Service::new(Config::from_sources(Vec::new()).unwrap(), true);
    svc.session(1000, ":1.10").games.insert(4242, 7);
    svc.session(1000, ":1.20").audio.insert(4343, 8);
    assert_eq!(svc.sessions.len(), 2);
    // The second agent leaving doesn't take the first one's state with it.
    svc.drop_agent(":1.20");
    assert_eq!(svc.agent_senders(), vec![":1.10".to_owned()]);
    assert!(svc.sessions[":1.10"].games.contains_key(&4242));
    svc.drop_agent(":1.99"); // unknown names are ignored
    assert_eq!(svc.sessions.len(), 1);
}

/// umu-run (registered) -> wine -> game.exe: the whole tree plays;
/// a process outside it, or a reused pid, doesn't.
#[test]
fn a_registered_game_covers_its_tree() {
    use crate::procfs::ProcInfo;
    use crate::service::Entry;
    use super::Session;
    let mut svc = Service::new(Config::from_sources(Vec::new()).unwrap(), true);
    for (pid, ppid) in [(100, 50), (101, 100), (102, 101), (200, 50)] {
        let mut e = Entry::new(ppid, None, None);
        e.start_time = 9;
        svc.procs.insert(pid, e);
    }
    svc.session(1000, ":1.10").games.insert(100, 9);
    let info = |pid: u32, ppid: u32| ProcInfo {
        pid,
        ppid,
        start_time: 9,
        comm: String::new(),
        exe: None,
        exe_foreign: false,
        cmdline: Vec::new(),
        cgroup: String::new(),
        uid: 1000,
        kthread: false,
    };
    let sessions: Vec<&Session> = svc.sessions.values().collect();
    assert!(svc.in_game(&sessions, &info(100, 50)));
    assert!(svc.in_game(&sessions, &info(102, 101)));
    assert!(!svc.in_game(&sessions, &info(200, 50)));
    let mut d = svc.descendants(&[100]);
    d.sort_unstable();
    assert_eq!(d, [101, 102]);
    svc.procs.get_mut(&100).unwrap().start_time = 10; // pid 100 reused
    let sessions: Vec<&Session> = svc.sessions.values().collect();
    assert!(!svc.in_game(&sessions, &info(102, 101)));
}

#[test]
fn a_reused_pid_counts_as_a_change() {
    let old = [(10, 1), (11, 1)].into_iter().collect();
    let new = [(10, 1), (11, 2), (12, 1)].into_iter().collect();
    let mut got = super::changed(&old, &new);
    got.sort_unstable();
    got.dedup();
    assert_eq!(got, vec![11, 12]);
}
