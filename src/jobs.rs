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
    use std::path::{Component, Path};

    pub(super) fn parse_loadavg(content: &str) -> Option<f64> {
        content
            .split_whitespace()
            .next()?
            .parse::<f64>()
            .ok()
            .filter(|load| load.is_finite())
    }

    pub(super) fn parse_cpu_count(stat: &str) -> usize {
        stat.lines()
            .filter(|line| {
                line.strip_prefix("cpu")
                    .and_then(|s| s.as_bytes().first())
                    .is_some_and(u8::is_ascii_digit)
            })
            .count()
    }

    pub(super) fn busy_fraction_from(loadavg: &str, stat: &str) -> Option<f64> {
        let load = parse_loadavg(loadavg)?;
        // Load average is host-wide, even when the process has a smaller CPU quota.
        let cpus = parse_cpu_count(stat);
        (cpus > 0).then(|| load / cpus as f64)
    }

    pub(super) fn busy_fraction() -> Option<f64> {
        let loadavg = fs::read_to_string("/proc/loadavg").ok()?;
        let stat = fs::read_to_string("/proc/stat").ok()?;
        busy_fraction_from(&loadavg, &stat)
    }

    pub(super) fn parse_mem_available_kib(meminfo: &str) -> Option<u64> {
        meminfo.lines().find_map(|line| {
            line.strip_prefix("MemAvailable:")?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
    }

    pub(super) fn parse_cgroup_v2_group(membership: &str) -> &str {
        membership
            .lines()
            .find_map(|line| line.strip_prefix("0::/"))
            .unwrap_or("")
    }

    pub(super) fn cgroup_memory_free_kib(root: &Path, group: &str) -> Option<u64> {
        let group = group.trim_start_matches('/');
        let mut available: Option<u64> = None;
        // A parent cgroup can impose a tighter limit than the process's own group.
        for relative in Path::new(group).ancestors() {
            if relative.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            }) {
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

    pub(super) fn memory_kib() -> Option<u64> {
        let available = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|info| parse_mem_available_kib(&info));
        let root = Path::new("/sys/fs/cgroup");
        let membership = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
        let group = parse_cgroup_v2_group(&membership);
        match (available, cgroup_memory_free_kib(root, group)) {
            (Some(mem), Some(cgroup)) => Some(mem.min(cgroup)),
            (Some(mem), None) => Some(mem),
            (None, Some(cgroup)) => Some(cgroup),
            (None, None) => None,
        }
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

    #[test]
    fn estimate_handles_edge_cases_and_single_work_shortcut() {
        assert_eq!(estimate(16, -0.5, None, 32), 16);
        assert_eq!(estimate(16, f64::NAN, None, 32), 1);
        assert_eq!(estimate(0, 0.0, None, 32), 1);
        assert_eq!(estimate(16, 0.0, None, 0), 1);
        assert_eq!(estimate(16, 0.0, Some(3 * KIB_PER_WORKER - 1), 32), 2);
        assert_eq!(automatic(1), 1);
    }

    #[cfg(target_os = "linux")]
    mod linux_tests {
        use super::super::linux::*;
        use std::fs;
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicUsize, Ordering};

        struct TempDir(PathBuf);

        impl TempDir {
            fn new() -> Self {
                static COUNTER: AtomicUsize = AtomicUsize::new(0);
                let id = COUNTER.fetch_add(1, Ordering::Relaxed);
                let path = std::env::temp_dir()
                    .join(format!("hash-cli-jobs-test-{}-{id}", std::process::id()));
                fs::create_dir_all(&path).unwrap();
                Self(path)
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        #[test]
        fn parses_loadavg_and_cpu_count() {
            let stat = "cpu  100 0 20 500\ncpu0 50 0 10 250\ncpu1 50 0 10 250\nintr 123\n";
            assert_eq!(parse_cpu_count(stat), 2);
            assert_eq!(parse_loadavg("0.50 0.25 0.10 1/200 1234\n"), Some(0.50));
            assert_eq!(busy_fraction_from("0.50 0.25 0.10", stat), Some(0.25));

            assert_eq!(parse_loadavg(""), None);
            assert_eq!(parse_loadavg("not-a-number"), None);
            assert_eq!(parse_loadavg("NaN 0.1 0.1"), None);
            assert_eq!(parse_loadavg("inf 0.1 0.1"), None);
            assert_eq!(busy_fraction_from("0.50", "cpu  100 0 20 500\n"), None);
        }

        #[test]
        fn parses_mem_available_kib() {
            let meminfo = "MemTotal:       16384000 kB\nMemFree:         1024000 kB\nMemAvailable:    8192000 kB\n";
            assert_eq!(parse_mem_available_kib(meminfo), Some(8_192_000));
            assert_eq!(
                parse_mem_available_kib("MemTotal: 1000 kB\n"),
                None
            );
            assert_eq!(
                parse_mem_available_kib("MemAvailable: invalid kB\n"),
                None
            );
        }

        #[test]
        fn parses_cgroup_v2_membership() {
            assert_eq!(
                parse_cgroup_v2_group("1:name=systemd:/init.scope\n0::/user.slice/app.scope\n"),
                "user.slice/app.scope"
            );
            assert_eq!(parse_cgroup_v2_group("0::/\n"), "");
            assert_eq!(parse_cgroup_v2_group("1:memory:/legacy\n"), "");
        }

        #[test]
        fn cgroup_memory_free_uses_tightest_ancestor_limit() {
            let root = TempDir::new();
            let parent = root.0.join("parent");
            let child = parent.join("child");
            fs::create_dir_all(&child).unwrap();

            // Root is unlimited ("max"); parent is tighter than child.
            fs::write(root.0.join("memory.max"), "max\n").unwrap();
            fs::write(root.0.join("memory.current"), "1024\n").unwrap();

            fs::write(parent.join("memory.max"), format!("{}\n", 100 * 1024 * 1024)).unwrap();
            fs::write(parent.join("memory.current"), format!("{}\n", 36 * 1024 * 1024)).unwrap();

            fs::write(child.join("memory.max"), format!("{}\n", 512 * 1024 * 1024)).unwrap();
            fs::write(child.join("memory.current"), format!("{}\n", 12 * 1024 * 1024)).unwrap();

            assert_eq!(
                cgroup_memory_free_kib(&root.0, "parent/child"),
                Some(64 * 1024)
            );

            // Saturates to 0 when memory.current exceeds memory.max.
            fs::write(child.join("memory.max"), "1024\n").unwrap();
            fs::write(child.join("memory.current"), "4096\n").unwrap();
            assert_eq!(cgroup_memory_free_kib(&root.0, "parent/child"), Some(0));

            // Traversal components and missing cgroup files do not fail or escape.
            assert_eq!(cgroup_memory_free_kib(&root.0, "../escape"), None);
            assert_eq!(cgroup_memory_free_kib(&root.0, "nonexistent"), None);
        }
    }
}
