//! What the server uses of its machine: processor, memory and network.
//!
//! Everything here counts up from the start, so whoever wants a rate compares two readings.

use atomic_plugin_api::Usage;
use parking_lot::Mutex;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Bytes of the connections of players, as they go over the wire.
static RECEIVED: AtomicU64 = AtomicU64::new(0);
static SENT: AtomicU64 = AtomicU64::new(0);

static BEGIN: LazyLock<Instant> = LazyLock::new(Instant::now);
static LATEST: Mutex<Option<Usage>> = Mutex::new(None);

/// Every Instance may ask in the same tick, and gets the same answer then.
const FRESH: Duration = Duration::from_millis(40);

pub fn received(bytes: usize) {
    RECEIVED.fetch_add(bytes as u64, Ordering::Relaxed);
}

pub fn sent(bytes: usize) {
    SENT.fetch_add(bytes as u64, Ordering::Relaxed);
}

/// Nothing on systems we cannot measure.
pub fn now() -> Option<Usage> {
    let mut latest = LATEST.lock();
    let at = BEGIN.elapsed().as_secs_f64() * 1000.0;
    if latest.is_none_or(|l| at - l.at >= FRESH.as_secs_f64() * 1000.0) {
        let measured = system::measure()?;
        *latest = Some(Usage {
            at,
            received: RECEIVED.load(Ordering::Relaxed),
            sent: SENT.load(Ordering::Relaxed),
            cores: measured.cores.min(f64::from(measured.machine_cores)),
            memory_limit: measured.memory_limit.min(measured.machine_memory_total),
            ..measured
        });
    }
    *latest
}

#[cfg(target_os = "linux")]
mod system {
    use atomic_plugin_api::Usage;
    use std::path::Path;

    /// `/proc` counts processor time in hundredths of a second on every architecture we run on.
    const TICK_MS: f64 = 10.0;

    pub fn measure() -> Option<Usage> {
        let read = |path: &str| std::fs::read_to_string(path).ok();
        let (machine_cpu, machine_cores) = machine(&read("/proc/stat")?)?;
        let memory = read("/proc/meminfo")?;
        let total = kilobytes(&memory, "MemTotal:")?;
        let status = read("/proc/self/status")?;
        let limits = Limits::of(Path::new("/sys/fs/cgroup"), &read("/proc/self/cgroup").unwrap_or_default());
        let allowed = status.lines().find_map(|l| l.strip_prefix("Cpus_allowed_list:")).and_then(listed);
        let allowed = f64::from(allowed.unwrap_or(machine_cores));
        Some(Usage {
            cpu: process(&read("/proc/self/stat")?)?,
            cores: limits.cores.map_or(allowed, |c| c.min(allowed)),
            memory: kilobytes(&status, "VmRSS:")?,
            memory_limit: limits.memory.unwrap_or(total),
            machine_cpu,
            machine_cores,
            machine_memory: total.saturating_sub(kilobytes(&memory, "MemAvailable:")?),
            machine_memory_total: total,
            ..Usage::default()
        })
    }

    /// Busy time of all cores, and how many there are.
    fn machine(stat: &str) -> Option<(f64, u32)> {
        let mut lines = stat.lines();
        let all: Vec<u64> =
            lines.next()?.strip_prefix("cpu ")?.split_whitespace().map_while(|n| n.parse().ok()).collect();
        // user nice system idle iowait irq softirq steal; guests are part of user already.
        let busy: u64 = all.iter().take(8).enumerate().filter(|(i, _)| !matches!(i, 3 | 4)).map(|(_, n)| n).sum();
        let cores = lines.take_while(|l| l.starts_with("cpu")).count() as u32;
        (all.len() >= 4 && cores > 0).then_some((busy as f64 * TICK_MS, cores))
    }

    fn process(stat: &str) -> Option<f64> {
        // The name in brackets can have spaces and brackets of its own.
        let mut fields = stat.rsplit_once(')')?.1.split_whitespace().skip(11);
        let mut next = || fields.next()?.parse::<u64>().ok();
        Some((next()? + next()?) as f64 * TICK_MS)
    }

    fn kilobytes(text: &str, name: &str) -> Option<u64> {
        let line = text.lines().find_map(|l| l.strip_prefix(name))?;
        Some(line.split_whitespace().next()?.parse::<u64>().ok()? * 1024)
    }

    /// How many are in a list such as `0-3,8`.
    fn listed(list: &str) -> Option<u32> {
        list.trim().split(',').try_fold(0, |sum, part| {
            let (from, to) = part.split_once('-').unwrap_or((part, part));
            let (from, to) = (from.parse::<u32>().ok()?, to.parse::<u32>().ok()?);
            Some(sum + (to.checked_sub(from)? + 1))
        })
    }

    /// What a container or a service may use, from version 1 or 2 of cgroups.
    #[derive(Debug, Default, PartialEq)]
    struct Limits {
        cores: Option<f64>,
        memory: Option<u64>,
    }

    impl Limits {
        fn of(root: &Path, groups: &str) -> Self {
            let mut limits = Self::default();
            for line in groups.lines() {
                let mut parts = line.splitn(3, ':').skip(1);
                let (Some(controllers), Some(path)) = (parts.next(), parts.next()) else { continue };
                let has = |name| controllers.split(',').any(|c| c == name);
                // Limits of the groups around ours count, too. Inside of a container, the path can be that of the host,
                // and only the top is there.
                for group in Path::new(path.trim_start_matches('/')).ancestors() {
                    let read = |hierarchy: &str, file: &str| {
                        std::fs::read_to_string(root.join(hierarchy).join(group).join(file)).ok()
                    };
                    if controllers.is_empty() {
                        if let Some(max) = read("", "cpu.max") {
                            let mut max = max.split_whitespace().map(|n| n.parse::<f64>().ok());
                            limits.cores(max.next().flatten(), max.next().flatten());
                        }
                        limits.memory(read("", "memory.max"));
                    }
                    if has("cpu") {
                        let number = |file| read("cpu", file)?.trim().parse::<f64>().ok();
                        limits.cores(number("cpu.cfs_quota_us"), number("cpu.cfs_period_us"));
                    }
                    if has("memory") {
                        limits.memory(read("memory", "memory.limit_in_bytes"));
                    }
                }
            }
            limits
        }

        fn cores(&mut self, quota: Option<f64>, period: Option<f64>) {
            if let (Some(quota), Some(period)) = (quota, period)
                && quota > 0.0
                && period > 0.0
            {
                let cores = quota / period;
                self.cores = Some(self.cores.map_or(cores, |c| c.min(cores)));
            }
        }

        fn memory(&mut self, max: Option<String>) {
            // "max" is no limit in version 2, and an enormous number in version 1.
            if let Some(max) = max.and_then(|m| m.trim().parse::<u64>().ok()) {
                self.memory = Some(self.memory.map_or(max, |m| m.min(max)));
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn proc_files_are_understood() {
            let stat = "cpu  100 10 50 1000 200 5 5 30 40 0\ncpu0 1 1 1 1\ncpu1 1 1 1 1\nintr 5\n";
            assert_eq!(machine(stat), Some((2000.0, 2)));
            let own = "42 (a (b) c) S 1 2 3 4 5 6 7 8 9 10 70 30 0 0 20 0 9";
            assert_eq!(process(own), Some(1000.0));
            assert_eq!(kilobytes("MemTotal:  16 kB\nMemFree: 8 kB\n", "MemFree:"), Some(8192));
            assert_eq!(listed("\t0-3,8,10-11\n"), Some(7));
        }

        #[test]
        fn the_tightest_limit_around_the_server_counts() {
            let root = std::env::temp_dir().join(format!("atomic-usage-{}", uuid::Uuid::new_v4()));
            let write = |path: &str, text: &str| {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            };
            assert_eq!(Limits::of(&root, "0::/\n"), Limits::default());

            write("a/cpu.max", "150000 100000\n");
            write("a/memory.max", "max\n");
            write("a/b/cpu.max", "max 100000\n");
            write("a/b/memory.max", "4096\n");
            assert_eq!(Limits::of(&root, "0::/a/b\n"), Limits { cores: Some(1.5), memory: Some(4096) });
            assert_eq!(Limits::of(&root, "0::/a\n"), Limits { cores: Some(1.5), memory: None });

            write("cpu/cpu.cfs_quota_us", "50000\n");
            write("cpu/cpu.cfs_period_us", "100000\n");
            write("memory/memory.limit_in_bytes", "8192\n");
            let old = "4:memory:/docker/123\n3:cpu,cpuacct:/docker/123\n1:name=systemd:/docker/123\n";
            assert_eq!(Limits::of(&root, old), Limits { cores: Some(0.5), memory: Some(8192) });
            write("cpu/cpu.cfs_quota_us", "-1\n");
            assert_eq!(Limits::of(&root, old).cores, None);
            std::fs::remove_dir_all(&root).unwrap();
        }
    }
}

#[cfg(windows)]
mod system {
    use atomic_plugin_api::Usage;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::JobObjects::*;
    use windows_sys::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows_sys::Win32::System::Threading::{
        ALL_PROCESSOR_GROUPS, GetActiveProcessorCount, GetCurrentProcess, GetProcessAffinityMask, GetProcessTimes,
        GetSystemTimes,
    };

    fn ms(time: FILETIME) -> f64 {
        ((u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)) as f64 / 10_000.0
    }

    pub fn measure() -> Option<Usage> {
        const NEVER: FILETIME = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut ended, mut kernel, mut user) = (NEVER, NEVER, NEVER, NEVER);
        let (mut idle, mut all_kernel, mut all_user) = (NEVER, NEVER, NEVER);
        let (mut own, mut whole) = (0usize, 0usize);
        // SAFETY: these are plain numbers, for which zeros are valid.
        let (mut memory, mut machine): (PROCESS_MEMORY_COUNTERS, MEMORYSTATUSEX) = unsafe { std::mem::zeroed() };
        memory.cb = size_of_val(&memory) as u32;
        machine.dwLength = size_of_val(&machine) as u32;
        // SAFETY: every pointer is to a variable above that lives through the call, and the sizes are those of them.
        let (machine_cores, pinned) = unsafe {
            let me = GetCurrentProcess();
            if GetProcessTimes(me, &mut created, &mut ended, &mut kernel, &mut user) == 0
                || GetSystemTimes(&mut idle, &mut all_kernel, &mut all_user) == 0
                || K32GetProcessMemoryInfo(me, &mut memory, memory.cb) == 0
                || GlobalMemoryStatusEx(&mut machine) == 0
            {
                return None;
            }
            // Masks only cover up to 64 cores. If they are equal, nobody has pinned the server.
            let known = GetProcessAffinityMask(me, &mut own, &mut whole) != 0;
            (GetActiveProcessorCount(ALL_PROCESSOR_GROUPS).max(1), known && own != 0 && own != whole)
        };
        let mut usage = Usage {
            cpu: ms(kernel) + ms(user),
            cores: f64::from(if pinned { own.count_ones() } else { machine_cores }),
            memory: memory.WorkingSetSize as u64,
            memory_limit: machine.ullTotalPhys,
            // The time of the kernel has the idle time in it.
            machine_cpu: ms(all_kernel) + ms(all_user) - ms(idle),
            machine_cores,
            machine_memory: machine.ullTotalPhys.saturating_sub(machine.ullAvailPhys),
            machine_memory_total: machine.ullTotalPhys,
            ..Usage::default()
        };
        job(&mut usage);
        Some(usage)
    }

    /// Limits of the job the server runs in, as containers have them.
    fn job(usage: &mut Usage) {
        // SAFETY: both are plain numbers, for which zeros are valid. No handle means the job of this process, and the
        // sizes are those of the variables. Without a job the calls fail and nothing is limited.
        unsafe {
            let mut cpu: JOBOBJECT_CPU_RATE_CONTROL_INFORMATION = std::mem::zeroed();
            let size = size_of_val(&cpu) as u32;
            let (class, none) = (JobObjectCpuRateControlInformation, std::ptr::null_mut());
            let hard = JOB_OBJECT_CPU_RATE_CONTROL_ENABLE | JOB_OBJECT_CPU_RATE_CONTROL_HARD_CAP;
            if QueryInformationJobObject(none, class, (&raw mut cpu).cast(), size, std::ptr::null_mut()) != 0
                && cpu.ControlFlags & hard == hard
                && cpu.Anonymous.CpuRate > 0
            {
                // In hundredths of a percent of the whole machine.
                usage.cores =
                    usage.cores.min(f64::from(cpu.Anonymous.CpuRate) / 10_000.0 * f64::from(usage.machine_cores));
            }
            let mut memory: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            let size = size_of_val(&memory) as u32;
            let class = JobObjectExtendedLimitInformation;
            if QueryInformationJobObject(none, class, (&raw mut memory).cast(), size, std::ptr::null_mut()) != 0 {
                let flags = memory.BasicLimitInformation.LimitFlags;
                if flags & JOB_OBJECT_LIMIT_JOB_MEMORY != 0 {
                    usage.memory_limit = usage.memory_limit.min(memory.JobMemoryLimit as u64);
                }
                if flags & JOB_OBJECT_LIMIT_PROCESS_MEMORY != 0 {
                    usage.memory_limit = usage.memory_limit.min(memory.ProcessMemoryLimit as u64);
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod system {
    pub fn measure() -> Option<atomic_plugin_api::Usage> {
        None
    }
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::*;

    #[test]
    fn work_and_traffic_are_seen() {
        let before = now().unwrap();
        assert!(before.memory > 0 && before.memory < before.machine_memory_total);
        assert!(before.memory_limit <= before.machine_memory_total);
        assert!(before.cores > 0.0 && before.cores <= f64::from(before.machine_cores));
        sent(3000);
        received(1000);
        let begun = Instant::now();
        while begun.elapsed() < Duration::from_millis(400) {
            std::hint::spin_loop();
        }
        let after = now().unwrap();
        let load = after.since(&before).unwrap();
        // A thread that never rests needs about one core, unless other tests take it away.
        assert!(after.cpu - before.cpu >= 50.0, "{before:?} {after:?}");
        assert!(load.cpu > 0.0 && load.machine_cpu > 0.0 && load.machine_cpu <= 1.0, "{load:?}");
        assert!(load.sent > load.received && load.received > 0.0, "{load:?}");
        assert!(after.since(&after).is_none());
    }
}
