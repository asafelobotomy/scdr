# SCDR

A process scheduling and priority daemon for Arch Linux on EEVDF and
sched_ext kernels (6.12+). It's a modern successor to
[system76-scheduler](https://github.com/pop-os/system76-scheduler), drawing on
ananicy-cpp, GameMode, scx-loader and the sched-ext schedulers. See [DESIGN.md](DESIGN.md) for the
reasoning and the roadmap.

**Status: milestone 5.** Rule-based per-process priorities, systemd unit
weights, live roles for the focused app, audio and games, pressure-driven
background demotion, sched_ext / EEVDF policy, rule importers, and a latency
benchmark. Packaged for the AUR (`packaging/aur`).

## What it does

- Watches process fork/exec/exit through the kernel's proc connector (netlink).
  No BPF toolchain or helper process. Falls back to rescans when that isn't
  available.
- Matches each process against TOML rules (name, exe, cmdline, cgroup, parent,
  uid, with `not_` negations) and applies a profile to **every thread**:
  - `nice`
  - `sched` policy
  - `slice_us`: the EEVDF per-task time slice, the modern replacement for the
    CFS latency knobs
  - `io` priority
  - `oom_score_adj`
  - `uclamp_min`/`uclamp_max`: CPU frequency hints, applied only while a CPU
    uses the schedutil governor
- Sets `cpu_weight`/`io_weight` on the process's systemd unit (service or app
  scope) through systemd itself (`systemctl set-property --runtime`, reaching
  user units via `--machine=USER@`). systemd turns the cgroup controllers on
  where needed and stays the owner of the cgroup tree. Weights a unit sets
  itself are never overridden; KDE's baloo ships with `CPUWeight=1`, for example.
- Reports per disk whether io priorities and `IOWeight=` take effect (only
  under bfq, or with iocost). systemd doesn't delegate the io controller to
  user managers, so `IOWeight=` on apps would do nothing; the package adds
  it (`user@.service.d/50-scdr-io.conf`), effective once systemd reloads, which installing the package does. `[system] iocost = true` enables iocost where it
  would help.
- Only changes values it owns. It remembers each process's original state and
  leaves alone threads that rtkit, GameMode, `renice` or `chrt` changed.
- Leaves launchers (`nice`, `chrt`, `gamemoderun`, …) and anything they start
  alone. It also spots processes started through them after they've exec'd away.
- Roles give processes no rule matches a profile for what they're doing now:
  - `foreground`: the focused window's app (its whole `app.slice` unit), from a
    KWin script loaded for the session only (nothing is written to kwinrc)
  - `audio`: processes with a *running* PipeWire audio stream
  - `game`: processes registered with GameMode

  A per-user session agent (`scdrctl agent`, run by `scdr-session.service`)
  reports these. Focus comes from a KWin script on Plasma, Hyprland's or
  niri's IPC, or the bundled GNOME Shell extension (`gnome-extensions enable
  scdr-foreground@scdr`); the Hyprland, niri and GNOME paths are tested
  against their documented event formats but not yet on those desktops; scdrd only accepts pids owned by the calling user. Roles can
  differ per power-profiles-daemon profile, e.g. no foreground boost on
  power-saver. While the screen is locked (logind's `LockedHint`, which
  uQ, Plasma and GNOME set) no app counts as focused, so the last window
  isn't boosted behind the lock screen.
- Under CPU pressure (PSI above `[pressure] high`), apps that aren't focused
  get the `background` role (`CPUWeight=50`) until pressure drops below
  `low`, switching at most once every `hold_secs` (30 s). Without a session
  agent nothing is demoted, since scdr can't tell which app is focused.
  `scdrctl status` also shows memory and io pressure, which scdr doesn't act
  on: its levers share CPU and disk time, they don't free memory.
- Its own scheduler, and only its own: on kernels with sched_ext, scdr runs
  scx_uq (`[sched_ext]`, on by default) and switches its **mode** as you
  work: gaming while a GameMode game runs, power saving on the power-saver
  profile, throughput once every screen has been locked for 30 s, desktop
  otherwise (or a mode you pin). A mode switch is a few numbers written into
  the running scheduler, never a reload. If you stop scx_uq by hand, scdr
  leaves it stopped until its choice changes. scdr no longer drives
  third-party schedulers through scx_loader; older `lavd`/`bpfland` choices
  are read as the nearest scx_uQ mode, with a warning (SCDR-028). `[eevdf]`
  sets the kernel's base slice and preemption mode, per power profile, while
  scx_uq doesn't run.
- [`scx_uq/`](scx_uq/README.md): scx_uQ, uQ's sched_ext scheduler (named
  scx_devbox until 0.9), shaped for development work down to low-end
  machines running LLM agent apps. It reads scdr's
  profiles from each task (`sched = "batch"`, `slice_us`, `nice`), so builds
  and indexers wait while the desktop and short agent tool calls go first.
  While it runs, scdr hands it the focused app and your `app.slice` as hints
  (`/run/scdr/uq-hints`) and its foreground and background roles step
  aside: a focus change is one file write instead of renicing every thread
  of two apps and two systemctl calls. They come back if scx_uQ stops.
  Packaged separately as `scx-uq` by the same PKGBUILD, which scdr
  depends on; scdr starts and stops its unit.
- Splits agent tools out of their app (`[split]`, on for Claude Desktop):
  Claude Desktop runs Claude Code sessions, their shells, tests and
  compilers, and MCP servers inside its own app scope, so they counted as
  "the focused app". scdr moves each process running a different binary
  from the app, with what it starts, into `app-<app>-tools-<pid>.scope`
  (through systemd, a second after it starts, so short commands are left
  alone). The tool scopes share `app-<app>-tools.slice`, which gets limits
  for all of them together: `MemoryHigh=50%`, so a runaway build is
  reclaimed and slowed before the app's window is swapped out, and
  `IOWeight=50`, so the window's reads go ahead of a build's writes.
  scx_uq's focus then covers only the app's window; the tools are
  neither boosted nor held back as a background app.
- Restores everything on `systemctl stop scdrd`: threads, unit weights,
  autogroup and iocost. systemd keeps an empty runtime drop-in
  (`CPUWeight=`) for each unit it touched under `/run`; it has no effect and is
  gone after a reboot.
- `scdrctl explain <pid|name>` shows:
  - the matched rule and its file
  - the profile and what it inherits
  - original, target and current values
  - per-thread results
  - caveats, e.g. that io priority is ignored on disks without bfq or mq-deadline

## Build and install

```sh
cd packaging/arch && makepkg -si
systemctl enable --now scdrd
systemctl --user enable --now scdr-session   # roles: focus, audio, games
```

Or for development:

```sh
cargo build
cargo test
# See what the shipped config would do, without changing anything:
cargo run --bin scdrctl -- list --share-dir data
cargo run --bin scdrd -- --dry-run --once --share-dir data
```

## Panel widget (KDE Plasma 6)

The package installs a Plasma widget: right-click the panel, *Add or Manage
Widgets*, search for "SCDR". It shows the active scheduler, CPU pressure and
power profile, switches each role on or off, lists the apps boosted right now
(grouped by app), and pauses or resumes scdr. It's plain QML talking to scdrd
over the system bus and follows the daemon's `State` and `Samples` properties,
so it doesn't poll. Changing anything needs root or polkit's `org.scdr.control`, which asks
for your password and remembers it for a few minutes.

Its settings (the gear in the popup, or right-click → *Configure SCDR…*) have
five pages:

- **Schedulers**: turn scx_uq on or off, pin its mode (default, while
  gaming and per power profile; Automatic unless you do), set EEVDF's
  preemption and base slice, and try any mode right away without saving it.
- **Pressure & I/O**: background-role thresholds and hold time, iocost, autogroup.
- **Roles**: the profile each role gives, by default and per power profile.
- **Profiles**: edit any profile or add your own.
- **Rules**: add, reorder and edit your rules; the shipped and /etc rules are
  listed below them.

scdrd checks what you save on top of the other config files, then writes it
to `/var/lib/scdr/settings.toml`, the highest-precedence layer, and reloads.
Your files in `/etc/scdr` are never rewritten; delete `settings.toml` to drop
everything set in the widget.

## uQ desktop

On [uQ](https://github.com/asafelobotomy/uq), the package adds a **Scheduling** page to
Settings → Apps (`uq/pages/scdr/`; it does nothing without uQ). It shows whether scdr is running,
pauses and resumes it, switches each boost on or off, picks the CPU scheduler, lists and edits
your own app rules, and turns "follow the focused window" on or off. It updates when scdr's state
changes.

Changes ask for the `org.scdr.control` password, as in the Plasma widget; pausing and removing a
rule ask you to confirm first. To try the page without installing it:
`uq-settings --plugin-dir uq/pages`.

It also adds a **bar widget** (`uq/widgets/scdr/`, shown while scdrd runs): a small CPU icon
with a sparkline of CPU pressure, or two bars while paused. Clicking it opens a popup with the
state, the active scheduler and power profile, a Pause/Resume button, the per-role switches, what
is boosted now, and the Plasma widget's live graphs (the focused app's wait to run, tasks
scheduled per second, pressure and the CPU frequency target; the first two need scx_uq). The
widget keeps three minutes of history while the popup is closed; on uQ with `ctx.view` it stops
sampling while the bar is hidden and picks up again when it shows. Its D-Bus calls end after 2 s, so
while polkit waits for the password the popup says so and follows the change through `State`.

## Using it

```sh
scdrctl status            # daemon state, managed counts, autogroup/sched_ext/io facts
scdrctl explain plasmashell
scdrctl explain 1234 --offline   # evaluate the config without the daemon
scdrctl list [--all]      # which profile each process would get (offline)
scdrctl ps                # what scdrd is applying right now, and why
scdrctl pause | resume    # restore everything / start again (polkit)
scdrctl role background off   # switch a role off or on (polkit)
scdrctl check [--json]    # validate config files
scdrctl config show       # the settings made in the widget; set|unset|reset change them (add --dry-run to preview)
systemctl reload scdrd    # or: scdrctl reload (root)
```

## Configuration

The defaults live in `/usr/share/scdr/scdr.toml` and are documented inline.
Override them in `/etc/scdr/scdr.toml` or `/etc/scdr/rules.d/*.toml`; rules
from `/etc` are tried first, and the first match wins.

```toml
[profile.my-renderer]
inherit = "build"
nice = 10

[[rule]]
profile = "my-renderer"
name = ["blender"]
cmdline = ["* -b *"]   # background renders only
```

## Importing ananicy-cpp and system76-scheduler rules

scdrd won't run beside ananicy-cpp or system76-scheduler: the two would undo
each other's priorities. `scdrd.service` conflicts with their units, and
scdrd exits (code 3, no restart) if one is running anyway. Import their rules
first, then disable them.

```sh
# The CachyOS/ananicy game list (~13.5k names) as one rule:
scdrctl import ananicy /etc/ananicy.d --only Game -o /etc/scdr/rules.d/50-ananicy.toml
# system76-scheduler config and extra assignments:
scdrctl import system76 /etc/system76-scheduler/config.kdl \
    /etc/system76-scheduler/process-scheduler/*.kdl -o /etc/scdr/rules.d/50-system76.toml
systemctl reload scdrd
```

Imported profiles are prefixed (`ananicy-`, `s76-`). rules.d files are tried
before the shipped config, so the ananicy importer skips names your rules
already match (`--keep-overlaps` to include them), and `--only` limits it to
the types you want. Importing everything also brings CachyOS's opinions with
it: NetworkManager as a background service, or `bash` at nice -4. The
output is checked with scdr's own config loader before it's written.

## Benchmark

`scdrctl bench --repeat 5` measures how late an interactive-style thread
(1 ms sleeps) wakes while twice as many busy threads as CPUs run, under
scdr's levers. Run it with scdrd stopped. One run on an i5-8300H (8 CPUs,
EEVDF, kernel 7.1), medians of 5 rounds:

| scenario | p99 | max | load throughput |
|---|---|---|---|
| baseline | 794 µs | 8.3 ms | 100% |
| probe slice 2000 / 1000 / 500 µs | 1.1–1.3 ms | 4.8–14 ms | ~100% |
| load at nice 5 (background) | 468 µs | 2.8 ms | ~90% |
| slice 1000 µs + load nice 5 | 706 µs | 2.9 ms | ~90% |

Lowering the competing load's priority (nice, `CPUWeight`) is what helps a
waking task. A shorter EEVDF slice made no measurable difference for this
sleep/wake pattern, so the default `slice_us` values are not yet justified by
data. Measure on your hardware before relying on them.

## Contributing

- **No source file over 400 lines**, tests included. `tests/file_length.rs`
  enforces this in `cargo test`. When a file grows past that, split it into a
  module directory.
- Run `cargo clippy --all-targets` and `cargo test` before committing.
