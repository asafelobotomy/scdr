# scx_uQ

uQ's sched_ext scheduler (binary and unit `scx_uq`, package `scx-uq`; called
scx_devbox until scdr 0.9). It sits under [scdr](../README.md): scdr decides
*what* each process is and which mode fits, and scx_uQ turns that into
scheduling. It is shaped for a desktop doing development work, down to
low-end machines (4c/8t laptops, tight RAM) running LLM agent apps such as
Claude Desktop and Claude Code.

Unlike the rest of scdr (MPL-2.0), this directory is GPL-2.0: the kernel only
loads sched_ext schedulers with a GPL-compatible license.

## The workload

- A compositor and a few Electron/Chromium processes that must stay smooth
  while you read and type.
- An agent firing off many short tool processes (git, rg, sh, node, test
  runners) and waiting on each one: their latency is the agent's latency.
- Occasional CPU hogs (rustc, cc1, ld, qemu, rust-analyzer) that will take
  every core you have.
- Not enough memory, so kswapd and kworkers need CPU at the worst moments.

## Policy

| | |
|---|---|
| **Interactive DSQ** | Ordered by deadline = vruntime + expected burst, so tasks that run briefly and sleep go first. Slice 3 ms, shrinking toward 0.5 ms as the queue grows. |
| **Batch DSQ** | Served only when the interactive DSQ is empty; 12 ms slices for cache-friendly throughput. A per-CPU starvation guard has each CPU serve it at least every 60 ms. |
| **Two vtime clocks** | Interactive and batch tasks keep separate virtual clocks, so a nice-15 compiler racing ahead doesn't wipe out the interactive tasks' fairness history. |
| **Batch preemption** | An interactive wakeup that finds no idle CPU preempts a CPU running a batch task, once that task has had ≥1 ms (no thrashing): its own last CPU if it is one, else the batch task that has run longest, so one build job isn't preempted over and over. |
| **Real-time hand-back** | When a real-time or deadline task (PipeWire's audio threads, migration threads) takes a CPU, the tasks already queued on that CPU go back to the shared queues for another CPU (kernel 6.19+, a `sched_switch` tracepoint; dropped quietly where the kernel refuses it). Per-CPU kthreads handed back wait in the shared queue, so they can't loop into the kernel's reenqueue limit. |
| **cgroup weights** | `cpu.weight` is honoured. Each cgroup keeps a flattened factor (product of weight/100 down from the root, fixed point); a task is charged vruntime and deadline at nice weight × cgroup factor, clamped to 1–10000, so weight 1 is deprioritised but never starved. |
| **Per-CPU kthreads** | Dispatched straight to their CPU. |
| **Idle CPU pick** | The kernel default: SMT-aware, prefers the previous CPU, keeps migrations low. |
| **Focus (scdr hints)** | scdr writes the focused app's cgroup and each user's `app.slice` to `/run/scdr/uq-hints`; the loader turns them into cgroup ids in the scheduler's memory. Focused tasks are shielded from batch demotion, sorted ahead by 3 ms and get the frequency floor. Unfocused apps are weighted to 50% only while the CPUs are contended. An agent app's tools slice (scdr's `[split]`) is sent as neutral: it gets neither. A focus change is one file write. |
| **CPU frequency** | Under the schedutil governor, sets each CPU's frequency target from its measured utilisation (10 ms windows, fast rise, slow decay, 25% headroom, scaled to the CPU's capacity), with a 75% floor for scdr latency-hinted tasks. The kernel's default without this is maximum on every busy CPU. Drivers that choose frequencies themselves (intel_pstate active, amd-pstate active) ignore it. `-F` turns it off. |
| **Idle CPU pick** (kfunc) | `scx_bpf_select_cpu_and()`, falling back to the deprecated `scx_bpf_select_cpu_dfl()` on kernels without it. |
| **CPU hotplug** | Handled, so suspend/resume and CPUs going offline don't unload it. If the kernel unloads it anyway, the loader restarts it in place when the kernel asks, or exits non-zero so systemd does. |

### How scdr drives it

scx_uq reads the same per-task knobs scdr already sets, so scdr needs no
changes and your scdr rules keep meaning the same thing:

| scdr profile field | effect under scx_uq |
|---|---|
| `sched = "batch"` / `"idle"` (`build`, `package-manager`, `indexer`) | always batch |
| `slice_us` (`audio`, `compositor`, `foreground`, `game`) | used as the task's slice; needs 4× the burst to be demoted to batch |
| `nice` < 0 (`desktop`, `compositor`, …) | needs 4× the burst to be demoted to batch |
| `nice` (any) | weights vruntime: nice 15 accrues it much faster |
| focus and `app.slice` (session agent) | sent as hints (above); scdr's foreground and background roles then step aside, and come back if scx_uQ stops |
| `cpu_weight` (`CPUWeight=` on units: compositor/audio 400, focused app 300, desktop 200, background 50, `background.slice` 30, baloo 1) | honoured: multiplies the task's weight, so a weight-400 unit accrues vruntime 4x slower than a default one |

Tasks no rule covers are classified by behaviour: an average run burst between
sleeps above 8 ms (with hysteresis) makes a task batch. Favoured tasks (nice < 0
or a slice hint) still are, at 32 ms: scdr's `foreground` role covers the whole
focused app, so when that app is Claude Desktop it also covers every node,
qemu or test runner the agent starts, and those must not compete as
interactive. Kernel threads are never demoted, which keeps reclaim (kswapd)
moving under memory pressure.

cgroup weights are an approximation of the kernel's hierarchical split. A
cgroup's factor is computed from its parent's when it is created; changing a
cgroup's weight later updates that cgroup only, not descendants that already
exist, and weights count against the default 100 rather than against siblings.
scdr sets weights on leaf-ish units, where this makes no difference.

scx_uq is scdr's only scheduler: scdr starts and stops
`scx_uq.service` itself (`[sched_ext] default = "uq"`, the shipped
default), so don't enable the unit as well. With `[sched_ext]` off, run the
unit by hand as below; scdr's rules, roles and pressure handling keep working
underneath either way.

### Modes

scdr switches scx_uq between modes while it runs: it writes
`mode <name>` to the hints file and the loader rewrites a handful of
tunables in the scheduler's `.data` (`struct uq_tune`, `src/modes.h`).
No reload, no trip through the kernel's bypass mode, and every task keeps
the burst history and vruntime the scheduler learnt about it. Each mode
scales the options below (which are the desktop mode):

| mode | what changes | when scdr's automatic mode picks it |
|---|---|---|
| desktop | the options as given | otherwise |
| gaming | slice ×2/3; hinted and focused tasks shielded from batch twice as long; focus bonus ×5/3; unfocused apps 30% under contention; batch preempted after half the run and served every 100 ms; 7/8 frequency floor | a GameMode game runs |
| throughput | slices ×2; batch served twice as often and preempted after 4× the run; focus bonus ÷3; no damping of unfocused apps | every screen locked for 30 s |
| powersave | slice ×4/3, batch slice ×5/3, batch preempted after 2× the run; 10% frequency headroom instead of 25%, 1/2 floor | power-saver profile |
| lowlatency | slice ÷3, floor ÷2, batch preempted after ¼ of the run, sleep credit ×1.5, 7/8 floor | never (pin it for audio work) |

The hints API version (`/run/scx_uq/api`) is 2 since modes; scdr writes
mode lines to version 1 loaders too, which skip them. A missing hints file
means desktop. The stats file's samples carry the mode they ran in.

## Results

**Don't A/B schedulers on a desktop you're using.** Each round switches the
whole machine's scheduler, and doing that under Electron apps has crashed
Claude Desktop (its "webview unresponsive" watchdog). Use a spare session or a
VM; `abtest.sh` refuses to run without `I_KNOW=1`.

`tools/abtest.sh` runs `tools/latbench.c` under each scheduler in alternating
rounds, with 16 spinners: *sleep* is how late a thread sleeping 1 ms wakes,
*spawn* is fork + exec + reap of `/bin/true` back to back (an agent's tool
calls). i5-8300H (4c/8t), 16 GB, kernel 7.2.9, scdrd running, a desktop and
other builds in the background, 2 rounds of 6 s.

Spinners at nice 0 (`LAUNCH=service`):

| | sleep p50 | sleep p99 | spawn p99 | spawn max | spawns / 6 s | spinners |
|---|---|---|---|---|---|---|
| EEVDF | 56 µs | 3.1–3.5 ms | 6.6–8.4 ms | 32–49 ms | 2.4–2.6k | 100% |
| scx_uq | 57 µs | 0.7–0.9 ms | 1.5–2.0 ms | 3.7–3.8 ms | 7.6–8.0k | ~95% |

Spinners inheriting scdr's foreground boost (`LAUNCH=scope`, the case of an
agent in the focused Claude Desktop starting CPU hogs):

| | sleep p50 | sleep p99 | spawn p99 | spawn max | spawns / 6 s |
|---|---|---|---|---|---|
| EEVDF | 56 µs | 2.1–2.6 ms | 6.7–7.7 ms | 17–30 ms | 2.7k |
| scx_uq | 57 µs | 0.9–1.8 ms | 1.3–1.4 ms | 3.3–4.1 ms | 8.1–8.5k |

Overhead: about 0.6 s of BPF time per 10 s across 8 CPUs under that load
(`dispatch` ~1.6 µs, the rest under 1 µs per call); the loader uses ~2 MB.

## Build and run

Needs clang, bpftool, libbpf, and a kernel with sched_ext (6.12+).

```sh
make
sudo ./build/scx_uq -i 2          # stats every 2 s; Ctrl-C to stop
I_KNOW=1 tools/abtest.sh eevdf ./build/scx_uq  # A/B against EEVDF (stop the service first)
```

Install as a service, either from scdr's Arch packaging (a split package:
`cd packaging/arch && makepkg -si` installs `scdr` and `scx-uq`) or by
hand into `/usr/local`:

```sh
sudo make install
sudo systemctl enable --now scx_uq
```

The build takes `vmlinux.h` from the running kernel's BTF, so it needs a
kernel with sched_ext; the result is CO-RE and loads on other sched_ext
kernels.

Only one sched_ext scheduler can run: the unit conflicts with scx_loader's. If the kernel ejects scx_uq (a stall or an error), the
system is already back on EEVDF; the unit retries 3 times and then stays there.

## Tuning

| option | default | |
|---|---|---|
| `-s, --slice-us` | 3000 | interactive slice |
| `-m, --slice-min-us` | 500 | slice floor under load |
| `-b, --batch-slice-us` | 12000 | batch slice |
| `-t, --batch-thresh-us` | 8000 | average burst that makes a task batch |
| `-H, --hint-thresh-mult` | 4 | threshold multiplier for nice < 0 / slice-hinted tasks |
| `-w, --batch-max-wait-ms` | 60 | per-CPU starvation guard |
| `-p, --batch-min-run-us` | 1000 | least run time before a batch task can be preempted |
| `-l, --lag-us` | 20000 | most sleep credit a waking task gets |
| `-n, --no-preempt` | | never preempt batch for interactive wakeups |
| `-F, --no-cpufreq` | | leave CPU frequency targets at the kernel default (maximum) |
| `-i, --stats` | 0 | print counters every N seconds |

Stats: `direct_idle` (woke onto an idle CPU), `interactive` / `batch`
(enqueues per DSQ), `scdr_hint` (enqueues carrying an scdr slice),
`preempt_batch`, `idle_kick`, `starve_rescue`, `hint_demoted` (enqueues of a
favoured task demoted to batch as a hog), `cgroup_weighted` (enqueues of
tasks in a cgroup whose factor is not 1.0), `perf_set` (frequency targets
sent), `focus` / `bg_damped` (enqueues of focused tasks / of unfocused apps' tasks
under contention) and `perf_avg` (mean target over CPUs, of 1024).
