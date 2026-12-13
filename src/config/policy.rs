//! System-wide policy: whether scdr's own sched_ext scheduler (scx_devbox)
//! runs and in which mode, EEVDF tuning, and the CPU pressure thresholds
//! for the background role.
//!
//! ```toml
//! [sched_ext]                    # scx_devbox; needs a sched_ext kernel
//! enable = true
//! default = "devbox"             # "devbox" = automatic mode; "eevdf" = none
//! gaming = "devbox:gaming"       # optional: while a GameMode game runs
//! [sched_ext.power]
//! power-saver = "devbox:powersave"
//!
//! [eevdf]                        # used while scx_devbox doesn't run
//! preempt = "full"
//! [eevdf.power.power-saver]
//! preempt = "lazy"
//!
//! [pressure]                     # CPU PSI "some" avg10, in percent
//! high = 20.0
//! low = 5.0
//! hold_secs = 30                 # minimum time between switches
//! ```
//!
//! scdr used to drive third-party schedulers through scx_loader. Those
//! names (`lavd:gaming`, `bpfland`) still load: each becomes scx_devbox in
//! the matching mode, with a warning, so older config files keep working.

use super::ConfigError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::str::FromStr;

/// scx_devbox's modes. `Auto` lets scdr pick one of the others from what
/// the machine is doing; the rest pin it. Modes are tunables the running
/// scheduler takes at once, without reloading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Auto,
    Desktop,
    Gaming,
    Throughput,
    Powersave,
    Lowlatency,
}

pub const MODES: [&str; 6] = ["auto", "desktop", "gaming", "throughput", "powersave", "lowlatency"];

impl Mode {
    pub const ALL: [Mode; 6] = [Mode::Auto, Mode::Desktop, Mode::Gaming, Mode::Throughput, Mode::Powersave, Mode::Lowlatency];

    pub fn name(self) -> &'static str {
        MODES[self as usize]
    }
}

impl FromStr for Mode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let i = MODES.iter().position(|m| *m == s).ok_or_else(|| format!("unknown mode {s:?} (one of {})", MODES.join(", ")))?;
        Ok(Mode::ALL[i])
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A scheduler choice: the kernel's EEVDF, or scx_devbox in a mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchedChoice {
    Eevdf,
    Devbox(Mode),
}

/// scx_loader's mode names, for third-party choices in older config files.
const LEGACY_MODES: [(&str, Mode); 5] = [
    ("auto", Mode::Auto),
    ("gaming", Mode::Gaming),
    ("powersave", Mode::Powersave),
    ("lowlatency", Mode::Lowlatency),
    ("server", Mode::Throughput),
];

impl SchedChoice {
    /// Like `parse`, but a third-party scheduler from an older config
    /// (`lavd:gaming`) becomes scx_devbox in the nearest mode; the second
    /// value then says so, for a warning.
    pub fn parse_lenient(s: &str) -> Result<(Self, Option<String>), String> {
        if let Ok(c) = s.parse() {
            return Ok((c, None));
        }
        let (name, mode) = s.split_once(':').unwrap_or((s, "auto"));
        if name == "eevdf" || name.is_empty() || name.len() > 40 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("bad scheduler name {name:?}"));
        }
        let Some((_, mode)) = LEGACY_MODES.iter().find(|(m, _)| *m == mode) else {
            return Err(format!("unknown mode {mode:?} (one of {})", MODES.join(", ")));
        };
        let choice = SchedChoice::Devbox(*mode);
        Ok((choice, Some(format!("{s:?} is a third-party scheduler scdr no longer runs; using {choice}"))))
    }

    pub fn mode(self) -> Option<Mode> {
        match self {
            SchedChoice::Eevdf => None,
            SchedChoice::Devbox(m) => Some(m),
        }
    }
}

impl FromStr for SchedChoice {
    type Err = String;

    /// `eevdf`, `devbox` (automatic mode) or `devbox:<mode>`; `scx_devbox`
    /// is the same as `devbox`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s == "eevdf" {
            return Ok(SchedChoice::Eevdf);
        }
        let (name, mode) = s.split_once(':').unwrap_or((s, "auto"));
        if name != "devbox" && name != "scx_devbox" {
            return Err(format!("unknown scheduler {name:?} (devbox, or eevdf for the kernel's own)"));
        }
        Ok(SchedChoice::Devbox(mode.parse()?))
    }
}

impl fmt::Display for SchedChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SchedChoice::Eevdf => f.write_str("eevdf"),
            SchedChoice::Devbox(Mode::Auto) => f.write_str("devbox"),
            SchedChoice::Devbox(m) => write!(f, "devbox:{m}"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SchedExt {
    pub enable: bool,
    pub default: Option<SchedChoice>,
    pub gaming: Option<SchedChoice>,
    pub power: BTreeMap<String, SchedChoice>,
    /// Third-party choices that were mapped to scx_devbox, for the log.
    pub legacy: Vec<String>,
}

impl SchedExt {
    /// Gaming first, then the power profile, then the default (scx_devbox
    /// in automatic mode when nothing is set).
    pub fn choose(&self, power_profile: Option<&str>, gaming: bool) -> SchedChoice {
        let by_power = power_profile.and_then(|p| self.power.get(p));
        gaming
            .then_some(self.gaming.as_ref())
            .flatten()
            .or(by_power)
            .or(self.default.as_ref())
            .copied()
            .unwrap_or(SchedChoice::Devbox(Mode::Auto))
    }
}

/// EEVDF knobs; unset fields are left alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Eevdf {
    pub base_slice_us: Option<u32>,
    pub preempt: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct EevdfConfig {
    base: Eevdf,
    power: BTreeMap<String, Eevdf>,
}

impl EevdfConfig {
    pub fn for_power(&self, power_profile: Option<&str>) -> Eevdf {
        let mut e = self.base.clone();
        if let Some(over) = power_profile.and_then(|p| self.power.get(p)) {
            e.base_slice_us = over.base_slice_us.or(e.base_slice_us);
            e.preempt = over.preempt.clone().or(e.preempt);
        }
        e
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Pressure {
    pub high: f64,
    pub low: f64,
    /// Minimum seconds between switching the background role on and off.
    pub hold_secs: u64,
}

impl Default for Pressure {
    fn default() -> Self {
        Pressure { high: 20.0, low: 5.0, hold_secs: 30 }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawSchedExt {
    enable: Option<bool>,
    default: Option<String>,
    gaming: Option<String>,
    #[serde(default)]
    power: BTreeMap<String, String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawEevdf {
    base_slice_us: Option<u32>,
    preempt: Option<String>,
    #[serde(default)]
    power: BTreeMap<String, RawEevdfKnobs>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawEevdfKnobs {
    base_slice_us: Option<u32>,
    preempt: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawPressure {
    high: Option<f64>,
    low: Option<f64>,
    hold_secs: Option<u64>,
}

pub(super) fn merge_sched_ext(into: &mut SchedExt, path: &Path, raw: RawSchedExt) -> Result<(), ConfigError> {
    let mut parse = |s: &str| {
        let (choice, note) =
            SchedChoice::parse_lenient(s).map_err(|e| ConfigError::invalid(path, format!("[sched_ext]: {e}")))?;
        into_legacy(&mut into.legacy, path, note);
        Ok::<_, ConfigError>(choice)
    };
    let default = raw.default.as_deref().map(&mut parse).transpose()?;
    let gaming = raw.gaming.as_deref().map(&mut parse).transpose()?;
    let mut power = Vec::new();
    for (profile, choice) in raw.power {
        power.push((profile, parse(&choice)?));
    }
    if let Some(e) = raw.enable {
        into.enable = e;
    }
    into.default = default.or(into.default);
    into.gaming = gaming.or(into.gaming);
    into.power.extend(power);
    Ok(())
}

fn into_legacy(list: &mut Vec<String>, path: &Path, note: Option<String>) {
    if let Some(n) = note {
        list.push(format!("{}: [sched_ext] {n}", path.display()));
    }
}

pub(super) fn merge_eevdf(into: &mut EevdfConfig, path: &Path, raw: RawEevdf) -> Result<(), ConfigError> {
    let check = |k: &RawEevdfKnobs| -> Result<Eevdf, ConfigError> {
        if let Some(s) = k.base_slice_us {
            if !(100..=100_000).contains(&s) {
                return Err(ConfigError::invalid(path, format!("[eevdf] base_slice_us must be 100..100000, got {s}")));
            }
        }
        if let Some(p) = &k.preempt {
            if !["none", "voluntary", "full", "lazy"].contains(&p.as_str()) {
                return Err(ConfigError::invalid(path, format!("[eevdf] preempt must be none, voluntary, full or lazy, got {p:?}")));
            }
        }
        Ok(Eevdf { base_slice_us: k.base_slice_us, preempt: k.preempt.clone() })
    };
    let base = check(&RawEevdfKnobs { base_slice_us: raw.base_slice_us, preempt: raw.preempt })?;
    into.base.base_slice_us = base.base_slice_us.or(into.base.base_slice_us);
    into.base.preempt = base.preempt.or(into.base.preempt.take());
    for (profile, knobs) in raw.power {
        let k = check(&knobs)?;
        let e = into.power.entry(profile).or_default();
        e.base_slice_us = k.base_slice_us.or(e.base_slice_us);
        e.preempt = k.preempt.or(e.preempt.take());
    }
    Ok(())
}

pub(super) fn merge_pressure(into: &mut Pressure, path: &Path, raw: RawPressure) -> Result<(), ConfigError> {
    into.high = raw.high.unwrap_or(into.high);
    into.low = raw.low.unwrap_or(into.low);
    into.hold_secs = raw.hold_secs.unwrap_or(into.hold_secs);
    if into.hold_secs > 3600 {
        return Err(ConfigError::invalid(path, format!("[pressure] hold_secs must be 0..3600, got {}", into.hold_secs)));
    }
    if !(0.0..=100.0).contains(&into.low) || !(0.0..=100.0).contains(&into.high) || into.low >= into.high {
        return Err(ConfigError::invalid(path, format!(
            "[pressure] needs 0 <= low < high <= 100, got low={} high={}", into.low, into.high
        )));
    }
    Ok(())
}
