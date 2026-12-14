// SPDX-License-Identifier: GPL-2.0
/*
 * scx_uQ: uQ's sched_ext scheduler, run by scdr, which switches its mode
 * (modes.h) and tells it which app has the focus (uq.focus.h). Shaped for
 * a desktop doing development work, low-end machines included:
 *   - a compositor and a few Electron/Chromium processes that must stay
 *     responsive while you read and type;
 *   - an agent that fires off many short tool processes (git, rg, sh, node,
 *     test runners) and waits on each of them;
 *   - CPU hogs (rustc, cc1, ld, qemu, rust-analyzer) that take every core;
 *   - not enough RAM, so kswapd and friends also need CPU at bad moments.
 *
 * Policy:
 *   - Two DSQs. INTERACTIVE is ordered by deadline (vruntime + expected
 *     burst), so tasks that run briefly and sleep go first. BATCH holds CPU
 *     hogs and is only served when INTERACTIVE is empty, with a starvation
 *     guard so builds still make progress.
 *   - A task is batch if scdr (or anyone) gave it SCHED_BATCH/SCHED_IDLE,
 *     or if its average run burst between sleeps exceeds batch_thresh_ns.
 *     Tasks with a latency hint or nice < 0 get hint_thresh_mult times the
 *     threshold (scdr's foreground role covers a whole app, hogs included);
 *     kthreads are never demoted.
 *   - scdr's per-profile slice_us (sched_attr custom slice) is honoured as
 *     the task's time slice and marks it latency-sensitive.
 *   - cgroup cpu.weight is honoured: a task is charged vruntime at its nice
 *     weight times its cgroup's flattened weight (uq.cgroup.h).
 *   - An interactive wakeup with no idle CPU preempts the batch task that
 *     has run longest (at least batch_min_run_ns). Idle CPUs: kernel
 *     default pick.
 *   - When a real-time task takes a CPU, its queued tasks go elsewhere.
 */
#include "vmlinux.h"
#include <bpf/bpf_helpers.h>
#include <bpf/bpf_tracing.h>
#include <bpf/bpf_core_read.h>
#include "uq.h"
#include "uq.bpf.h"
#include "uq.cgroup.h"
#include "uq.perf.h"
#include "uq.focus.h"

char _license[] SEC("license") = "GPL";

static bool classify_batch(struct task_struct *p, struct task_ctx *tctx)
{
	u64 thresh = tune.batch_thresh_ns;
	bool batch;

	if (p->policy == SCHED_BATCH || p->policy == SCHED_IDLE)
		return true;
	if (p->flags & PF_KTHREAD)
		return false;
	bool favoured = is_favoured(p);

	/*
	 * An explicit scdr hint gets hint_thresh_mult. The focused app only
	 * gets focus_thresh_mult: agents run their tools (tests, compilers,
	 * VMs) inside the app's own scope, and those hogs must not compete
	 * with its UI as if they were it.
	 */
	if (favoured)
		thresh *= tune.hint_thresh_mult;
	else if (tctx->fclass == FC_FOCUS)
		thresh *= tune.focus_thresh_mult;
	/* Hysteresis: leave batch only once bursts fall well below threshold. */
	if (tctx->batch)
		thresh /= 2;
	batch = tctx->avg_burst > thresh;
	if (batch && favoured)
		stat_inc(DST_HINT_DEMOTED);
	return batch;
}

static u64 task_slice(struct task_struct *p, bool batch)
{
	u64 queued, s;

	if (batch)
		return tune.batch_slice_ns;

	if (has_latency_hint(p))
		return max64(p->se.slice, tune.slice_min_ns / 2);

	/* Shrink the slice as the interactive queue grows. */
	queued = scx_bpf_dsq_nr_queued(INTERACTIVE_DSQ);
	s = tune.slice_ns * nr_cpus / (nr_cpus + queued);
	return max64(s, tune.slice_min_ns);
}

s32 BPF_STRUCT_OPS(uq_select_cpu, struct task_struct *p, s32 prev_cpu,
		   u64 wake_flags)
{
	struct task_ctx *tctx;
	bool is_idle = false;
	s32 cpu;

	/*
	 * scx_bpf_select_cpu_dfl() is deprecated upstream in favour of
	 * scx_bpf_select_cpu_and(); keep the old call for kernels without it.
	 */
	if (bpf_ksym_exists(scx_bpf_select_cpu_and)) {
		cpu = scx_bpf_select_cpu_and(p, prev_cpu, wake_flags, p->cpus_ptr, 0);
		is_idle = cpu >= 0;
		if (!is_idle)
			cpu = prev_cpu;
	} else {
		cpu = scx_bpf_select_cpu_dfl(p, prev_cpu, wake_flags, &is_idle);
	}
	if (is_idle) {
		tctx = lookup_tctx(p);
		bool batch = tctx ? tctx->batch : false;

		if (tctx)
			note_queued(tctx, bpf_ktime_get_ns());
		scx_bpf_dsq_insert(p, SCX_DSQ_LOCAL, task_slice(p, batch), 0);
		stat_inc(DST_DIRECT_IDLE);
	}
	return cpu;
}

void BPF_STRUCT_OPS(uq_enqueue, struct task_struct *p, u64 enq_flags)
{
	struct task_ctx *tctx;
	u64 vruntime, clock, deadline;
	u32 weight;
	bool was_batch;
	s32 cpu;
	u8 fc;

	/*
	 * Per-CPU kthreads (kworkers, ksoftirqd, ...) can only run here and
	 * usually unblock someone else: run them next on their CPU. Not when
	 * uq_rt_switch handed one back: put straight back on the local queue,
	 * it would be handed back on every real-time switch until the kernel
	 * unloads us ("reenqueue limit"). Queued as usual, it waits for its CPU.
	 */
	if ((p->flags & PF_KTHREAD) && p->nr_cpus_allowed == 1 &&
	    !(enq_flags & SCX_ENQ_REENQ)) {
		scx_bpf_dsq_insert(p, SCX_DSQ_LOCAL, tune.slice_ns, enq_flags);
		stat_inc(DST_KTHREAD);
		return;
	}

	tctx = lookup_tctx(p);
	if (!tctx) {
		scx_bpf_dsq_insert(p, SCX_DSQ_GLOBAL, tune.slice_ns, enq_flags);
		return;
	}

	note_queued(tctx, bpf_ktime_get_ns());
	fc = focus_class(p, tctx);
	was_batch = tctx->batch;
	tctx->batch = classify_batch(p, tctx);
	if (has_latency_hint(p))
		stat_inc(DST_HINTED);

	/*
	 * Changing class means changing clocks: start level with the new one.
	 * Otherwise bound the credit a long sleeper brings back, on wakeup
	 * only: a task put back after its slice hasn't slept, and flooring it
	 * against a clock that low-weight tasks race ahead would erase the
	 * lead its weight earned (nice 0 vs 10 got 5:1 instead of ~9:1).
	 */
	clock = tctx->batch ? vtime_now[BATCH_DSQ] : vtime_now[INTERACTIVE_DSQ];
	vruntime = tctx->vruntime;
	if (tctx->batch != was_batch)
		vruntime = clock;
	else if ((enq_flags & SCX_ENQ_WAKEUP) && vtime_before(vruntime, clock - tune.lag_ns))
		vruntime = clock - tune.lag_ns;
	tctx->vruntime = vruntime;

	weight = focus_weight(fc, eff_weight(p, tctx), true);
	if (tctx->cgw != CGW_ONE)
		stat_inc(DST_CGROUP_WEIGHTED);

	/* Expected burst pushes the deadline out: short runners go first. */
	deadline = vruntime + scale_inv(min64(tctx->avg_burst, tune.lag_ns), weight);
	if (!tctx->batch)
		deadline = focus_deadline(fc, deadline);

	if (tctx->batch) {
		if (!scx_bpf_dsq_nr_queued(BATCH_DSQ))
			batch_nonempty_since = bpf_ktime_get_ns();
		scx_bpf_dsq_insert_vtime(p, BATCH_DSQ, task_slice(p, true),
					 deadline, enq_flags);
		stat_inc(DST_BATCH);
	} else {
		scx_bpf_dsq_insert_vtime(p, INTERACTIVE_DSQ,
					 task_slice(p, false), deadline,
					 enq_flags);
		stat_inc(DST_INTERACTIVE);
	}

	/* Get a CPU onto it: an idle one first, else evict a batch task. */
	cpu = scx_bpf_pick_idle_cpu(p->cpus_ptr, 0);
	if (cpu >= 0) {
		scx_bpf_kick_cpu(cpu, SCX_KICK_IDLE);
		stat_inc(DST_IDLE_KICK);
		return;
	}
	if (tune.preempt_batch && !tctx->batch) {
		cpu = find_batch_cpu(p, scx_bpf_task_cpu(p));
		if (cpu >= 0) {
			cpu_batch_since[CPU_IDX(cpu)] = 0;
			scx_bpf_kick_cpu(cpu, SCX_KICK_PREEMPT);
			stat_inc(DST_PREEMPT_KICK);
		}
	}
}

void BPF_STRUCT_OPS(uq_dispatch, s32 cpu, struct task_struct *prev)
{
	u64 now = bpf_ktime_get_ns();
	u32 idx = CPU_IDX(cpu);
	u64 last = max64(cpu_batch_served[idx], batch_nonempty_since);

	/*
	 * Starvation guard, per CPU: each CPU serves the batch queue at least
	 * every batch_max_wait_ns, so N batch tasks wait about
	 * N / nr_cpus * batch_max_wait_ns at worst, well inside the watchdog.
	 */
	if (now - last > tune.batch_max_wait_ns && scx_bpf_dsq_nr_queued(BATCH_DSQ) &&
	    scx_bpf_dsq_move_to_local(BATCH_DSQ)) {
		cpu_batch_served[idx] = now;
		stat_inc(DST_STARVE_RESCUE);
		return;
	}

	if (scx_bpf_dsq_move_to_local(INTERACTIVE_DSQ))
		return;

	if (scx_bpf_dsq_move_to_local(BATCH_DSQ)) {
		cpu_batch_served[idx] = now;
		return;
	}

	/* Nothing else wants this CPU: let prev keep going. */
	if (prev && (prev->scx.flags & SCX_TASK_QUEUED)) {
		struct task_ctx *tctx = lookup_tctx(prev);

		scx_bpf_task_set_slice(prev, task_slice(prev, tctx ? tctx->batch : false));
	}
}

void BPF_STRUCT_OPS(uq_running, struct task_struct *p)
{
	struct task_ctx *tctx = lookup_tctx(p);
	u32 idx = CPU_IDX(scx_bpf_task_cpu(p));

	if (!tctx)
		return;
	tctx->run_at = bpf_ktime_get_ns();
	/*
	 * Wakeups sent straight to an idle CPU skip enqueue, where the class
	 * is otherwise refreshed; tick's frequency floor and the wait stats
	 * read it, so bring it up to date with the hints here (cached per
	 * hints generation: one compare).
	 */
	focus_class(p, tctx);
	note_running(tctx, tctx->run_at);
	perf_running(scx_bpf_task_cpu(p), tctx->run_at);
	if (tctx->batch) {
		if (vtime_before(vtime_now[BATCH_DSQ], tctx->vruntime))
			vtime_now[BATCH_DSQ] = tctx->vruntime;
		cpu_batch_since[idx] = tctx->run_at;
		cpu_batch_served[idx] = tctx->run_at;
	} else {
		if (vtime_before(vtime_now[INTERACTIVE_DSQ], tctx->vruntime))
			vtime_now[INTERACTIVE_DSQ] = tctx->vruntime;
		cpu_batch_since[idx] = 0;
	}
}

void BPF_STRUCT_OPS(uq_stopping, struct task_struct *p, bool runnable)
{
	struct task_ctx *tctx = lookup_tctx(p);
	u64 used;

	cpu_batch_since[CPU_IDX(scx_bpf_task_cpu(p))] = 0;
	perf_stopping(scx_bpf_task_cpu(p), bpf_ktime_get_ns());
	if (!tctx)
		return;

	used = bpf_ktime_get_ns() - tctx->run_at;
	tctx->vruntime += scale_inv(used, focus_weight(tctx->fclass, eff_weight(p, tctx), false));
	tctx->burst = min64(tctx->burst + used,
			    4 * tune.hint_thresh_mult * tune.batch_thresh_ns);

	/* A hog that never sleeps must still be recognised. */
	if (runnable && tctx->burst > tctx->avg_burst)
		tctx->avg_burst = (tctx->avg_burst * 3 + tctx->burst) / 4;
}

void BPF_STRUCT_OPS(uq_quiescent, struct task_struct *p, u64 deq_flags)
{
	struct task_ctx *tctx = lookup_tctx(p);

	if (!tctx)
		return;
	/* Went to sleep: fold this burst into the average. */
	tctx->avg_burst = (tctx->avg_burst * 3 + tctx->burst) / 4;
	tctx->burst = 0;
}

void BPF_STRUCT_OPS(uq_enable, struct task_struct *p)
{
	struct task_ctx *tctx = lookup_tctx(p);

	if (tctx)
		tctx->vruntime = vtime_now[INTERACTIVE_DSQ];
}

s32 BPF_STRUCT_OPS(uq_init_task, struct task_struct *p,
		   struct scx_init_task_args *args)
{
	struct task_ctx *tctx;

	tctx = bpf_task_storage_get(&task_ctxs, p, 0,
				    BPF_LOCAL_STORAGE_GET_F_CREATE);
	if (!tctx)
		return -12; /* -ENOMEM */
	tctx->cgw = args->cgroup ? cgrp_factor(args->cgroup) : CGW_ONE;
	tctx->cgw_gen = cgw_gen;
	return 0;
}

/*
 * Implementing these keeps the scheduler loaded across CPU hotplug (suspend,
 * SMT toggles); without them the kernel unloads it on the first event.
 */
void BPF_STRUCT_OPS(uq_cpu_online, s32 cpu)
{
	cpu_batch_since[CPU_IDX(cpu)] = 0;
}

void BPF_STRUCT_OPS(uq_cpu_offline, s32 cpu)
{
	cpu_batch_since[CPU_IDX(cpu)] = 0;
}

s32 BPF_STRUCT_OPS_SLEEPABLE(uq_init)
{
	s32 ret;

	ret = scx_bpf_create_dsq(INTERACTIVE_DSQ, -1);
	if (ret)
		return ret;
	return scx_bpf_create_dsq(BATCH_DSQ, -1);
}

void BPF_STRUCT_OPS(uq_exit, struct scx_exit_info *ei)
{
	bpf_probe_read_kernel_str(exit_reason, sizeof(exit_reason), ei->reason);
	bpf_probe_read_kernel_str(exit_msg, sizeof(exit_msg), ei->msg);
	exit_code = ei->exit_code;
	exit_kind = ei->kind;
}

void BPF_STRUCT_OPS(uq_tick, struct task_struct *p)
{
	struct task_ctx *tctx = lookup_tctx(p);
	bool hinted = has_latency_hint(p) ||
		      (tctx && tctx->fclass == FC_FOCUS && !tctx->batch);

	perf_tick(scx_bpf_task_cpu(p), hinted, bpf_ktime_get_ns());
}

/*
 * A real-time or deadline task (PipeWire's audio threads through rtkit, the
 * kernel's migration threads) just took this CPU. Tasks already dispatched
 * to its local queue would wait behind it however long it runs; send them
 * back through enqueue so an idle or batch CPU picks them up. Kernels from
 * 6.19 let any program do this; the old way, ops.cpu_release, is deprecated
 * and misses events. Elsewhere the program does nothing, and the loader
 * drops it if this kernel refuses it.
 *
 * The kernel's kfunc is scx_bpf_reenqueue_local___v2. libbpf drops one
 * "___suffix" when it looks a name up, which would land on the old u32
 * scx_bpf_reenqueue_local and fail its type check: hence ___compat (as in
 * the kernel's own tools/sched_ext compat.bpf.h).
 */
void scx_bpf_reenqueue_local___v2___compat(void) __ksym __weak;

#define SCHED_FIFO	1
#define SCHED_RR	2
#define SCHED_DEADLINE	6

SEC("tp_btf/sched_switch")
int BPF_PROG(uq_rt_switch, bool preempt, struct task_struct *prev,
	     struct task_struct *next)
{
	u32 policy = next->policy;

	if (policy != SCHED_FIFO && policy != SCHED_RR && policy != SCHED_DEADLINE)
		return 0;
	if (!bpf_ksym_exists(scx_bpf_reenqueue_local___v2___compat) ||
	    !scx_bpf_dsq_nr_queued(SCX_DSQ_LOCAL))
		return 0;
	scx_bpf_reenqueue_local___v2___compat();
	stat_inc(DST_RT_REENQ);
	return 0;
}

SEC(".struct_ops.link")
struct sched_ext_ops uq_ops = {
	.select_cpu	= (void *)uq_select_cpu,
	.enqueue	= (void *)uq_enqueue,
	.dispatch	= (void *)uq_dispatch,
	.running	= (void *)uq_running,
	.stopping	= (void *)uq_stopping,
	.tick		= (void *)uq_tick,
	.quiescent	= (void *)uq_quiescent,
	.enable		= (void *)uq_enable,
	.init_task	= (void *)uq_init_task,
	.cgroup_init	= (void *)uq_cgroup_init,
	.cgroup_set_weight = (void *)uq_cgroup_set_weight,
	.cgroup_move	= (void *)uq_cgroup_move,
	.cpu_online	= (void *)uq_cpu_online,
	.cpu_offline	= (void *)uq_cpu_offline,
	.init		= (void *)uq_init,
	.exit		= (void *)uq_exit,
	.timeout_ms	= 10000,
	.name		= "uq",
};
