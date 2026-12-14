/* SPDX-License-Identifier: GPL-2.0 */
/* Shared between the BPF scheduler and its userspace loader. */
#ifndef __UQ_H
#define __UQ_H

enum uq_stat {
	DST_DIRECT_IDLE,   /* woken onto an idle CPU straight from select_cpu */
	DST_KTHREAD,       /* per-CPU kthread dispatched locally */
	DST_INTERACTIVE,   /* queued on the interactive (deadline) DSQ */
	DST_BATCH,         /* queued on the batch DSQ */
	DST_HINTED,        /* task carried a scdr latency hint (custom slice) */
	DST_PREEMPT_KICK,  /* interactive wakeup preempted a batch task */
	DST_IDLE_KICK,     /* woke an idle CPU for a queued task */
	DST_STARVE_RESCUE, /* batch served ahead of interactive (starvation guard) */
	DST_HINT_DEMOTED,  /* nice<0 / hinted task demoted to batch as a hog */
	DST_CGROUP_WEIGHTED, /* enqueue of a task whose cgroup factor is not 1.0 */
	DST_PERF_SET,      /* CPU frequency target sent (scx_bpf_cpuperf_set) */
	DST_FOCUS,         /* enqueue of a task in the focused app (scdr hint) */
	DST_BG_DAMPED,     /* enqueue of an unfocused app's task under contention */
	DST_RT_REENQ,      /* local queue sent back when an RT/deadline task took the CPU */
	UQ_NR_STATS,
};

/* Per-CPU frequency state (uq.perf.h); the loader reads perf for stats. */
struct cpu_perf {
	__u64 busy_since;	/* when the running task started; 0 when idle */
	__u64 busy;		/* busy time in the current window */
	__u64 win_start;
	__u32 util;		/* smoothed utilisation, of SCX_CPUPERF_ONE */
	__u32 perf;		/* last target sent; 0 = none yet (kernel default: max) */
};

/*
 * Tunables the running scheduler reads on every decision. They live in
 * .data, not .rodata, so the loader can change them while it runs: scdr's
 * modes (modes.h) are a few of these numbers, switched without a reload.
 * Plain racy reads: a decision made half under the old numbers is fine.
 */
struct uq_tune {
	__u64 slice_ns;		/* interactive slice */
	__u64 slice_min_ns;	/* floor under load */
	__u64 batch_slice_ns;	/* long, cache-friendly */
	__u64 batch_thresh_ns;	/* avg burst => batch */
	__u64 batch_max_wait_ns; /* per-CPU starvation guard */
	__u64 lag_ns;		/* max sleep credit */
	__u64 batch_min_run_ns;	/* before a batch task can be preempted */
	__u64 focus_bonus_ns;	/* how far focused tasks are sorted ahead */
	__u32 hint_thresh_mult;	/* x threshold if hinted */
	__u32 focus_thresh_mult; /* x threshold in the focused app */
	__u32 bg_factor_pct;	/* unfocused apps' weight under contention */
	__u32 perf_floor_hinted; /* frequency floor for hinted tasks, of 1024 */
	__u32 perf_headroom_pct; /* frequency target above measured use */
	__u32 preempt_batch;	/* interactive wakeups preempt batch tasks */
	__u32 mode;		/* enum uq_mode now applied, for stats */
};

enum uq_mode {
	MODE_DESKTOP,
	MODE_GAMING,
	MODE_THROUGHPUT,
	MODE_POWERSAVE,
	MODE_LOWLATENCY,
	UQ_NR_MODES,
};

/*
 * Per-CPU state is kept in arrays this long; the loader refuses a machine
 * with more possible CPUs rather than let two CPUs share a slot.
 */
#define MAX_CPUS 512	/* power of two, used as an index mask */

/* Focus hint slots (uq.focus.h, hints.h). */
#define MAX_HINTS 4

#define EXIT_MSG_LEN 256

#endif
