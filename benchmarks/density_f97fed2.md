# Cold-world density on the i5-9400F

On December 27, 2026, AtomicMC sustained **10 isolated normal Survival worlds with 10 connected bots at 19.95 observed TPS and 14.66 mean sampled MSPT**. The first 20-world run reached 16 concurrent connections before timing out. The 20-world retry hit the CPU guard during startup. The ladder stopped there.

## Host and build

| Item | Configuration |
| --- | --- |
| Server code | [AtomicMC `f97fed2`](https://github.com/matyas-toth/atomicmc/commit/f97fed2), Minecraft Java 1.21.8, protocol 772 |
| Compiler | Rust 1.93.1, Windows MSVC, Cargo `fast` profile with optimization level 2, incremental build, 16 codegen units, and LTO disabled |
| CPU | Intel Core i5-9400F, 2.90 GHz base, 6 physical cores and 6 logical processors |
| Memory | 32 GiB installed, two 16 GiB DDR4 DIMMs at 2400 MT/s |
| Disk | MSI M450 1 TB NVMe, NTFS volume |
| OS | Windows 11 Pro, build 26300 |
| Other load | The local playtest server remained running on port 25566 and was outside the benchmark. This was a live desktop. |

## Workload

Each tier used a new server process and a fresh data directory on loopback ports 35300 and 35301. Worlds used different seeds and normal Survival generation with ambient mobs enabled. Server and bot view distance were both four chunks. Server settings included two I/O workers, two tick workers, four generation workers, Zlib compression threshold 256, 8,192 in-memory chunk cache entries, 4,096 wire cache entries, a 1,024 MiB chunk cache disk budget, and hibernation after 200 idle ticks.

The density client opened up to eight connections at once, with one protocol bot per hostname. After joining, each bot attempted movement every 500 ms and sent a few interaction and chat packets. The client counted attempted actions. Successful block changes and player-visible behavior were outside the measurements. The target hold was 30 seconds after the join phase. The first series used the client’s original 60-second join deadline. The retry allowed 420 seconds and cancelled pending joins cleanly on shutdown.

## Results

| Requested | Peak worlds awake | Peak players online | Playable joins completed | Total join ramp | Mean playable join | Attempted actions | Result |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 5 | 5 | 5 | 5 of 5 | 10.40 s | 8.51 s | 337 | Completed |
| 10 | 10 | 10 | 10 of 10 | 48.27 s | 22.33 s | 1,130 | Completed |
| 20 | 20 | 16 | — | — | — | — | Hit the original join deadline and stopped at the outer 100-second timeout |
| 20, retry | 12 | 6 | — | — | — | — | CPU guard stopped the tier at 28.03 s |

Only the completed tiers produced final client statistics. The observed player counts come from live server telemetry. The first 20-world run had late arrivals after the original join deadline. A stalled loopback connection verified that the updated client cancels pending and late joins on shutdown.

| Requested | Observed full-load TPS | Mean sampled full-load MSPT | Largest tick sampled anywhere | Peak resident / private RAM | Server CPU at full load | Data on disk after stop |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 19.95 | 7.11 ms | 66.77 ms | 686.80 / 692.18 MiB | 1.13 cores | 3.51 MiB |
| 10 | 19.95 | 14.66 ms | 101.38 ms | 701.64 / 713.34 MiB | 1.96 cores | 6.76 MiB |
| 20 | — | — | 151.47 ms | 1,074.09 / 1,106.54 MiB | — | 12.54 MiB |
| 20, retry | — | — | 115.75 ms | 615.83 / 630.64 MiB | — | 3.67 MiB |

Full-load figures use the last 20 one-second samples with all requested worlds active and all players online. Those samples span 19 seconds in each completed tier. Observed TPS uses the change in global tick count divided by elapsed wall time. MSPT is the mean of the server’s sampled rolling averages. The spike column uses the highest sampled server-reported maximum and includes startup. CPU is process CPU time per wall-clock second, in units of one logical core. Resident and private RAM are sampled process peaks across the whole run. Disk is the sum of file sizes in the benchmark data directory, including generated chunk caches.

The retry stopped after eight whole-host CPU samples between **94.3% and 100%**. It still had at least **14.59 GiB of available RAM, 8.63 GiB of available commit, and 21.30 GiB of free disk**. The host-level CPU measurement includes processes outside AtomicMC. The first 20-world attempt reached 25.14 ms in its highest mean MSPT sample during the join phase, and individual ticks exceeded the 50 ms budget. The run points to cold admission and terrain generation as the first area to profile. Steady-state capacity above ten worlds, comparisons with Java servers, and long-run behavior remain unmeasured.

## Reproduce

From the repository root in PowerShell, with Python and the Visual Studio C++ Build Tools available:

```powershell
.\tools\dev\cargo_vc.cmd build --locked --profile fast -p atomic-server -p atomic-bench --target-dir target/density-build
python benchmarks\density_ladder.py --server target/density-build/fast/atomic-server.exe --client target/density-build/fast/atomic-bench.exe --out parity-tests/out/density-local --tiers 5 10 20 50 100
```

The output directory must be new. The runner stops escalating on failed joins, 6 GiB of remaining RAM or commit headroom, 10 GiB of remaining free disk, sustained CPU saturation, or tick-budget degradation. The source and raw samples preserve exact guard thresholds and elapsed times. [Runner](density_ladder.py) · [Raw samples](results_density_f97fed2.json)
