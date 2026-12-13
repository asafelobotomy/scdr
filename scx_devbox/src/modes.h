/* SPDX-License-Identifier: GPL-2.0 */
/*
 * scdr's modes for scx_devbox. A mode is a set of tunables (devbox.h) the
 * loader writes into the running scheduler, so switching costs nothing:
 * no reload, no trip through the kernel's bypass mode, and every task keeps
 * the burst history and vruntime the scheduler learnt.
 *
 * scdr picks the mode (src/policy/mode.rs) and writes `mode <name>` to the
 * hints file; no line means desktop. Each mode scales the loader's own
 * options (the desktop mode), so tuning by option still means something:
 *
 *   desktop     the options as given.
 *   gaming      shorter slices, game threads (scdr's game role: nice < 0,
 *               a slice hint) and the focused app shielded twice as long
 *               from batch demotion, focused tasks sorted further ahead,
 *               background apps weighted to 30% under contention, batch
 *               preempted sooner and allowed to wait longer, a 7/8 frequency
 *               floor for hinted tasks.
 *   throughput  nobody is at the screen: twice the slices, batch served
 *               twice as often and preempted far less, no focus damping.
 *   powersave   longer slices, fewer preemptions, 10% frequency headroom
 *               instead of 25% and a 1/2 floor: fewer wake-ups and lower
 *               clocks, still the focused app first.
 *   lowlatency  a third of the slice, quickest preemption, more sleep
 *               credit: for audio work, at some cost in throughput.
 */
#ifndef __DEVBOX_MODES_H
#define __DEVBOX_MODES_H

static const char *const mode_names[DEVBOX_NR_MODES] = {
	[MODE_DESKTOP] = "desktop",
	[MODE_GAMING] = "gaming",
	[MODE_THROUGHPUT] = "throughput",
	[MODE_POWERSAVE] = "powersave",
	[MODE_LOWLATENCY] = "lowlatency",
};

/* The mode called @name, or -1. */
static int mode_by_name(const char *name)
{
	for (int i = 0; i < DEVBOX_NR_MODES; i++)
		if (!strcmp(name, mode_names[i]))
			return i;
	return -1;
}

/* @base (the options) adjusted for @mode. */
static struct devbox_tune mode_tune(const struct devbox_tune *base, int mode)
{
	struct devbox_tune t = *base;

	switch (mode) {
	case MODE_GAMING:
		t.slice_ns = base->slice_ns * 2 / 3;
		t.hint_thresh_mult = base->hint_thresh_mult * 2;
		t.focus_thresh_mult = base->focus_thresh_mult * 2;
		t.focus_bonus_ns = base->focus_bonus_ns * 5 / 3;
		t.bg_factor_pct = 30;
		t.batch_min_run_ns = base->batch_min_run_ns / 2;
		t.batch_max_wait_ns = base->batch_max_wait_ns * 5 / 3;
		t.perf_floor_hinted = 896;
		break;
	case MODE_THROUGHPUT:
		t.slice_ns = base->slice_ns * 2;
		t.slice_min_ns = base->slice_min_ns * 2;
		t.batch_slice_ns = base->batch_slice_ns * 2;
		t.batch_max_wait_ns = base->batch_max_wait_ns / 2;
		t.batch_min_run_ns = base->batch_min_run_ns * 4;
		t.focus_bonus_ns = base->focus_bonus_ns / 3;
		t.bg_factor_pct = 100;
		break;
	case MODE_POWERSAVE:
		t.slice_ns = base->slice_ns * 4 / 3;
		t.batch_slice_ns = base->batch_slice_ns * 5 / 3;
		t.batch_min_run_ns = base->batch_min_run_ns * 2;
		t.perf_headroom_pct = 10;
		t.perf_floor_hinted = 512;
		break;
	case MODE_LOWLATENCY:
		t.slice_ns = base->slice_ns / 3;
		t.slice_min_ns = base->slice_min_ns / 2;
		t.batch_slice_ns = base->batch_slice_ns * 2 / 3;
		t.batch_min_run_ns = base->batch_min_run_ns / 4;
		t.lag_ns = base->lag_ns * 3 / 2;
		t.perf_floor_hinted = 896;
		break;
	default:
		mode = MODE_DESKTOP;
		break;
	}
	/* Keep the loader's own invariants whatever the options were. */
	if (t.slice_min_ns > t.slice_ns)
		t.slice_min_ns = t.slice_ns;
	if (!t.batch_min_run_ns)
		t.batch_min_run_ns = 1;
	t.mode = mode;
	return t;
}

#endif
