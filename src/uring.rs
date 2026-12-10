use std::{fs::File, io};
use tokio_uring::{Runtime, fs::File as RingFile};

pub fn read_chunks(
    file: File,
    progress: &indicatif::ProgressBar,
    mut update: impl FnMut(&[u8]) + Send,
) -> io::Result<()> {
    const BLOCK: usize = 4 * 1024 * 1024;
    let runtime = Runtime::new(tokio_uring::builder().entries(8))
        .map_err(|err| io::Error::other(format!("io_uring setup: {err}")))?;
    let file = RingFile::from_std(file);
    let read = |mut buf, offset| loop {
        let (result, returned) = runtime.block_on(file.read_at(buf, offset));
        buf = returned;
        match result {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            result => break result.map(|len| (len, buf)),
        }
    };
    let (mut len, mut current) = read(vec![0; BLOCK], 0)?;
    let mut next = Vec::new();
    let mut offset = 0;
    while len != 0 {
        offset += len as u64;
        next.resize(BLOCK, 0);
        let result = rayon::in_place_scope(|scope| {
            scope.spawn(|_| {
                update(&current[..len]);
            });
            read(next, offset)
        });
        progress.inc(len as u64);
        next = current;
        (len, current) = result?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("hash-cli-uring-test-{}-{id}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn read_chunks_reads_various_sizes_or_reports_setup_error() {
        let dir = TempDir::new();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();

        let cases: &[(&str, Vec<u8>)] = &[
            ("empty", Vec::new()),
            ("small", b"abc".to_vec()),
            ("one_block", vec![0xab; 4 * 1024 * 1024]),
            (
                "multi_block",
                (0..9 * 1024 * 1024 + 1).map(|i| (i % 251) as u8).collect(),
            ),
        ];

        for (name, data) in cases {
            let path = dir.write(name, data);
            let file = File::open(&path).unwrap();
            let bar = indicatif::ProgressBar::hidden();
            let mut collected = Vec::new();
            let result = pool.install(|| {
                read_chunks(file, &bar, |bytes| {
                    collected.extend_from_slice(bytes);
                })
            });
            match result {
                Ok(()) => {
                    assert_eq!(collected, *data, "mismatch for {name}");
                    assert_eq!(bar.position(), data.len() as u64);
                }
                Err(err) => {
                    // io_uring_setup may be blocked (ENOSYS/EPERM) in sandboxed/container environments.
                    let msg = err.to_string();
                    assert!(
                        msg.starts_with("io_uring setup:"),
                        "unexpected io_uring error for {name}: {msg}"
                    );
                }
            }
        }
    }
}
