# Pre-generated world density on the i5-9400F

On December 27, 2026, AtomicMC [`f97fed2`](https://github.com/matyas-toth/atomicmc/commit/f97fed2) sustained **20 isolated Survival worlds** with no join failures or disconnects through the full 45-second hold. The next completed admission, at 25 worlds with paced joins, tripped the host CPU guard eight seconds into the sampled full-load window.

The host was the same Intel Core i5-9400F desktop used for the [cold-world run](density_f97fed2.md), with 6 cores and 6 threads, 32 GiB DDR4-2400, an MSI M450 1 TB NVMe SSD, and Windows 11 Pro build 26300. Server and benchmark binaries used Rust 1.93.1 and the optimized Cargo `fast` profile.

## Preparation and load

For each new world, a single bot joined a distinct hostname with a unique seed and waited for the full radius-five view of **121 chunks**. The first 50 worlds took about 124 seconds of cumulative preparation ramp time. The runner shut down the preparation process and reused the saved worlds and generated terrain cache in a fresh measured process. Preparation time is outside the measurement windows.

The measured phase used radius four, **81 initial chunks per client**, one bot per world, and normal Survival simulation with ambient mobs enabled. Each bot sent a small in-chunk movement every 500 ms after receiving its initial view. This workload exercises movement packets and active worlds. Combat, complex farms, cross-chunk exploration, and player-confirmed gameplay outcomes are outside its scope.

The measured server used two I/O workers, two tick workers, four generation workers, Zlib threshold 256, and the same cache and storage limits as the cold benchmark. The first ladder used up to eight concurrent admissions. After its 50-world tick guard, a 25-world attempt also hit the tick guard with eight concurrent admissions. The runner retried 25 with one concurrent admission, using a separate copy of the prepared data and the same guards. The playtest server remained outside the benchmark.

## Completed tiers

| Worlds | Full-view ramp | Observed TPS | Mean sampled MSPT | Peak tick in final window | Server CPU in final window | Peak resident RAM | Terrain cache growth during measurement |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 5 | 0.46 s | 20.05 | 7.56 | 60.91 ms | 0.29 cores | 305.39 MiB | 60 KiB |
| 10 | 1.12 s | 19.95 | 14.87 | 70.80 ms | 1.30 cores | 348.54 MiB | 110 KiB |
| 20 | 2.44 s | 19.79 | 28.62 | 130.71 ms | 1.04 cores | 390.64 MiB | 119 KiB |

Each row uses the final 20 one-second samples with everyone online, spanning about 19 seconds of the 45-second hold. TPS is the change in global tick count divided by elapsed time, so short windows can read slightly above 20. MSPT is a mean of the server’s sampled rolling averages. RAM is the sampled process peak across the entire measured tier. Each row recorded the expected 81 initial chunks per bot. The small cache increases show that some additional terrain was still cached during the measured phase.

## Stopped tiers

| Worlds requested | Concurrent admission limit | Peak players online | Observed result |
| ---: | ---: | ---: | --- |
| 50 | 8 | 46 | Tick guard stopped the run after five consecutive samples at 100 MSPT or above during joins. Host CPU peaked at 73.3%, with at least 14.83 GiB available RAM. |
| 25 | 8 | 25 | Tick guard stopped the run during the join burst. All 25 were present for only two sampled seconds. Terrain cache size was unchanged. |
| 25 | 1 | 25 | All players were online for eight sampled seconds at 16.88 TPS and 54.52 sampled MSPT. The whole-host CPU guard stopped the run after eight consecutive samples at or above 92%. Server CPU averaged 4.76 cores over those eight seconds. Peak resident memory was 418.10 MiB, with at least 14.75 GiB host RAM available. |

Pre-generation made a substantial admission difference at the tested sizes. Ten worlds reached the full initial view in 1.12 seconds, versus 48.27 seconds to reach the original playable-join criterion in the cold run. At the same ten-world count, steady MSPT was similar at 14.87 warm and 14.66 cold. The completed 20-world tier and the 25-world guard provide a useful capacity bracket for this workload on this desktop. The burst failures identify a separate admission problem, and more realistic mixed workloads still need measurement.

## Reproduce

Use the [Windows build instructions](density_f97fed2.md#reproduce) for both binaries, then run each command from the repository root with a new output directory.

```powershell
python benchmarks\density_ladder.py --server target/density-build/fast/atomic-server.exe --client target/density-build/fast/atomic-bench.exe --out parity-tests/out/warm-density --warm --hold 45 --join-deadline 600 --tiers 5 10 20 50
python benchmarks\density_ladder.py --server target/density-build/fast/atomic-server.exe --client target/density-build/fast/atomic-bench.exe --out parity-tests/out/warm-density-paced --warm --prepared-from parity-tests/out/warm-density --hold 45 --join-deadline 600 --join-concurrency 1 --tiers 25
```

[Runner](density_ladder.py) · [Raw telemetry for all attempts](results_density_warm_f97fed2.json)
