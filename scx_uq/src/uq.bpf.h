/* SPDX-License-Identifier: GPL-2.0 */
/* Tunables, state, maps and helpers for uq.bpf.c. */
#ifndef __UQ_BPF_H
#define __UQ_BPF_H

#define BPF_STRUCT_OPS(name, args...) \
	SEC("struct_ops/" #name) BPF_PROG(name, ##args)
#define BPF_STRUCT_OPS_SLEEPABLE(name, args...) \
	SEC("struct_ops.s/" #name) BPF_PROG(name, ##args)

/* DSQ ids double as indexes into vtime_now[]. */
#define INTERACTIVE_DSQ	0
#define BATCH_DSQ	1
#define CPU_IDX(cpu)	((u32)(cpu) & (MAX_CPUS - 1))

#define PF_KTHREAD	0x00200000
#define SCHED_BATCH	3
#define SCHED_IDLE	5
#define NICE_0_PRIO	120

/*
 * Tunables (uq.h): these defaults are the desktop mode; the loader
 * overwrites them from its options before load and on each mode change.
 */
struct uq_tune tune = {
	.slice_ns = 3000000ULL,
	.slice_min_ns = 500000ULL,
	.batch_slice_ns = 12000000ULL,
	.batch_thresh_ns = 8000000ULL,
	.batch_max_wait_ns = 60000000ULL,
	.lag_ns = 20000000ULL,
	.batch_min_run_ns = 1000000ULL,
	.focus_bonus_ns = 3000000ULL,
	.hint_thresh_mult = 4,
	.focus_thresh_mult = 2,	/* 2 x 8 ms is about a frame */
	.bg_factor_pct = 50,
	.perf_floor_hinted = 768,	/* 75% */
	.perf_headroom_pct = 25,
	.preempt_batch = 1,
	.mode = MODE_DESKTOP,
};

/* Set by the loader before load. */
const volatile u32 nr_cpus = 1;

/*
 * Global state. Racy plain accesses are fine: these are heuristics.
 * Each class has its own vtime clock, so a nice-15 compiler racing ahead in
 * the batch queue doesn't drag the interactive clock (and every interactive
 * task's sleep credit) along with it.
 */
u64 vtime_now[2];
u64 batch_nonempty_since;	/* when the batch DSQ last became non-empty */
u64 cpu_batch_since[MAX_CPUS];	/* batch task's start on this CPU; 0 = none */
u64 cpu_batch_served[MAX_CPUS];	/* last time this CPU ran a batch task */

/* Exit info for the loader. */
s32 exit_kind;
s64 exit_code;
char exit_reason[EXIT_MSG_LEN];
char exit_msg[EXIT_MSG_LEN];

struct task_ctx {
	u64 vruntime;	/* weighted runtime on its class's clock */
	u64 avg_burst;	/* EWMA of runtime between sleeps */
	u64 burst;	/* runtime since the task last slept */
	u64 run_at;	/* when it last started running */
	u32 cgw;	/* cached cgroup factor, CGW_ONE = 1.0 (see uq.cgroup.h) */
	u32 cgw_gen;	/* cgw_gen value cgw was computed under */
	u32 fgen;	/* hints_gen + 1 that fclass was computed under */
	u8 fclass;	/* focus class from scdr's hints (uq.focus.h) */
	u64 enq_at;	/* when it last became runnable or was queued; 0 = running */
	bool batch;
};

struct {
	__uint(type, BPF_MAP_TYPE_TASK_STORAGE);
	__uint(map_flags, BPF_F_NO_PREALLOC);
	__type(key, int);
	__type(value, struct task_ctx);
} task_ctxs SEC(".maps");

struct {
	__uint(type, BPF_MAP_TYPE_PERCPU_ARRAY);
	__uint(key_size, sizeof(u32));
	__uint(value_size, sizeof(u64));
	__uint(max_entries, UQ_NR_STATS);
} stats SEC(".maps");

static __always_inline void stat_inc(u32 idx)
{
	u64 *cnt = bpf_map_lookup_elem(&stats, &idx);

	if (cnt)
		(*cnt)++;
}

static __always_inline struct task_ctx *lookup_tctx(struct task_struct *p)
{
	return bpf_task_storage_get(&task_ctxs, p, 0, 0);
}

static __always_inline u64 min64(u64 a, u64 b) { return a < b ? a : b; }
static __always_inline u64 max64(u64 a, u64 b) { return a > b ? a : b; }

static __always_inline bool vtime_before(u64 a, u64 b)
{
	return (s64)(a - b) < 0;
}

/* Inverse-weight scaling: weight 100 = 1.0, so heavier tasks are charged less. */
static __always_inline u64 scale_inv(u64 v, u32 w)
{
	return v * 100 / w;
}

/* scdr writes slice_us through sched_setattr; that sets se.custom_slice. */
static __always_inline bool has_latency_hint(struct task_struct *p)
{
	return p->se.custom_slice && p->se.slice < tune.slice_ns * 2;
}

/* nice < 0 or a latency hint: scdr (or someone) asked for responsiveness. */
static __always_inline bool is_favoured(struct task_struct *p)
{
	return p->static_prio < NICE_0_PRIO || has_latency_hint(p);
}

static __always_inline bool batch_preemptible(struct task_struct *p, u32 cpu,
					      u64 now)
{
	u64 since = cpu_batch_since[CPU_IDX(cpu)];

	/* Let a batch task keep at least batch_min_run_ns: no thrashing. */
	return since && now - since >= tune.batch_min_run_ns &&
	       bpf_cpumask_test_cpu(cpu, p->cpus_ptr);
}

/*
 * A CPU running a batch task that @p may run on: @prefer if it is one (its
 * cache may still hold @p's data), else the one whose batch task has run
 * longest. Picking the lowest-numbered CPU instead preempted the same build
 * job over and over while the others never were.
 */
static s32 find_batch_cpu(struct task_struct *p, s32 prefer)
{
	u64 now = bpf_ktime_get_ns(), oldest = 0;
	s32 best = -1;
	u32 i;

	if (prefer >= 0 && prefer < MAX_CPUS &&
	    batch_preemptible(p, prefer, now))
		return prefer;

	for (i = 0; i < MAX_CPUS && i < nr_cpus; i++) {
		u64 since = cpu_batch_since[i];

		if (batch_preemptible(p, i, now) && (best < 0 || since < oldest)) {
			best = i;
			oldest = since;
		}
	}
	return best;
}

#endif
