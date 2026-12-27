"""Run a cold or pre-generated Windows density benchmark with live host resource guards."""

import argparse
import ctypes
import json
import math
import shutil
import socket
import statistics
import subprocess
import time
import urllib.request
from ctypes import wintypes
from datetime import datetime, timezone
from pathlib import Path

GIB = 1024**3
MIB = 1024**2
KERNEL = ctypes.WinDLL("kernel32", use_last_error=True)
PSAPI = ctypes.WinDLL("psapi", use_last_error=True)


class MemoryStatus(ctypes.Structure):
    _fields_ = [("length", wintypes.DWORD), ("load", wintypes.DWORD)] + [
        (name, ctypes.c_ulonglong)
        for name in ("total_ram", "free_ram", "total_commit", "free_commit", "total_virtual", "free_virtual", "reserved")
    ]


class ProcessMemory(ctypes.Structure):
    _fields_ = [("length", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
        (name, ctypes.c_size_t)
        for name in ("peak_ws", "ws", "peak_pool", "pool", "peak_nonpaged", "nonpaged", "pagefile", "peak_pagefile", "private")
    ]


def checked(result):
    if not result:
        raise ctypes.WinError(ctypes.get_last_error())


def seconds(filetime):
    return ((filetime.dwHighDateTime << 32) + filetime.dwLowDateTime) / 10_000_000


def host_sample():
    memory = MemoryStatus(length=ctypes.sizeof(MemoryStatus))
    checked(KERNEL.GlobalMemoryStatusEx(ctypes.byref(memory)))
    idle, kernel, user = (wintypes.FILETIME() for _ in range(3))
    checked(KERNEL.GetSystemTimes(ctypes.byref(idle), ctypes.byref(kernel), ctypes.byref(user)))
    return memory, seconds(idle), seconds(kernel) + seconds(user)


def process_sample(process):
    handle = wintypes.HANDLE(int(process._handle))
    memory = ProcessMemory(length=ctypes.sizeof(ProcessMemory))
    checked(PSAPI.GetProcessMemoryInfo(handle, ctypes.byref(memory), memory.length))
    created, exited, kernel, user = (wintypes.FILETIME() for _ in range(4))
    checked(KERNEL.GetProcessTimes(handle, *(ctypes.byref(t) for t in (created, exited, kernel, user))))
    return memory, seconds(kernel) + seconds(user)


def metrics(port):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/metrics", timeout=2) as response:
        return json.load(response)


def tick_profile(port, stage, samples, tier, outcome):
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/v1/tick-profile", timeout=10) as response:
        rows = json.load(response)["samples"]
    (stage / "tick-profile.json").write_text(json.dumps(rows, separators=(",", ":")) + "\n", encoding="utf-8")
    if not rows:
        raise ValueError(f"No active ticks recorded for {stage}")
    full = [s for s in samples if s.get("players") == tier and s.get("worlds") == tier][-20:]
    windows = {"all": rows}
    if len(full) > 1:
        windows["full_load"] = [row for row in rows if full[0]["tick"] <= row["tick"] < full[-1]["tick"]]
    if outcome is not None:
        ready_tick = next((s["tick"] for s in samples if "tick" in s and s["s"] >= outcome["ramp_up_sec"]), None)
        if ready_tick is not None:
            windows["admission"] = [row for row in rows if row["tick"] < ready_tick]
    return {name: summarize_ticks(window) for name, window in windows.items() if window}


def summarize_ticks(rows):
    durations = sorted(row["wall_ns"] for row in rows)
    peak = max(rows, key=lambda row: row["wall_ns"])
    return {
        "ticks": len(rows),
        "parallel_ticks": sum(row["parallel"] for row in rows),
        "p50_ms": round(durations[math.ceil(0.50 * len(rows)) - 1] / 1e6, 3),
        "p95_ms": round(durations[math.ceil(0.95 * len(rows)) - 1] / 1e6, 3),
        "p99_ms": round(durations[math.ceil(0.99 * len(rows)) - 1] / 1e6, 3),
        "max_ms": round(durations[-1] / 1e6, 3),
        "over_50ms": sum(ns > 50_000_000 for ns in durations),
        "peak_tick": peak,
    }


def hibernate_run(port):
    base = f"http://127.0.0.1:{port}/api/v1/fleet"
    for action, body in (("flush", b"{}"), ("hibernate-all", b'{"force":true}')):
        request = urllib.request.Request(f"{base}/{action}", data=body, headers={"Content-Type": "application/json"})
        with urllib.request.urlopen(request, timeout=5) as response:
            if not json.load(response)["ok"]:
                raise OSError(f"{action} failed")


def summarize(samples, tier):
    full = [s for s in samples if s.get("players") == tier and s.get("worlds") == tier]
    steady = full[-20:]
    elapsed = steady[-1]["s"] - steady[0]["s"] if len(steady) > 1 else 0
    valid = [s for s in samples if "ws_mib" in s]
    return {
        "all_online_samples": len(full),
        "steady_elapsed_s": round(elapsed, 2),
        "steady_tick_rate": round((steady[-1]["tick"] - steady[0]["tick"]) / elapsed, 2) if elapsed else None,
        "steady_mean_sampled_mspt": round(statistics.mean(s["avg_mspt"] for s in steady), 2) if steady else None,
        "max_observed_mspt": max((s["max_mspt"] for s in valid), default=None),
        "peak_players": max((s["players"] for s in valid), default=0),
        "peak_worlds": max((s["worlds"] for s in valid), default=0),
        "peak_server_ws_mib": max((s["ws_mib"] for s in valid), default=None),
        "peak_server_private_mib": max((s["private_mib"] for s in valid), default=None),
        "steady_server_cpu_cores": round((steady[-1]["cpu_s"] - steady[0]["cpu_s"]) / elapsed, 3) if elapsed else None,
        "min_available_ram_gib": min(s["available_ram_gib"] for s in samples),
        "min_free_disk_gib": min(s["free_disk_gib"] for s in samples),
        "peak_sampled_host_cpu_pct": max((s.get("host_cpu_pct", 0) for s in samples), default=0),
    }


def data_bytes(path):
    return sum(p.stat().st_size for p in path.rglob("*") if p.is_file())


def run_tier(args, root, tier, prepared=0, preparing=False):
    stage = root / (f"prepare-{tier}" if preparing else str(tier))
    stage.mkdir()
    data = (root if args.warm else stage) / "worlds"
    terrain_before = data_bytes(data / "chunks")
    views = 5 if preparing else 4
    requested = tier - prepared if preparing else tier
    server_args = [
        str(args.server), "--bind", f"127.0.0.1:{args.port}", "--metrics-bind", f"127.0.0.1:{args.port+1}",
        "--data-dir", str(data), "--level-type", "normal", "--gamemode", "0", "--view-distance", str(views),
        "--compression", "256", "--io-threads", "2", "--tick-threads", str(args.tick_threads), "--chunk-threads", "2" if preparing else "4",
        "--hibernate-ticks", "200", "--chunk-cache", "8192", "--chunk-disk-mb", "1024", "--wire-cache", "4096",
    ]
    if args.parallel_tick_min is not None:
        server_args.extend(["--parallel-tick-min", str(args.parallel_tick_min)])
    if args.profile_ticks and not preparing:
        server_args.append("--profile-ticks")
    bot_args = [
        str(args.client), "density", "--addr", f"127.0.0.1:{args.port}", "--tenants", str(requested),
        "--players-per-tenant", "1", "--view-distance", str(views), "--hold-secs", str(args.hold),
        "--join-concurrency", "1" if preparing else str(args.join_concurrency), "--join-deadline-secs", str(args.join_deadline), "--prefix", "ladder-",
    ]
    if preparing:
        bot_args.extend(["--prepare-view", "--first-tenant", str(prepared)])
    elif args.warm:
        bot_args.append("--warm-play")
    samples, outcome, stop, profile = [], None, None, None
    with (stage / "server.log").open("w") as server_log, (stage / "client.json").open("w") as bot_log, (stage / "client.log").open("w") as bot_errors:
        server = subprocess.Popen(server_args, stdin=subprocess.PIPE, stdout=server_log, stderr=subprocess.STDOUT)
        client = None
        try:
            for _ in range(40):
                try:
                    metrics(args.port + 1)
                    break
                except OSError:
                    if server.poll() is not None:
                        raise RuntimeError(f"server exited during startup, see {stage / 'server.log'}")
                    time.sleep(0.25)
            else:
                raise RuntimeError("metrics endpoint did not start")
            client = subprocess.Popen(bot_args, stdout=bot_log, stderr=bot_errors)
            start = time.monotonic()
            last_idle = last_total = None
            cpu_busy = telemetry_misses = stalled = 0
            while client.poll() is None:
                now = time.monotonic()
                memory, idle, total = host_sample()
                free_disk = shutil.disk_usage(stage).free
                s = {"s": round(now - start, 3), "available_ram_gib": round(memory.free_ram / GIB, 3),
                     "available_commit_gib": round(memory.free_commit / GIB, 3), "free_disk_gib": round(free_disk / GIB, 3)}
                if last_total is not None and total > last_total:
                    s["host_cpu_pct"] = round(100 * (1 - (idle - last_idle) / (total - last_total)), 1)
                last_idle, last_total = idle, total
                samples.append(s)
                if memory.free_ram < 6 * GIB or memory.free_commit < args.min_free_commit_gib * GIB or free_disk < 10 * GIB:
                    stop = "Host RAM, commit, or disk guard"
                    break
                cpu_busy = cpu_busy + 1 if s.get("host_cpu_pct", 0) >= args.host_cpu_guard_pct else 0
                if cpu_busy >= args.host_cpu_guard_samples:
                    stop = f"Host CPU at or above {args.host_cpu_guard_pct:g}% for {args.host_cpu_guard_samples} consecutive samples"
                    break
                if now - start > args.hold + args.join_deadline + 10:
                    stop = "Tier exceeded its join, hold, and shutdown time budget"
                    break
                if server.poll() is not None:
                    stop = "Server exited during the tier"
                    break
                try:
                    proc_memory, cpu_time = process_sample(server)
                    m = metrics(args.port + 1)
                except OSError:
                    telemetry_misses += 1
                    if telemetry_misses >= 4:
                        stop = "Server telemetry was unavailable for four samples"
                        break
                else:
                    telemetry_misses = 0
                    s.update(ws_mib=round(proc_memory.ws / MIB, 2), private_mib=round(proc_memory.private / MIB, 2),
                             cpu_s=cpu_time, worlds=m["active_tenants"], players=m["online_players"],
                             tick=m["global_tick"], avg_mspt=m["avg_mspt"], max_mspt=m["max_mspt"])
                    stalled = stalled + 1 if m["avg_mspt"] >= 100 else 0
                    if stalled >= 5:
                        stop = "Average tick time exceeded 100 ms for five samples"
                        break
                time.sleep(max(0, 1 - (time.monotonic() - now)))
            if client.poll() is not None and client.returncode == 0:
                outcome = json.loads((stage / "client.json").read_text())
            elif stop is None:
                stop = "Benchmark client failed"
            if args.profile_ticks and not preparing and server.poll() is None:
                # Exclude collection and JSON serialization from the measured workload.
                if client.poll() is None:
                    client.terminate()
                    client.wait(timeout=10)
                profile = tick_profile(args.port + 1, stage, samples, tier, outcome)
        finally:
            if client is not None and client.poll() is None:
                client.terminate()
                client.wait(timeout=10)
            if server.poll() is None:
                try:
                    hibernate_run(args.port + 1)
                    server.stdin.write(b"stop\n")
                    server.stdin.flush()
                    server.wait(timeout=30)
                except (OSError, subprocess.TimeoutExpired):
                    server.terminate()
                    server.wait(timeout=10)
    result = summarize(samples, tier)
    if stop is None:
        if outcome["join_timed_out"] or outcome["players_joined_ok"] != requested or outcome["players_failed"]:
            stop = "At least one requested bot did not finish its join and preparation"
        elif not preparing and (outcome["players_disconnected_during_hold"] or result["steady_elapsed_s"] < 15):
            stop = "Did not sustain all requested players and worlds for 15 sampled seconds"
        elif not preparing and (result["steady_tick_rate"] < 19.5 or result["steady_mean_sampled_mspt"] >= 42):
            stop = "Sustained tick rate or tick budget guard"
    terrain_after = data_bytes(data / "chunks")
    result.update(tier=tier, stop=stop, client=outcome, samples=samples,
                  stopped_server_exit_code=server.returncode,
                  terrain_cache_before_bytes=terrain_before, terrain_cache_after_bytes=terrain_after,
                  data_mib_after_stop=round(data_bytes(data) / MIB, 2))
    if profile is not None:
        result["tick_profile"] = profile
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--server", required=True, type=Path)
    parser.add_argument("--client", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--port", type=int, default=35300)
    parser.add_argument("--hold", type=int, default=30)
    parser.add_argument("--join-deadline", type=int, default=420)
    parser.add_argument("--join-concurrency", type=int, default=8, help="Maximum simultaneous joins during measurement")
    parser.add_argument("--min-free-commit-gib", type=float, default=6.0, help="Minimum free Windows commit headroom in GiB (default 6)")
    parser.add_argument("--host-cpu-guard-pct", type=float, default=92.0, help="Whole-host CPU percent that trips the CPU guard (default 92; above 100 disables it)")
    parser.add_argument("--host-cpu-guard-samples", type=int, default=8, help="Consecutive guard samples above the CPU threshold before stopping (default 8)")
    parser.add_argument("--warm", action="store_true", help="Pre-generate each new world before its tier")
    parser.add_argument("--prepared-from", type=Path, help="Copy prepared worlds from a completed warm run")
    parser.add_argument("--prepare-only", action="store_true", help="Exit after preparing the requested warm worlds")
    parser.add_argument("--profile-ticks", action="store_true", help="Capture per-tick timings from a profiling build")
    parser.add_argument("--parallel-tick-min", type=int, help="Override the server's threshold for parallel world ticks")
    parser.add_argument("--tick-threads", type=int, default=2)
    parser.add_argument("--tiers", nargs="+", type=int, default=[5, 10, 20, 50, 100, 150, 200, 300, 450, 650, 900])
    args = parser.parse_args()
    if args.tiers != sorted(set(args.tiers)) or args.tiers[0] < 1 or args.hold < 20 or min(args.join_deadline, args.join_concurrency) < 1:
        parser.error("use increasing positive tiers, a hold of at least 20 seconds, and a positive join deadline and concurrency")
    if (args.prepared_from or args.prepare_only) and not args.warm:
        parser.error("--prepared-from and --prepare-only require --warm")
    if args.tick_threads < 1 or args.parallel_tick_min is not None and args.parallel_tick_min < 1:
        parser.error("tick threads and the parallel threshold must be positive")
    if args.min_free_commit_gib < 1:
        parser.error("min-free-commit-gib must be at least 1")
    if args.host_cpu_guard_pct <= 0 or args.host_cpu_guard_samples < 1:
        parser.error("host CPU guard threshold and sample count must be positive")
    args.server, args.client, args.out = (p.resolve() for p in (args.server, args.client, args.out))
    for port in (args.port, args.port + 1):
        with socket.socket() as test:
            if test.connect_ex(("127.0.0.1", port)) == 0:
                parser.error(f"port {port} is already in use")
    prepared = 0
    prepared_source = None
    if args.prepared_from:
        prepared_source = args.prepared_from.resolve()
        if args.out == prepared_source or prepared_source in args.out.parents:
            parser.error("use an output directory outside the source run")
        previous = json.loads((prepared_source / "results.json").read_text())
        prepared = max((p["tier"] for p in previous.get("preparation", []) if p["stop"] is None), default=0)
        if not previous.get("warm") or not prepared or not (prepared_source / "worlds/chunks").is_dir():
            parser.error("--prepared-from must point to a run with successfully prepared terrain")
    args.out.mkdir(parents=True)
    if prepared_source:
        source_worlds = prepared_source / "worlds"
        if shutil.disk_usage(args.out).free - data_bytes(source_worlds) < 10 * GIB:
            parser.error("copying the prepared worlds would exceed the disk guard")
        shutil.copytree(source_worlds, args.out / "worlds")
    report = {"started_utc": datetime.now(timezone.utc).isoformat(), "hold_s": args.hold, "warm": args.warm,
              "join_deadline_s": args.join_deadline, "join_concurrency": args.join_concurrency,
              "tick_threads": args.tick_threads, "parallel_tick_min": args.parallel_tick_min,
              "min_free_commit_gib": args.min_free_commit_gib,
              "host_cpu_guard_pct": args.host_cpu_guard_pct,
              "host_cpu_guard_samples": args.host_cpu_guard_samples,
              "worlds_prepared_at_start": prepared, "preparation": [], "tiers": []}
    for tier in args.tiers:
        if args.warm and tier > prepared:
            print(f"Preparing {tier - prepared} additional worlds for the {tier}-world tier", flush=True)
            prep = run_tier(args, args.out, tier, prepared=prepared, preparing=True)
            report["preparation"].append(prep)
            (args.out / "results.json").write_text(json.dumps(report, indent=2) + "\n")
            print(json.dumps({k: v for k, v in prep.items() if k != "samples"}), flush=True)
            if prep["stop"]:
                break
            prepared = tier
        if args.prepare_only:
            continue
        print(f"Running {tier} worlds", flush=True)
        result = run_tier(args, args.out, tier)
        report["tiers"].append(result)
        (args.out / "results.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({k: v for k, v in result.items() if k != "samples"}), flush=True)
        if result["stop"]:
            break


if __name__ == "__main__":
    main()
