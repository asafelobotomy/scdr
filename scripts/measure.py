#!/usr/bin/env python3
"""Measurements for the scdr audit. Changes nothing on the system itself.

  measure.py cpu [--secs 20]            wake-up delay of a 1 ms sleeper under 2x CPU load
  measure.py io DIR [--secs 20] [--load] 4 KiB direct random-read delay; --load adds a
                                         direct writer in a scope with IOWeight=25
Prints one JSON line.
"""
import argparse, json, mmap, multiprocessing as mp, os, random, subprocess, sys, time


def pct(v, p):
    v = sorted(v)
    return v[min(len(v) - 1, int(len(v) * p / 100))] if v else 0


def burn(stop_at, out):
    n = 0
    while time.monotonic() < stop_at:
        for _ in range(20000):
            n += 1
    out.put(n)


def read(path):
    try:
        return open(path).read().strip()
    except OSError:
        return None


def cpu(secs):
    n = (os.cpu_count() or 1) * 2
    out = mp.Queue()
    stop_at = time.monotonic() + secs + 1
    workers = [mp.Process(target=burn, args=(stop_at, out)) for _ in range(n)]
    for w in workers:
        w.start()
    time.sleep(1)  # let the load settle
    late = []
    end = time.monotonic() + secs - 1
    while time.monotonic() < end:
        t = time.perf_counter_ns()
        time.sleep(0.001)
        late.append((time.perf_counter_ns() - t - 1_000_000) / 1000)
    work = sum(out.get() for _ in workers)
    for w in workers:
        w.join()
    uq = None
    try:
        s = json.load(open("/run/scx_uq/stats"))
        last = (s.get("samples") or [None])[-1]
        uq = {"mode": (last or {}).get("mode"), "last": last}
    except (OSError, ValueError):
        pass
    return {"test": "cpu", "load_procs": n, "wakeups": len(late), "p50_us": round(pct(late, 50)),
            "p95_us": round(pct(late, 95)), "p99_us": round(pct(late, 99)), "max_us": round(max(late)),
            "work_m": round(work / 1e6, 1), "ops": read("/sys/kernel/sched_ext/root/ops"),
            "state": read("/sys/kernel/sched_ext/state"), "uq": uq}


def io(d, secs, load):
    os.makedirs(d, exist_ok=True)
    f = os.path.join(d, "probe.bin")
    size = 1 << 30
    if not os.path.exists(f) or os.path.getsize(f) != size:
        subprocess.run(["dd", "if=/dev/urandom", f"of={f}", "bs=1M", "count=1024", "oflag=direct", "status=none"], check=True)
    writer = None
    lf = os.path.join(d, "load.bin")
    if load:
        cmd = ["systemd-run", "--user", "--scope", "--quiet", "-p", "IOWeight=25", "--",
               "sh", "-c", f"while :; do dd if=/dev/zero of='{lf}' bs=1M count=2048 oflag=direct status=none; done"]
        writer = subprocess.Popen(cmd, start_new_session=True)
        time.sleep(2)
    fd = os.open(f, os.O_RDONLY | os.O_DIRECT)
    buf = mmap.mmap(-1, 4096)
    lat = []
    end = time.monotonic() + secs
    while time.monotonic() < end:
        off = random.randrange(size // 4096) * 4096
        t = time.perf_counter_ns()
        os.preadv(fd, [buf], off)
        lat.append((time.perf_counter_ns() - t) / 1000)
    os.close(fd)
    written = None
    if writer:
        os.killpg(writer.pid, 15)
        writer.wait()
        subprocess.run(["pkill", "-f", lf], check=False)
        try:
            os.remove(lf)
        except OSError:
            pass
    return {"test": "io", "load": load, "reads": len(lat), "reads_per_s": round(len(lat) / secs),
            "p50_us": round(pct(lat, 50)), "p95_us": round(pct(lat, 95)), "p99_us": round(pct(lat, 99)),
            "max_us": round(max(lat)), "qos": read("/sys/fs/cgroup/io.cost.qos")}


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("test", choices=["cpu", "io"])
    ap.add_argument("dir", nargs="?")
    ap.add_argument("--secs", type=int, default=20)
    ap.add_argument("--load", action="store_true")
    a = ap.parse_args()
    if a.test == "io" and not a.dir:
        sys.exit("io needs a directory")
    print(json.dumps(cpu(a.secs) if a.test == "cpu" else io(a.dir, a.secs, a.load)))
