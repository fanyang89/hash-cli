use std::thread;

// Headroom for stacks, streaming buffers, and file-backed pages; not an allocation limit.
const KIB_PER_WORKER: u64 = 32 * 1024;

fn estimate(cpus: usize, busy_fraction: f64, memory_kib: Option<u64>, work: usize) -> usize {
    let cpu_jobs = (cpus as f64 * (1.0 - busy_fraction.clamp(0.0, 1.0))).round() as usize;
    let memory_jobs = memory_kib
        .and_then(|kib| usize::try_from(kib / KIB_PER_WORKER).ok())
        .unwrap_or(usize::MAX);
    cpu_jobs.min(memory_jobs).min(work).max(1)
}

pub fn automatic(work: usize) -> usize {
    if work == 1 {
        return 1;
    }
    let cpus = thread::available_parallelism().map_or(1, usize::from);
    #[cfg(target_os = "linux")]
    let (load, memory) = (linux::busy_fraction().unwrap_or(0.0), linux::memory_kib());
    #[cfg(not(target_os = "linux"))]
    let (load, memory) = (0.0, None);
    estimate(cpus, load, memory, work)
}

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;
    use std::path::Path;

    pub(super) fn busy_fraction() -> Option<f64> {
        let load = fs::read_to_string("/proc/loadavg").ok()?;
        let load: f64 = load.split_whitespace().next()?.parse().ok()?;
        // Load average is host-wide, even when the process has a smaller CPU quota.
        let stat = fs::read_to_string("/proc/stat").ok()?;
        let cpus = stat
            .lines()
            .filter(|line| {
                line.strip_prefix("cpu")
                    .and_then(|s| s.as_bytes().first())
                    .is_some_and(u8::is_ascii_digit)
            })
            .count();
        (cpus > 0 && load.is_finite()).then(|| load / cpus as f64)
    }

    pub(super) fn memory_kib() -> Option<u64> {
        let mut available = fs::read_to_string("/proc/meminfo").ok().and_then(|info| {
            info.lines().find_map(|line| {
                line.strip_prefix("MemAvailable:")?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
            })
        });
        let root = Path::new("/sys/fs/cgroup");
        let membership = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
        let group = membership
            .lines()
            .find_map(|line| line.strip_prefix("0::/"))
            .unwrap_or("");
        // A parent cgroup can impose a tighter limit than the process's own group.
        for relative in Path::new(group).ancestors() {
            if relative
                .components()
                .any(|c| c == std::path::Component::ParentDir)
            {
                continue;
            }
            let dir = root.join(relative);
            let read = |name| {
                fs::read_to_string(dir.join(name))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            };
            if let Some(limit) = read("memory.max")
                && let Some(used) = read("memory.current")
            {
                let free = limit.saturating_sub(used) / 1024;
                available = Some(available.unwrap_or(u64::MAX).min(free));
            }
        }
        available
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_workers_by_cpu_load_memory_and_work() {
        assert_eq!(estimate(16, 0.0, None, 32), 16);
        assert_eq!(estimate(16, 0.75, None, 32), 4);
        assert_eq!(estimate(16, 0.25, Some(3 * KIB_PER_WORKER), 32), 3);
        assert_eq!(estimate(16, 0.0, None, 2), 2);
        assert_eq!(estimate(16, 2.0, None, 32), 1);
        assert_eq!(estimate(16, 0.0, Some(0), 32), 1);
    }
}
