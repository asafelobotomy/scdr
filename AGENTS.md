# scdr

Process scheduling and priority daemon (`scdrd`) and control tool (`scdrctl`) for Arch Linux on EEVDF/sched_ext kernels. Rust, single crate. See `DESIGN.md` for rationale and roadmap.

## Commands
- Build: `cargo build`
- Test: `cargo test --locked` (includes `tests/file_length.rs`).
- Lint: `cargo clippy --locked --all-targets -- -D warnings` (what CI runs).
- Dry run against the shipped config, changing nothing: `cargo run --bin scdrctl -- list --share-dir data` and `cargo run --bin scdrd -- --dry-run --once --share-dir data`.
- Package for Arch: `cd packaging/arch && makepkg -si`; then `systemctl enable --now scdrd` and `systemctl --user enable --now scdr-session`.

## Layout
- `src/bin/scdrd/` (daemon; `peers.rs` holds its bus calls and signal streams) and `src/bin/scdrctl/` (CLI); library in `src/lib.rs` with modules such as `agent`, `apply`, `config`, `import`, `rules`, `service`, `watcher`, `policy`, `schedulers`, `procfs`, `dbus`.
- `tests/file_length.rs` (line-limit rule) and `tests/cli.rs` (`scdrctl`'s JSON against a throwaway config tree).
- `data/`: shipped config and units (`scdr.toml`, `scdrd.service`, `scdr-session.service`, `user@-io.conf` drop-in delegating io to user managers, D-Bus and polkit files), plus `kwin/`, `gnome-shell/`, `plasmoid/` (Plasma widget).
- `packaging/`: `arch/` (PKGBUILD), `aur/` (`scdr`, `scdr-git`), `install.sh`.

## Conventions
- No source file over 400 lines, tests included; `tests/file_length.rs` enforces it. Split into a module directory (`foo/mod.rs` + `foo/bar.rs`).
- Run `cargo clippy --all-targets` and `cargo test` before committing.
- Rust edition 2024, MSRV 1.85, MPL-2.0. Work on `main`. CI (`ci.yml`) runs clippy and tests. Pushing a `vX.Y.Z` tag runs `release.yml`: it uploads a source archive, builds the AUR package from it and keeps the AUR files (real checksum, `.SRCINFO`) as the `aur` artifact.
- User-facing changes get a bullet under `## [Unreleased]` in `CHANGELOG.md`.
- Release when needed, without asking: once user-facing changes (features, fixes) are pushed to `main` and CI is green, bump the version (minor for features, patch for fixes): rename `## [Unreleased]` in `CHANGELOG.md` to `## X.Y.Z — YYYY-MM-DD` (its bullets become the release notes) and start a new empty one, and set the version in `Cargo.toml`, `Cargo.lock`, `packaging/arch/PKGBUILD` (`pkgrel=1`), `packaging/aur/scdr/PKGBUILD` and `.SRCINFO`, and `packaging/aur/scdr-git` (see `fe4c41f`); commit `release: X.Y.Z` listing what changed, push it, tag `vX.Y.Z` on that commit, push the tag, and check that `release.yml` succeeds. Then publish to the AUR (`packaging/aur/README.md`): download the run's `aur` artifact, check its checksum against the release's `.sha256`, test-build it, and push it to `ssh://aur@aur.archlinux.org/scdr.git`, plus `scdr-git` from `packaging/aur/scdr-git/` after each release or when its files change. Publish `scdr-git` with a real `pkgver`, never the `X.Y.Z.r0.g0000000` placeholder: run `makepkg -o` in a copy so `pkgver()` writes the current one, then regenerate `.SRCINFO`; commit that PKGBUILD back to the repo too. Run `namcap` on the PKGBUILD and the built packages: no errors (expected warnings are in `packaging/aur/README.md`). The SSH key is served by Proton Pass's agent: `SSH_AUTH_SOCK=~/.ssh/proton-pass-ssh-agent.sock`.
- Do not edit or commit build output in `packaging/arch` (`pkg/`, `src/`, `*.pkg.tar.zst` are git-ignored).

## Gotchas
- The daemon acts on live processes and systemd units; prefer `--dry-run` while developing.
- Hyprland, niri and GNOME focus paths are tested against documented event formats only, not on those desktops (per README).
- scdrd exits 3 (no restart) while ananicy-cpp or system76-scheduler runs (`src/rivals.rs`); `--dry-run` skips the check.
- The session agent follows logind's `LockedHint` (`src/agent/lock.rs`) and sends `SetForeground(0)` while locked, so nothing stays boosted behind the lock screen.

- With scx_devbox running and announcing `/run/scx_devbox/api`, scdrd writes focus hints to `/run/scdr/devbox-hints` and its foreground/background roles step aside (`src/service/devbox.rs`, `scx_devbox/src/hints.h`, `devbox.focus.h`).
- `devbox` is a `[sched_ext]` choice like any scx_loader scheduler, but scdrd runs it through systemd (`StartUnit`/`StopUnit` on `scx_devbox.service`) after stopping scx_loader's scheduler (`src/policy/devbox.rs`); `schedulers::inventory` adds it when `/usr/bin/scx_devbox` exists.

- `[split]` (`src/config/split.rs`, `src/service/split.rs`): for listed apps, processes running a different binary from the app move into `app-<app>-tools-<pid>.scope` via busctl `StartTransientUnit` (run as the user) in `app-<app>\x2dtools.slice`, at scan or the 1.5 s exec re-check. The slice gets `memory_high`/`io_weight`/`cpu_weight` (undone on stop) and is sent to scx_devbox as a `neutral` hint. Test it against a dummy app scope with a dev `scdrd --no-dbus --share-dir <dir with only [split]>`, not on Claude itself.

## uQ integration
- uQ launches apps as `app-uq-<id>-<random hex>.scope` in `app.slice`, but Claude Desktop's launcher (`/usr/bin/claude-desktop`) re-wraps itself in `app-com.anthropic.Claude-<pid>.scope`, so `[split]`, the tools slice and the devbox hints see the same shape on uQ as on Plasma; `uq-com_anthropic_Claude` in `[split] apps` covers `CLAUDE_DISABLE_SYSTEMD_SCOPE=1`.
- uQ's units run in `session.slice`, and its `base.lua` restarts `scdr-session` with the session's environment. bindle's `scdr` module imports ananicy rules before removing ananicy, then enables `scdrd`; `scdr-sched-ext` turns on `[sched_ext]` through `/etc/scdr/rules.d/40-bindle-sched-ext.toml`.
- `uq/pages/scdr/` is the Scheduling page for uQ Settings (`uq_api = 3`), at parity with the Plasma widget's settings pages and laid out like uQ's own: `Page.qml` (a `SettingsPage` with banners, the confirm dialog and the write helpers), one `*Tab.qml` per tab (Overview, Roles, Scheduler, Rules, Tools; Preferences is `PrefsSection.qml` with `PrefRow.qml`), a `*Section.qml` per card, `ChoiceBox.qml`/`OptionalNumber.qml`/`AppRuleCard.qml`/`PlanView.qml`/`Banner.qml` helpers, and `.pragma library` scripts: `logic.js` parsing plus the `setPath` layer setter mirroring the Plasma widget's `SettingsStore.set`, `plans.js` (what the commands answer: `config show`, previews, check, list, bench lines, Status, Explain), `schedulers.js`, `profiles.js`, `rules.js`, `words.js`; `packaging/install.sh` installs the whole folder. Checks: `node --test tests/uq/*.test.mjs`, the QML tests `QT_QPA_PLATFORM=offscreen /usr/lib/qt6/bin/qmltestrunner -import tests/uq/stub -input tests/uq`, `sh tests/uq/install_test.sh` and `uqctl integrations check --no-programs uq/` (CI's `uq` job runs all four, with `uqctl` built from the uQ commit pinned in `UQ_REV`). Profile, rule and scheduler changes apply at once over D-Bus (`Resume`, `SetRoleEnabled`, `SetSettings`, `TryScheduler`, `EndSchedulerTrial`, `Reload`, 120 s deadline in `[dbus] timeout_ms`; `Explain` and `Status` are reads). `SetAppProfile` (one program's plain rule) is for uQ Tasks; the page's "Show in uQ Tasks" buttons run `uqtasks show PID` and appear only when `uqtasks --version` runs. Everything else is a `[[command]]` of `scdrctl` that uQ confirms with the plan of a `--dry-run --json` preview: `pause`, `schedulers install|update|git`, `config set|unset|reset` (Preferences; scdrd saves through `SetSettings`, so polkit asks), `bench --ndjson` (streamed), `import … --dry-run --json` (previews only: writing rules needs root, so the page shows the command), and the reads `config show`, `check`, `list`, `bench --check`. `scdrctl config` (`src/config/edit.rs`) only changes the keys in its `KEYS` table plus the per-power-profile choices; the loader still decides what is valid. Keep each `.qml` and `.js` under 400 lines.
