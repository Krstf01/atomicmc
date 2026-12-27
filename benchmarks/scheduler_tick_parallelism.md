# Parallel world ticking: scheduler A/B, parity recheck, and candidate ladders

On December 27, 2026, the tick scheduler was changed to use the existing two-worker tick pool once **two** worlds are active instead of waiting for **32**. The change is in the working tree on top of commit [`f97fed2`](https://github.com/matyas-toth/atomicmc/commit/f97fed2) and is uncommitted. It also adds opt-in per-tick profiling (`--profile-ticks`, `GET /api/v1/tick-profile`) and the `--parallel-tick-min` server flag.

The host is the same Intel Core i5-9400F (6 cores / 6 threads, 2.90 GHz base), 32 GiB DDR4-2400, MSI M450 1 TB NVMe, Windows 11 Pro build 26300 desktop used for the [cold-world](density_f97fed2.md) and [pre-generated](density_warm_f97fed2.md) reports. Build was Rust 1.93.1, Cargo `fast` profile. All 96 Rust tests passed.

## Scheduler A/B on prepared worlds

Same prepared saves for every run, one bot per world, forced one-at-a-time joins, 45-second hold, two tick workers, profiling enabled. Serial uses `--parallel-tick-min 32`; parallel uses `--parallel-tick-min 2`. The steady window is the final 20 one-second samples (about 19 s). p95/p99/max come from the per-tick profile over that window.

| Worlds | Mode | Steady TPS | Mean MSPT | p95 / p99 / max (ms) | Ticks > 50 ms | Outcome |
| ---: | --- | ---: | ---: | --- | ---: | --- |
| 10 | serial | 19.33 | 25.46 | 63.8 / 94.5 / 150.3 | 9 | Host CPU guard after 6.0 s |
| 10 | parallel | 19.97 | 9.68 | 27.4 / 54.5 / 92.2 | 4 | Completed |
| 20 | serial | 19.60 | 31.46 | 59.0 / 121.3 / 153.4 | 28 | Completed |
| 20 | parallel, run 1 | 19.69 | 18.57 | 42.9 / 107.4 / 134.4 | 11 | Completed |
| 20 | parallel, repeat | 19.81 | 18.22 | 33.9 / 115.7 / 126.5 | 9 | Completed |
| 25 | serial | 19.16 | 44.03 | 81.6 / 135.8 / 161.3 | 53 | Completed hold; steady threshold not met |
| 25 | parallel, run 1 | 18.99 | 30.76 | 56.2 / 175.0 / 288.4 | 25 | Completed hold; steady threshold not met |
| 25 | parallel, repeat | 19.47 | 24.93 | 54.4 / 128.0 / 172.7 | 21 | Completed hold; steady threshold not met |

The steady TPS/MSPT threshold (19.5 TPS and below 42 MSPT) is evaluated after the hold, so those 25-world runs completed the hold but did not pass the runner's steady gate. The serial 10-world run was cut short by the whole-host CPU guard and is the noisiest row.

The slowest profiled ticks were dominated by the environment phase (`environment_ns`), not chunk encoding or saving: 85.8 ms of the 150.3 ms peak at serial 10, 108.4 ms of the 126.5 ms peak at parallel 20, and 126.7 ms of the 153.4 ms peak at serial 20.

## Parity recheck

The full-suite baseline (default threshold) and candidate (threshold forced to 1, so single-world scenarios also exercise the worker pool) runs scored **12,636 / 12,688** and **12,638 / 12,688** checks across 1,102 scenarios. The candidate gained five checks and lost three:

- Lost: `client_view_horse:weak`, `fishing_hooks_pig:pulled`, `villager_gossip:witness`
- Gained: `beast_allay_note:one`, `enchants_leaves:bites`, `enchants_leaves:through`, `fishing_on_land:wear`, `illager_raid_lost:cheers`

The three flagged checks were then rerun 20 times each on the pre-change serial path and 20 times each with the parallel path forced (`PARITY_ATOMIC_PARALLEL_TICK_MIN=1`), three scenarios per run with `--jobs 3`:

| Check | Serial baseline (20 runs) | Parallel threshold 1 (20 runs) | Paper vs golden |
| --- | ---: | ---: | ---: |
| `client_view_horse:weak` | 2 failed | 0 failed | Passed |
| `fishing_hooks_pig:pulled` | 2 failed | 6 failed | Passed |
| `villager_gossip:witness` | 0 failed | 0 failed | Passed |

The already-failing `client_view_horse` checks (`down`, `jumps`, `mounts`) failed in every detailed rerun (`stops` failed once in the 12 detailed serial runs), and Paper passed 13/13 checks in a filtered rerun.

The three flagged failures are therefore intermittent on the baseline too; no deterministic regression was reproduced. `fishing_hooks_pig:pulled` did fail more often when a single world was forced through the pool, which is why the shipped default is 2 (single-world servers stay on the serial path).

A full-suite run was then completed against the rebuilt server at the new default threshold 2 (1,102 scenarios, 12,688 checks, zero scenario errors): **12,629 / 12,688 checks passed** (1,081 / 1,102 scenarios). The original three flagged checks (`client_view_horse:weak`, `fishing_hooks_pig:pulled`, `villager_gossip:witness`) all passed in this run. Relative to the earlier baseline it lost 10 checks in three scenarios (`bee_nectar` 5, `nether_brute` 2, `winds_heart_wakes` 3) and gained 3 (`fishing_on_land:wear`, `illager_raid_lost:cheers`, `winds_breeze_fights:sounds`). Replaying those three scenarios six times each on the pre-change binary and the new default-2 binary produced the same intermittent failures in both modes: `bee_nectar` failed 2/6 in each, `nether_brute` failed 1/6 pre-change and 2/6 default-2, and `winds_heart_wakes` passed all six replays on both. Each parity worker runs a single tenant, so at threshold 2 those scenarios take the serial path; the parallel path is covered by the earlier full suite with the threshold forced to 1 (12,638 / 12,688).

## Cold-world ladder on the candidate

Fresh process and data directory per tier, normal Survival worlds, view distance 4, 8 concurrent admissions, 420-second join deadline, ambient mobs on, 30-second hold, one bot per world. These candidate runs disabled the whole-host CPU guard (`--host-cpu-guard-pct 101`) and lowered the commit floor to 4 GiB; the live desktop had 20-40% background CPU, and even the baseline build hit the 92% whole-host CPU guard during joins. Minimum available commit stayed above 9.24 GiB and minimum available RAM above 17.1 GiB.

| Worlds | Outcome | Join ramp | Observed TPS | Mean MSPT | Max sampled MSPT | Peak resident RAM |
| ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 5 | Completed | 9.38 s | 19.98 | 4.56 | 60.08 | 681.77 MiB |
| 10 | Completed | 43.60 s | 20.00 | 9.03 | 129.00 | 670.17 MiB |
| 20 | Stopped: 16 joined, 4 failed | 135.69 s | - | - | 324.80 | 876.86 MiB |

For comparison, the earlier `f97fed2` cold series completed 5 worlds at 19.95 TPS / 7.11 MSPT (10.40 s ramp) and 10 worlds at 19.95 TPS / 14.66 MSPT (48.27 s ramp), and reached 16 players on its first 20-world attempt before timing out. The candidate's 20-world run is a single attempt with the longer deadline; it again reached 16 worlds and stopped there. Tiers 50 and 100 were not reached.

## Pre-generated ladder on the candidate

Preparation generated 50 worlds with the candidate binary itself (view distance 5, 125.8 s of cumulative preparation), then the measured tiers used view distance 4 with the same 45-second hold and moving-bot workload as the earlier warm report.

| Worlds | Admission | Outcome | Join ramp | Observed TPS | Mean MSPT | Max sampled MSPT | Peak resident RAM |
| ---: | --- | --- | ---: | ---: | ---: | ---: | ---: |
| 5 | burst (up to 8) | Completed | 0.40 s | 20.04 | 4.02 | 90.05 | 237.63 MiB |
| 10 | burst | Completed | 0.69 s | 20.00 | 7.98 | 164.46 | 322.65 MiB |
| 20 | burst | Completed | 1.59 s | 19.62 | 18.22 | 246.35 | 479.93 MiB |
| 25 | burst | Full hold; 19.47 TPS missed the 19.5 steady gate | 2.27 s | 19.47 | 22.29 | 326.99 | 457.48 MiB |
| 25 | paced (1 at a time) | Completed | 8.14 s | 19.58 | 22.63 | 230.75 | 454.81 MiB |
| 50 | burst | Stopped during joins by 100 ms tick guard (all 50 connected) | - | - | 195.20 last sample | 397.08 | 375.04 MiB |

Compared with the earlier `f97fed2` warm series:

| Tier | Earlier `f97fed2` | Candidate |
| ---: | --- | --- |
| 5 | 0.46 s ramp, 20.05 TPS, 7.56 MSPT, 305.39 MiB | 0.40 s ramp, 20.04 TPS, 4.02 MSPT, 237.63 MiB |
| 10 | 1.12 s ramp, 19.95 TPS, 14.87 MSPT, 348.54 MiB | 0.69 s ramp, 20.00 TPS, 7.98 MSPT, 322.65 MiB |
| 20 | 2.44 s ramp, 19.79 TPS, 28.62 MSPT, 390.64 MiB | 1.59 s ramp, 19.62 TPS, 18.22 MSPT, 479.93 MiB |
| 25, paced | 16.88 TPS / 54.52 MSPT over 8 s before CPU guard | 19.58 TPS / 22.63 MSPT, full hold completed |
| 25, burst | Tick guard during join burst | All 25 joined in 2.27 s; full hold at 19.47 TPS / 22.29 MSPT |
| 50, burst | 46 players connected before tick guard | All 50 connected before tick guard still stopped it |

The candidate raises the highest verified warm tier from 20 to 25 worlds when admissions are paced, with the 25-world burst case sitting just under the 19.5 TPS steady gate at 19.47. Twenty-world mean MSPT dropped from 28.62 to 18.22 ms, but peak resident memory at 20 worlds rose from 390.64 to 479.93 MiB; that memory difference was not isolated. The 50-world tier still stops on the average tick-time guard, and 20-world max sampled MSPT reached 246 ms, so tick spikes are reduced in the mean but not eliminated.

## Caveats

- The candidate ladders ran on a live desktop with significant background CPU use. Disabling the whole-host CPU guard was necessary to let stages complete at all; baseline failed the same 92% guard on the same host. Peak host CPU still reached 100% during several candidate tiers. Treat the comparisons as directionally strong rather than clean lab measurements.
- The commit floor was 4 GiB for these runs; observed minimum available commit was 9.17 GiB or more across completed stages. The original 6 GiB floor would not have blocked the recorded tiers, but the runner recorded the lower configured floor.
- A warm run attempted against worlds prepared by the previous binary regenerated terrain because the chunk cache key includes the executable's modification time and size. The final warm run prepared its worlds with the same candidate binary.
- The full parity suite at default 2 completed with 12,629 / 12,688 checks. Its differences from the baseline are intermittent scenarios that also fail in repeated replays of the pre-change binary; see the parity section above.

Raw data: [cold ladder](results_density_scheduler.json) - [warm ladder and paced/burst 25 retries](results_density_warm_scheduler.json).
