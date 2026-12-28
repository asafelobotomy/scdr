use crate::config::Config;
use crate::procfs::ProcInfo;
use std::path::PathBuf;

fn proc(comm: &str, exe: &str, cgroup: &str) -> ProcInfo {
    ProcInfo {
        pid: 4242,
        ppid: 1,
        start_time: 1,
        comm: comm.into(),
        exe: Some(exe.into()),
        exe_foreign: false,
        cmdline: vec![exe.into(), "--flag".into()],
        cgroup: cgroup.into(),
        uid: 1000,
        kthread: false,
    }
}

fn rules(toml: &str) -> Config {
    let base = "[profile.a]\nnice = 1\n[profile.b]\nnice = 2\n";
    Config::from_sources(vec![(PathBuf::from("t.toml"), format!("{base}{toml}"))]).unwrap()
}

#[test]
fn first_match_wins_and_globs_cross_slashes() {
    let c = rules(
        r#"
        [[rule]]
        profile = "a"
        name = ["kwin_*"]
        [[rule]]
        profile = "b"
        cgroup = "/user.slice/*"
        "#,
    );
    let kwin = proc("kwin_wayland", "/usr/bin/kwin_wayland", "/user.slice/user-1000.slice/session.slice/plasma-kwin_wayland.service");
    let app = proc("firefox", "/usr/lib/firefox/firefox", "/user.slice/user-1000.slice/user@1000.service/app.slice/app-firefox.scope");
    assert_eq!(c.rules.find(&kwin).unwrap().profile, "a");
    assert_eq!(c.rules.find(&app).unwrap().profile, "b");
    assert!(c.rules.find(&proc("sshd", "/usr/bin/sshd", "/system.slice/sshd.service")).is_none());
}

#[test]
fn negations_and_uid() {
    let c = rules(
        r#"
        [[rule]]
        profile = "a"
        cgroup = "/system.slice/*"
        not_cgroup = "/system.slice/sddm.service"
        uid = [0]
        "#,
    );
    let mut nm = proc("NetworkManager", "/usr/bin/NetworkManager", "/system.slice/NetworkManager.service");
    nm.uid = 0;
    assert!(c.rules.find(&nm).is_some());
    let mut xorg = proc("Xorg", "/usr/lib/Xorg", "/system.slice/sddm.service");
    xorg.uid = 0;
    assert!(c.rules.find(&xorg).is_none());
    nm.uid = 1000;
    assert!(c.rules.find(&nm).is_none());
}

#[test]
fn exe_and_cmdline() {
    let c = rules(
        r#"
        [[rule]]
        profile = "a"
        cmdline = "*/steamapps/common/*"
        [[rule]]
        profile = "b"
        exe = "/usr/bin/pipewire*"
        "#,
    );
    let mut game = proc("wine64-preloade", "/usr/bin/wine64-preloader", "");
    game.cmdline = vec!["/home/u/.steam/steam/steamapps/common/Foo/foo.exe".into()];
    assert_eq!(c.rules.find(&game).unwrap().profile, "a");
    assert_eq!(c.rules.find(&proc("pipewire-pulse", "/usr/bin/pipewire-pulse", "")).unwrap().profile, "b");
}

#[test]
fn ancestor_matches_anywhere_up_the_chain() {
    use super::Lineage;
    let c = rules(
        r#"
        [[rule]]
        profile = "a"
        ancestor = "steam"
        not_name = "steamwebhelper"
        "#,
    );
    let game = proc("game.x86_64", "/games/game.x86_64", "");
    let chain = |v: &[&str]| Lineage::known(v.iter().map(|s| s.to_string()).collect());
    assert!(c.rules.find_with(&game, &mut chain(&["reaper", "steam", "systemd"])).is_some());
    assert!(c.rules.find_with(&game, &mut chain(&["bash", "systemd"])).is_none());
    let helper = proc("steamwebhelper", "/x/steamwebhelper", "");
    assert!(c.rules.find_with(&helper, &mut chain(&["steam"])).is_none());
}

#[test]
fn rule_without_positive_condition_is_rejected() {
    let e = Config::from_sources(vec![(
        PathBuf::from("t.toml"),
        "[profile.a]\nnice = 1\n[[rule]]\nprofile = \"a\"\nnot_name = \"x\"\n".into(),
    )])
    .unwrap_err();
    assert!(e.to_string().contains("at least one"), "{e}");
}

#[test]
fn exceptions_and_launchers() {
    let c = Config::from_sources(vec![(
        PathBuf::from("t.toml"),
        "[exceptions]\nname = [\"systemd\"]\nlaunchers = [\"gamemoderun\", \"chrt\"]\n".into(),
    )])
    .unwrap();
    assert_eq!(c.exceptions.exception(&proc("systemd", "/usr/lib/systemd/systemd", "")), Some("systemd"));
    assert_eq!(c.exceptions.launcher(&proc("chrt", "/usr/bin/chrt", "")), Some("chrt"));
    assert!(c.exceptions.launcher(&proc("bash", "/usr/bin/bash", "")).is_none());
}

#[test]
fn ancestor_and_parent_match_the_exe_name_beyond_comm_truncation() {
    use super::{Ancestor, Lineage};
    let c = rules(
        r#"
        [[rule]]
        profile = "a"
        ancestor = "plasma-browser-integration-host"
        [[rule]]
        profile = "b"
        parent = "very-long-launcher-name"
        "#,
    );
    let long = |comm: &str, exe: &str| Ancestor { comm: comm.into(), exe: Some(exe.into()) };
    let p = proc("child", "/usr/bin/child", "");
    let mut lin = Lineage::known_with_exe(vec![
        long("very-long-launc", "very-long-launcher-name"),
        long("plasma-browser", "plasma-browser-integration-host"),
    ]);
    assert_eq!(c.rules.find_with(&p, &mut lin).unwrap().profile, "a");
    let mut lin = Lineage::known_with_exe(vec![long("very-long-launc", "very-long-launcher-name")]);
    assert_eq!(c.rules.find_with(&p, &mut lin).unwrap().profile, "b");
    // Without an exe name only the truncated comm is known.
    let mut lin = Lineage::known(vec!["very-long-launc".into()]);
    assert!(c.rules.find_with(&p, &mut lin).is_none());
}

#[test]
fn warns_about_literal_names_longer_than_comm() {
    let c = rules(
        r#"
        [[rule]]
        profile = "a"
        parent = ["plasma-browser-integration-host", "short", "glob-pattern-that-is-long*"]
        "#,
    );
    let w = c.rules.warnings();
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(w[0].contains("plasma-browser-integration-host") && w[0].contains("rule #1"), "{w:?}");
}

fn shipped() -> Config {
    let text = include_str!("../../data/scdr.toml");
    Config::from_sources(vec![(PathBuf::from("data/scdr.toml"), text.to_owned())]).unwrap()
}

#[test]
fn exe_rules_skip_a_look_alike_path() {
    let c = shipped();
    let session = "/user.slice/user-1000.slice/session-4.scope";
    let real = proc("Hyprland", "/usr/bin/Hyprland", session);
    assert_eq!(c.rules.find(&real).unwrap().profile, "compositor");
    // The same path inside a container or a user's own mount namespace.
    let container = "/user.slice/user-1000.slice/user@1000.service/user.slice/libpod-ab12.scope/container";
    let fake = ProcInfo { exe_foreign: true, cgroup: container.into(), ..real.clone() };
    assert!(c.rules.find(&fake).is_none());
    // `not_exe` still reads the path: a rule can keep such a program out.
    let c = rules("[[rule]]\nprofile = \"a\"\nname = \"Hyprland\"\nnot_exe = \"/usr/*\"\n");
    assert!(c.rules.find(&fake).is_none());
}

#[test]
fn an_agent_apps_test_desktop_is_not_the_desktop() {
    let c = shipped();
    let tools = "/user.slice/user-1000.slice/user@1000.service/app.slice/app-com.anthropic.Claude\\x2dtools.slice/app-com.anthropic.Claude-tools-812.scope";
    for (comm, exe) in [
        ("Hyprland", "/usr/bin/Hyprland"),
        ("pipewire", "/usr/bin/pipewire"),
        ("quickshell", "/usr/bin/quickshell"),
        ("wf-recorder", "/usr/bin/wf-recorder"),
    ] {
        assert!(c.rules.find(&proc(comm, exe, tools)).is_none(), "{comm}");
    }
}

#[test]
fn udevs_helpers_are_not_system_services() {
    let c = shipped();
    let udev = "/system.slice/systemd-udevd.service/udev";
    assert!(c.rules.find(&proc("(spawn)", "/usr/bin/udevadm", udev)).is_none());
    assert!(c.rules.find(&proc("v4l_id", "/usr/lib/udev/v4l_id", udev)).is_none());
    let other = proc("cupsd", "/usr/bin/cupsd", "/system.slice/cups.service");
    assert_eq!(c.rules.find(&other).unwrap().profile, "system-services");
}
