use super::*;
use crate::sched::{IoPrio, Policy};

fn cfg(files: &[(&str, &str)]) -> Result<Config, ConfigError> {
    Config::from_sources(
        files
            .iter()
            .map(|(p, t)| (PathBuf::from(p), t.to_string()))
            .collect(),
    )
}

#[test]
fn inheritance_overlays_fields() {
    let c = cfg(&[(
        "a.toml",
        r#"
        [profile.base]
        nice = 5
        io = "be:6"
        [profile.child]
        inherit = "base"
        nice = 10
        sched = "batch"
        "#,
    )])
    .unwrap();
    let child = &c.profiles["child"];
    assert_eq!(child.chain, ["base", "child"]);
    assert_eq!(child.profile.nice, Some(10));
    assert_eq!(child.profile.io, Some(IoPrio::BestEffort(6)));
    assert_eq!(child.profile.sched, Some(Policy::Batch));
}

#[test]
fn cycles_and_unknown_parents_are_errors() {
    let e = cfg(&[(
        "a.toml",
        "[profile.x]\ninherit = \"y\"\n[profile.y]\ninherit = \"x\"\n",
    )])
    .unwrap_err();
    assert!(e.to_string().contains("cycle"), "{e}");

    let e = cfg(&[("a.toml", "[profile.x]\ninherit = \"nope\"\n")]).unwrap_err();
    assert!(e.to_string().contains("unknown profile"), "{e}");
}

#[test]
fn validation_reports_file() {
    let e = cfg(&[("bad.toml", "[profile.x]\nnice = 40\n")]).unwrap_err();
    assert!(e.to_string().starts_with("bad.toml:"), "{e}");
    let e = cfg(&[("bad.toml", "[profile.x]\nslice_us = 5\n")]).unwrap_err();
    assert!(e.to_string().contains("slice_us"), "{e}");
    let e = cfg(&[("bad.toml", "[profile.x]\nnicee = 4\n")]).unwrap_err();
    assert!(e.to_string().contains("nicee"), "{e}");
}

#[test]
fn later_files_override_and_rules_go_first() {
    let c = cfg(&[
        (
            "share.toml",
            r#"
            [system]
            rescan_secs = 30
            [profile.p]
            nice = 5
            [[rule]]
            profile = "p"
            name = "foo"
            "#,
        ),
        (
            "etc.toml",
            r#"
            [system]
            autogroup = false
            [profile.p]
            nice = 7
            [[rule]]
            profile = "p"
            name = "bar"
            "#,
        ),
    ])
    .unwrap();
    assert_eq!(c.system.rescan_secs, 30);
    assert_eq!(c.system.autogroup, Some(false));
    assert_eq!(c.profiles["p"].profile.nice, Some(7));
    let sources: Vec<_> = c.rules.iter().map(|r| r.source.to_str().unwrap()).collect();
    assert_eq!(sources, ["etc.toml", "share.toml"]);
}

#[test]
fn rule_needs_known_profile() {
    let e = cfg(&[("a.toml", "[[rule]]\nprofile = \"ghost\"\nname = \"x\"\n")]).unwrap_err();
    assert!(e.to_string().contains("ghost"), "{e}");
}

#[test]
fn shipped_default_config_is_valid() {
    let text = include_str!("../../data/scdr.toml");
    let c = cfg(&[("data/scdr.toml", text)]).unwrap();
    assert!(c.rules.len() > 5);
    assert!(c.profiles.contains_key("audio"));
}

#[test]
fn m2_fields_validate_and_inherit() {
    let c = cfg(&[(
        "a.toml",
        r#"
        [profile.base]
        cpu_weight = 300
        uclamp_min = 128
        [profile.child]
        inherit = "base"
        io_weight = 50
        uclamp_max = 512
        "#,
    )])
    .unwrap();
    let p = &c.profiles["child"].profile;
    assert_eq!((p.cpu_weight, p.io_weight), (Some(300), Some(50)));
    assert_eq!((p.uclamp_min, p.uclamp_max), (Some(128), Some(512)));
    assert!(p.has_unit_weights() && p.has_uclamp());

    for (bad, what) in [
        ("cpu_weight = 0", "cpu_weight"),
        ("io_weight = 10001", "io_weight"),
        ("uclamp_max = 2000", "uclamp_max"),
        ("uclamp_min = 600\nuclamp_max = 500", "above uclamp_max"),
    ] {
        let e = cfg(&[("b.toml", &format!("[profile.x]\n{bad}\n"))]).unwrap_err();
        assert!(e.to_string().contains(what), "{bad}: {e}");
    }

    let c = cfg(&[("s.toml", "[system]\niocost = true\n")]).unwrap();
    assert!(c.system.iocost);
}

#[test]
fn roles_layer_and_follow_power_profile() {
    let c = cfg(&[
        (
            "share.toml",
            r#"
            [profile.fg]
            nice = -2
            [profile.au]
            nice = -4
            [roles]
            foreground = "fg"
            audio = "au"
            [roles.power.power-saver]
            foreground = ""
            "#,
        ),
        ("etc.toml", "[roles]\naudio = \"\"\n"),
    ])
    .unwrap();
    let on_ac = c.roles.for_power(Some("performance"));
    assert_eq!(on_ac.get(Role::Foreground), Some("fg"));
    assert_eq!(on_ac.get(Role::Audio), None, "etc.toml turned audio off");
    assert_eq!(c.roles.for_power(Some("power-saver")).get(Role::Foreground), None);
    assert_eq!(c.roles.for_power(None).get(Role::Game), None);

    let e = cfg(&[("x.toml", "[roles]\ngame = \"nope\"\n")]).unwrap_err();
    assert!(e.to_string().contains("unknown profile"), "{e}");
}

#[test]
fn scheduler_policy_and_pressure() {
    use super::policy::{Mode, SchedChoice};
    let c = cfg(&[(
        "p.toml",
        r#"
        [sched_ext]
        enable = true
        default = "uq"
        gaming = "uq:gaming"
        [sched_ext.power]
        power-saver = "scx_uq:powersave"
        performance = "eevdf"
        [eevdf]
        preempt = "full"
        [eevdf.power.power-saver]
        preempt = "lazy"
        base_slice_us = 4000
        [pressure]
        high = 30.0
        hold_secs = 10
        "#,
    )])
    .unwrap();
    let s = &c.sched_ext;
    assert_eq!(s.choose(Some("balanced"), false), SchedChoice::Uq(Mode::Auto));
    assert_eq!(s.choose(Some("performance"), false), SchedChoice::Eevdf);
    assert_eq!(s.choose(Some("power-saver"), true), SchedChoice::Uq(Mode::Gaming), "gaming wins");
    assert_eq!(s.choose(Some("power-saver"), false), SchedChoice::Uq(Mode::Powersave));
    assert_eq!(SchedChoice::Uq(Mode::Powersave).to_string(), "uq:powersave");
    assert_eq!(SchedChoice::Uq(Mode::Auto).to_string(), "uq");
    assert!(s.legacy.is_empty());
    // Nothing set: scx_uq in its automatic mode.
    assert_eq!(super::SchedExt::default().choose(None, false), SchedChoice::Uq(Mode::Auto));

    let ps = c.eevdf.for_power(Some("power-saver"));
    assert_eq!((ps.preempt.as_deref(), ps.base_slice_us), (Some("lazy"), Some(4000)));
    assert_eq!(c.eevdf.for_power(None).preempt.as_deref(), Some("full"));
    assert_eq!((c.pressure.high, c.pressure.low, c.pressure.hold_secs), (30.0, 5.0, 10));

    for bad in [
        "[sched_ext]\ndefault = \"lavd:turbo\"\n",
        "[sched_ext]\ndefault = \"uq:turbo\"\n",
        "[sched_ext]\ndefault = \"eevdf:gaming\"\n",
        "[eevdf]\npreempt = \"always\"\n",
        "[pressure]\nhigh = 4.0\n",
        "[pressure]\nhold_secs = 86400\n",
    ] {
        assert!(cfg(&[("b.toml", bad)]).is_err(), "{bad}");
    }
}

#[test]
fn the_old_devbox_name_is_scx_uq() {
    use super::policy::{Mode, SchedChoice};
    assert_eq!("devbox:gaming".parse::<SchedChoice>(), Ok(SchedChoice::Uq(Mode::Gaming)));
    assert_eq!("scx_devbox".parse::<SchedChoice>(), Ok(SchedChoice::Uq(Mode::Auto)));
    assert_eq!(SchedChoice::Uq(Mode::Gaming).to_string(), "uq:gaming");
}

#[test]
fn third_party_schedulers_become_uq_modes() {
    use super::policy::{Mode, SchedChoice};
    // What Bindle's old scdr-sched-ext module wrote.
    let c = cfg(&[(
        "40-bindle-sched-ext.toml",
        "[sched_ext]\nenable = true\ngaming = \"lavd:gaming\"\n[sched_ext.power]\nperformance = \"bpfland\"\npower-saver = \"scx_lavd:powersave\"\nbalanced = \"rusty:server\"\n",
    )])
    .unwrap();
    let s = &c.sched_ext;
    assert_eq!(s.gaming, Some(SchedChoice::Uq(Mode::Gaming)));
    assert_eq!(s.power["performance"], SchedChoice::Uq(Mode::Auto));
    assert_eq!(s.power["power-saver"], SchedChoice::Uq(Mode::Powersave));
    assert_eq!(s.power["balanced"], SchedChoice::Uq(Mode::Throughput));
    assert_eq!(s.legacy.len(), 4, "{:?}", s.legacy);
    assert!(s.legacy[0].contains("no longer runs"), "{:?}", s.legacy);
    // The strict parse (D-Bus, the pages) takes only scdr's own names.
    assert!("lavd:gaming".parse::<SchedChoice>().is_err());
    assert_eq!("uq:lowlatency".parse::<SchedChoice>(), Ok(SchedChoice::Uq(Mode::Lowlatency)));
}

#[test]
fn system_intervals_are_bounded() {
    let load = |toml: &str| Config::from_sources(vec![("t.toml".into(), toml.into())]);
    assert!(load("[system]\nrescan_secs = 86400\nexec_recheck_ms = 60000\n").is_ok());
    assert!(load("[system]\nrescan_secs = 18446744073709551615\n").is_err());
    assert!(load("[system]\nexec_recheck_ms = 60001\n").is_err());
}

#[test]
fn split_lists_replace_lower_files() {
    let cfg = |files: &[&str]| {
        Config::from_sources(files.iter().enumerate().map(|(i, t)| (format!("{i}.toml").into(), (*t).into())).collect())
            .unwrap()
    };
    let base = "[split]\napps = [\"com.anthropic.Claude\"]\nkeep = [\"chrome_crashpad*\"]\n";
    let c = cfg(&[base]);
    assert!(c.split.enabled && c.split.app("com.anthropic.Claude") && !c.split.app("org.kde.konsole"));
    // A later file turns it off.
    assert!(!cfg(&[base, "[split]\napps = []\n"]).split.enabled);
    // Nothing set: off.
    assert!(!cfg(&[""]).split.enabled);
}

#[test]
fn split_slice_limits_merge_and_validate() {
    let load = |files: &[&str]| {
        Config::from_sources(files.iter().enumerate().map(|(i, t)| (format!("{i}.toml").into(), (*t).into())).collect())
    };
    let base = "[split]\napps = [\"a\"]\nmemory_high = \"50%\"\nio_weight = 50\n";
    let c = load(&[base, "[split]\nio_weight = 80\n"]).unwrap();
    assert_eq!(c.split.limits.memory_high.as_deref(), Some("50%"));
    assert_eq!(c.split.limits.io_weight, Some(80));
    assert_eq!(
        c.split.limits.properties(),
        ["MemoryHigh=50%", "IOWeight=80", "CPUWeight="].map(String::from)
    );
    for good in ["4G", "512M", "infinity", "12.5%"] {
        assert!(load(&[&format!("[split]\nmemory_high = \"{good}\"\n")]).is_ok(), "{good}");
    }
    for bad in ["4GB", "lots", "150%", "0"] {
        assert!(load(&[&format!("[split]\nmemory_high = \"{bad}\"\n")]).is_err(), "{bad}");
    }
    assert!(load(&["[split]\nio_weight = 0\n"]).is_err());
}
