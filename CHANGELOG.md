# Changelog

## [Unreleased]

## 0.10.6 — 2026-12-28

- **A test desktop in a container is no longer treated as your desktop.** Rules that raise priority match a program by its path under `/usr`, but the path a process shows is the one inside its own container or sandbox. A compositor, sound server or shell started in a Podman container, or by an agent app's tools, got the real one's priority, its protection from the out-of-memory killer and a larger CPU share for its whole unit. An `exe` rule now matches only when the file is this system's own (the same file scdr sees at that path), and the shipped rules for the compositor, sound, the desktop shell and screen recorders skip an agent app's tools. `scdrctl explain` says when this applies. A program replaced by an upgrade while it runs still counts.
- The helpers udev runs for each device (`v4l_id`, `fido_id`, `libinput-device-group`) are left alone. They were demoted with system services and logged, dozens at a time at boot and when something was plugged in: about a third of scdrd's journal.
- With scx_uQ running, "CPU pressure: background role on/off" is no longer logged: scx_uQ handles background apps itself then, so the line reported a switch that changed nothing.
- At shutdown scdrd no longer says the login session's unit was "changed by something else" when the unit had simply ended.
- A malformed message from another program can no longer cut scdr off from D-Bus (zbus 6.9.0, RUSTSEC-2026-0724).

## 0.10.5 — 2026-12-26

- The files that build and check scdr are updated. Nothing changes in how it looks or works.

## 0.10.4 — 2026-12-26

- **An app, the session or a daemon is no longer held back because it ran pacman.** A profile with a low unit weight (package managers, transfers, indexers) used to lower the weights of the whole unit of whichever process matched first. On uQ that was the app that asked `pacman` or `flatpak` what is installed (oysterAV, uQ Settings, Claude's tools), the VPN daemon, and the login session's own unit with the compositor in it, each dropped to a quarter of its CPU and disk share until the command ended, and set and restored through systemd each time. A weight under 100 is now set only by the unit's own program. A program something else in the unit started keeps its own nice, policy and io values. `scdrctl explain` says when this applies.
- **scdrd is no longer woken for threads.** The kernel reports every thread that starts, renames itself or ends; a browser does that all day. A filter on the event socket now keeps those in the kernel. Measured here with 20,000 short threads: 1.0 s of CPU and 35,000 wake-ups before, none after. New threads are still reported while a profile sets a realtime policy, which is the one case that needs them.
- Reading a new process takes about a fifth less time (three calls per `/proc` file instead of up to ten), which is 10% less CPU for scdrd while a build starts thousands of programs.
- systemd's short-lived helpers (`(udev-worker)`, `(sd-…)`) are never touched. Each device event at boot, or on plugging something in, was reniced with system services and logged.
- Logging out or shutting down no longer makes scdrd try to reach a user's stopped systemd through a new login session (the `SCDR-012` and `SCDR-017` warnings in the last second of a shutdown).
- I/O priorities are reported as working on mq-deadline disks too (the class: rt, then be, then idle), not only under bfq.
- **scdrd rests when nothing is going on.** It checked CPU pressure and the scheduler every 2 seconds, always. The kernel now tells it when CPU pressure starts (a PSI trigger), so on a calm system it looks every 10 seconds and is back at 2 within two seconds of load, or at once when you change something. Kernels without PSI triggers keep the 2 second check.
- **The live graphs cost nothing while closed.** scdrd collects and sends the live numbers (pressure, scx_uQ's samples) only for 30 seconds after something read them. The bar widget and the Plasma widget read them while their popup is open; closed, they no longer wake every second and the graphs show a gap for that time. The bar icon's line is level at the last known CPU pressure while the popup is closed. A program of your own that listens to `Samples` should read the property every 10 seconds or so while it shows them.
- A compositor asked by an app to check a config file or print its version (`Hyprland --verify-config` from uQ Settings) no longer raises that app's unit for the moment it runs. A weight above 100 from a program something else in the unit started is now set 1.5 seconds after it starts, if it is still there.
- **Windows games from Lutris, Heroic, umu, gamescope and Steam shortcuts are treated as games** wherever they are installed, without GameMode: a Windows program started through one of those, Wine's own helpers aside. Before, only Steam's library folders, emulators and GameMode games were known.
- The `roles: 3 → audio-client` lines each time focus or audio moved are debug messages now; they were a quarter of scdrd's journal.
- `scdrctl config show` lists the scheduler set for each power profile (`sched_ext.power.performance`, `.balanced`, `.power-saver`), and `scdrctl config set sched_ext.default` says when one of them is used instead. Before, the change was saved, reported as done, and had no effect on that power profile.

## 0.10.3 — 2026-12-23

- **Screen readers say what every field is** on scdr's page in uQ Settings.
- The Plasma widget shows program and profile names as plain text, so a name written like a web page can't make it fetch a picture.

## 0.10.2 — 2026-12-22

- **Scroll bars are thin and stay where you can see them.** The bar widget's popup has a thin scroll bar while there is more than fits, in uQ's colours, and you can drag it. uQ's Settings › Look and layouts › Windows sets how wide it is and whether it hides until you scroll (uQ 0.3.112 or newer).

## 0.10.1 — 2026-12-22

- **Changed settings stand out.** On scdr's page in uQ Settings, a setting that isn't at its default is tinted, and a button beside it says what the default is and puts it back. A setting scdr's own files also set is compared with their value, since that is what unsetting yours goes back to.
- Every problem this app can report has a way out in uQ's Settings › Problems: a button that fixes it, a page to open or a command to copy. A crash record can be read only by you.
- **Fewer warnings about nothing.** A service that asks for idle CPU time only (`CPUWeight=idle`, such as oysterAV's guard) is left as it is; scdr couldn't read that and tried again every minute. Bindle's old scheduler file, which scdr already reads as its nearest mode, is no longer a warning.

## 0.10.0 — 2026-12-14

- **scx_devbox is now scx_uQ**: command and unit `scx_uq`, package `scx-uq` (and `scx-uq-bin`), config value `uq` / `uq:<mode>`, files `/run/scdr/uq-hints` and `/run/scx_uq/`. The upgrade replaces `scx-devbox`; `devbox` and `devbox:<mode>` in a config still work, and scdr replaces a scx_devbox still running from before the upgrade (the new unit conflicts with the old one).
- **Real-time tasks no longer hold up queued work.** When a real-time or deadline task (PipeWire's audio threads, migration threads) takes a CPU, the tasks already queued on that CPU go back to the shared queues for another CPU (kernel 6.19+). Checked in a VM on 7.3.8 with real-time spinners on every CPU under full load: about 1,000 hand-backs in 6 s and the scheduler stayed loaded.
- An interactive wakeup now preempts the batch task that has run longest, not always the one on the lowest-numbered CPU, so one build job isn't preempted over and over while the others never are.
- The loader refuses a zero batch slice or batch wait (a zero wait served builds ahead of every interactive task) and machines with more than 512 possible CPUs (per-CPU state would have been shared between two CPUs), and rejects any `..` in a hint's cgroup path.

## 0.9.0 — 2026-12-13

- **scdr runs only its own scheduler, scx_devbox, and switches its mode on its own.** scx_loader and the third-party sched_ext schedulers (lavd, bpfland, rusty and the rest) are gone, and so is the installer for them (`scdrctl schedulers`). scx_devbox has five modes (desktop, gaming, throughput, powersave, lowlatency) that change a few of its tunables while it runs: no reload, no trip through the kernel's bypass mode, and every task keeps what the scheduler learnt about it. In the automatic mode (the default) scdr picks gaming while a GameMode game runs, powersave on the power-saver profile, throughput once every screen has been locked for 30 s, and desktop otherwise; you can pin a mode by default, while gaming or per power profile. Checked on Arch's 7.3.8 kernel in a VM: 1,000 mode switches under full load and the scheduler stayed loaded.
- `[sched_ext]` is on by default and scdr depends on `scx-devbox`. On a kernel without sched_ext the Scheduling page says so and the kernel's own scheduler stays.
- Older `[sched_ext]` choices that name a third-party scheduler (`lavd:gaming`, `bpfland`, Bindle's old `40-bindle-sched-ext.toml`) still load as the nearest devbox mode, with a warning (new problem code SCDR-028; SCDR-001 retired).
- If scx_devbox is stopped by hand or ejected by the kernel, scdr leaves the kernel's own scheduler until its choice changes, and a failed start is retried once a minute instead of every two seconds. Restarting scdrd (an upgrade) no longer stops and restarts the scheduler; pausing still does.
- `scx_devbox.service` is skipped on a kernel without sched_ext (`ConditionPathExists=/sys/kernel/sched_ext`), so enabling it at boot is safe everywhere.
- The Scheduling page and the Plasma widget's Schedulers page show the running mode and why, list the modes with a Try button each, and drop the "Available schedulers" installer.

## 0.8.2 — 2026-12-13

- **uQ Tasks can set an app's priority again.** The system bus policy didn't let `SetAppProfile` through, so the bus refused it for everyone but root before scdrd (and polkit) saw it, and uQ Tasks' Priority dialog always ended as "cancelled". A test now checks that every method on `org.scdr.Daemon1` is in the policy.
- Screen recorders (wf-recorder, which uQ's Shift+Print recording uses, gpu-screen-recorder, wl-screenrec, OBS, Kooha) get a new `capture` profile (nice -4, IO be:2), so a recording doesn't drop frames while you work in another app under CPU pressure.
- Thumbnailers (`*-thumbnailer`, `ffmpegthumbnailer`), which uQportal starts for each file in a folder, get a new `thumbnailer` profile (batch, nice 10, IO be:7, no unit weights), so a folder of videos doesn't slow the window showing it.
- ClamAV's on-access scanner (`clamonacc`, `clamd`) is never touched: with on-access prevention every file an app opens waits for it, so demoting it with other system services slowed every app.

## 0.8.1 — 2026-12-11

- **Settings page looks like uQ's own.** Fixes the Rules tab, which hasn't loaded since uQ 0.3.78: uQ Settings now has its own RuleCard component, and the module's type won over the page's RuleCard.qml ("Cannot assign to non-existent property rule"). It is renamed AppRuleCard.qml. Also: every setting row has an icon (Preferences rows take their card's). The page test stubs move to uq-pagetest 1.1.0, whose SettingRow takes iconName.

## 0.8.0 — 2026-12-10

- A registered game's whole process tree gets the game role. GameMode registers one pid; for Wine/Proton games, Flatpak emulators and launchers that start the game as a child, that pid is a wrapper, so the game itself ran without the role. The role now covers a registered process's descendants, matched by (pid, start time), and registering or unregistering a game re-evaluates its tree. romforge and uQexec register their games.
- The Settings page uses uQ's `uq-page` kit.

## 0.7.0 — 2026-12-10

- A process that starts below the default (its unit's `Nice=19`, `CPUSchedulingPolicy=idle/batch`, `IOSchedulingClass=idle`, a positive `OOMScoreAdjust=`) keeps those values: rules and roles may lower them further but never raise them. `scdrctl explain` notes what was kept.
- Shipped rules: uqportal, uqpad and emobie-inputd get the desktop profile; common emulators get the game profile; hauler's haulerd gets the transfer profile.

## 0.6.4 — 2026-12-07

- serde_json 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650).

## 0.6.3 — 2026-12-06

- zbus 6.6.0.

## 0.6.2 — 2026-12-05

- Errors, codes and ids get a Copy to clipboard button (uQ's uq-copy kit 1.0.0).

## 0.6.1 — 2026-12-03

- scx_devbox builds without a sched_ext kernel: its Makefile takes the BTF from the running kernel, or else from the newest installed Arch kernel headers' vmlinux (`VMLINUX_BTF`).
- Releases also build scdr-bin and scx-devbox-bin, the prebuilt AUR packages.

## 0.6.0 — 2026-12-02

- D-Bus `SetAppProfile(name, profile)` edits one program's plain rule in the settings layer (an empty profile removes it), polkit-gated like `SetSettings`.
- The Scheduling page's running and boosted lists and the bar widget's details get "Show in uQ Tasks", shown only when uqtasks is installed.

## 0.5.5 — 2026-12-01

- File writes and program lookups use uQ's uq-fs kit.

## 0.5.4 — 2026-11-22

- scdrd no longer deadlocks at boot on a busy bus: signal streams are drained by tasks of their own, every bus call has a 10 s timeout, and SIGTERM/SIGINT end a slow scheduler step instead of waiting it out.

## 0.5.3 — 2026-11-22

- scdr's problems show in uQ: scdrd and the session agent log in uQ's format (uq-diag), a panic leaves a crash record, and every warning and error has a code (SCDR-001..027) explained in `uq/diag/scdr.toml`.

## 0.5.2 — 2026-11-20

- The AUR scx-devbox install note matches 0.5.x.

## 0.5.1 — 2026-11-19

- scdrd no longer wedges at startup waiting for power-profiles-daemon: startup bus calls are bounded to 3 s, the daemon is only asked once it owns its name, and scdrd looks again every 30 s.

## 0.5.0 — 2026-11-16

- Rebuilt uQ Scheduling page (`uq_api = 3`, six tabs).
- `scdrctl config show|set|unset|reset`, `--json` on check, list, import and schedulers, `--dry-run --json` plans for pause, import, schedulers and config, `bench --check` and `--ndjson`.

## 0.4.2 — 2026-11-13

- A user with no systemd user manager (the login screen's greeter) no longer sends every user's unit changes through `systemctl --machine`, which opened a login session per call.

## 0.4.1 — 2026-11-13

- Network-path daemons (opensnitchd, tailscaled, zerotier-one, openvpn, openconnect, resolvers and link services) are no longer demoted.
- New transfer profile for torrent and download clients (batch, nice 10, idle IO).
- Packaging: optional dependencies for the Plasma widget; scdr-git publishes a real pkgver.

## 0.4.0 — 2026-11-13

- scx_devbox is a scheduler choice like any scx_loader scheduler: scdrd starts and stops `scx_devbox.service` itself.
- uQ bar widget: status, pause/resume, role switches, boosted apps and live graphs.
- The uQ Scheduling page reaches parity with the Plasma widget's settings.
- VMs started from an agent's tools slice get the build profile.

## 0.3.0 — 2026-11-12

- uQ's Scheduling page, scx_devbox in the release package, agent-tool slices, focus hints for scx_devbox and live graphs.

## 0.2.0 — 2026-11-09

- The logind lock watcher builds against zbus 6.
