mod jobs;
#[cfg(target_os = "linux")]
mod uring;

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use rayon::prelude::*;
use sha2::Digest;
use xxhash_rust::xxh3::Xxh3;

#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
enum Algorithm {
    Blake3,
    /// XXH3-64 (non-cryptographic).
    Xxh3,
    /// IEEE CRC-32 checksum.
    Crc32,
    /// Legacy MD5 digest.
    Md5,
    /// Legacy SHA-1 digest.
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
    #[value(name = "sha3-224")]
    Sha3_224,
    #[value(name = "sha3-256")]
    Sha3_256,
    #[value(name = "sha3-384")]
    Sha3_384,
    #[value(name = "sha3-512")]
    Sha3_512,
    #[value(name = "blake2b-512")]
    Blake2b512,
    #[value(name = "blake2s-256")]
    Blake2s256,
}

#[derive(Parser)]
#[command(
    version,
    about = "Hash files in parallel, printing results in argument order"
)]
struct Args {
    /// Read inputs using Linux io_uring.
    #[cfg(target_os = "linux")]
    #[arg(long)]
    uring: bool,
    /// Worker threads (default: RAYON_NUM_THREADS, otherwise auto-detect).
    #[arg(short, long, value_name = "N")]
    jobs: Option<NonZeroUsize>,
    #[arg(short, long, value_enum, default_value = "blake3")]
    algorithm: Algorithm,
    #[arg(required = true)]
    files: Vec<PathBuf>,
}

struct Input<'a> {
    file: File,
    progress: &'a ProgressBar,
    #[cfg(target_os = "linux")]
    uring: bool,
}

fn read_buffered(
    reader: impl Read,
    progress: &ProgressBar,
    mut update: impl FnMut(&[u8]),
) -> io::Result<()> {
    let mut reader = BufReader::with_capacity(256 * 1024, reader);
    loop {
        let bytes = match reader.fill_buf() {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if bytes.is_empty() {
            return Ok(());
        }
        update(bytes);
        let len = bytes.len();
        reader.consume(len);
        progress.inc(len as u64);
    }
}

impl Input<'_> {
    fn read_chunks(self, update: impl FnMut(&[u8]) + Send) -> io::Result<()> {
        #[cfg(target_os = "linux")]
        if self.uring {
            return uring::read_chunks(self.file, self.progress, update);
        }
        read_buffered(self.file, self.progress, update)
    }

    fn digest<D: Digest + Send>(self) -> io::Result<String>
    where
        sha2::digest::Output<D>: std::fmt::LowerHex,
    {
        let mut hasher = D::new();
        self.read_chunks(|bytes| hasher.update(bytes))?;
        Ok(format!("{:x}", hasher.finalize()))
    }
}

fn blake3_stream(mut reader: impl Read + Send, progress: &ProgressBar) -> io::Result<String> {
    const BLOCK: usize = 4 * 1024 * 1024;
    let mut current = vec![0; BLOCK];
    let mut read = |buf: &mut [u8]| loop {
        match reader.read(buf) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => break result,
        }
    };
    let mut hasher = blake3::Hasher::new();
    let mut len = read(&mut current)?;
    let mut next = Vec::new();
    while len != 0 {
        let hashed = len;
        if len == BLOCK && rayon::current_num_threads() > 1 {
            next.resize(BLOCK, 0);
            let (count, _) =
                rayon::join(|| read(&mut next), || hasher.update_rayon(&current[..len]));
            len = count?;
            std::mem::swap(&mut current, &mut next);
        } else {
            hasher.update_rayon(&current[..len]);
            len = read(&mut current)?;
        }
        progress.inc(hashed as u64);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn input_size(file: &mut File) -> io::Result<Option<u64>> {
    let Ok(meta) = file.metadata() else {
        return Ok(None);
    };
    #[cfg(target_os = "linux")]
    {
        use std::io::{Seek, SeekFrom};
        use std::os::unix::fs::FileTypeExt;
        if meta.file_type().is_block_device()
            && let Ok(size) = file.seek(SeekFrom::End(0))
        {
            file.rewind()?;
            return Ok(Some(size));
        }
    }
    Ok(meta.is_file().then_some(meta.len()))
}

fn hash_file(path: &Path, args: &Args, display: &MultiProgress) -> io::Result<String> {
    let mut file = File::open(path)?;
    let progress = if display.is_hidden() {
        ProgressBar::hidden()
    } else {
        let (bar, template) = match input_size(&mut file)? {
            Some(len) => (
                ProgressBar::new(len),
                "{msg:20} [{wide_bar}] {percent}% {bytes}/{total_bytes} {bytes_per_sec} ETA {eta}",
            ),
            None => (
                ProgressBar::no_length(),
                "{msg:20} {bytes} {bytes_per_sec} ETA --",
            ),
        };
        let bar = display.add(bar.with_style(ProgressStyle::with_template(template).unwrap()));
        bar.set_message(path.display().to_string().escape_debug().to_string());
        bar
    };
    let result = hash_input(file, args, &progress);
    progress.finish_and_clear();
    display.remove(&progress);
    result
}

fn hash_input(file: File, args: &Args, progress: &ProgressBar) -> io::Result<String> {
    if matches!(args.algorithm, Algorithm::Blake3) {
        #[cfg(target_os = "linux")]
        let _ = rustix::fs::fadvise(&file, 0, None, rustix::fs::Advice::Sequential);
        #[cfg(target_os = "linux")]
        if args.uring {
            let mut hasher = blake3::Hasher::new();
            uring::read_chunks(file, progress, |bytes| {
                hasher.update_rayon(bytes);
            })?;
            return Ok(hasher.finalize().to_hex().to_string());
        }
        return blake3_stream(file, progress);
    }
    let input = Input {
        file,
        progress,
        #[cfg(target_os = "linux")]
        uring: args.uring,
    };
    match args.algorithm {
        Algorithm::Blake3 => unreachable!(),
        Algorithm::Xxh3 => {
            let mut hasher = Xxh3::new();
            input.read_chunks(|bytes| hasher.update(bytes))?;
            Ok(format!("{:016x}", hasher.digest()))
        }
        Algorithm::Crc32 => {
            let mut hasher = crc32fast::Hasher::new();
            input.read_chunks(|bytes| hasher.update(bytes))?;
            Ok(format!("{:08x}", hasher.finalize()))
        }
        Algorithm::Md5 => input.digest::<md5::Md5>(),
        Algorithm::Sha1 => input.digest::<sha1::Sha1>(),
        Algorithm::Sha224 => input.digest::<sha2::Sha224>(),
        Algorithm::Sha256 => input.digest::<sha2::Sha256>(),
        Algorithm::Sha384 => input.digest::<sha2::Sha384>(),
        Algorithm::Sha512 => input.digest::<sha2::Sha512>(),
        Algorithm::Sha3_224 => input.digest::<sha3::Sha3_224>(),
        Algorithm::Sha3_256 => input.digest::<sha3::Sha3_256>(),
        Algorithm::Sha3_384 => input.digest::<sha3::Sha3_384>(),
        Algorithm::Sha3_512 => input.digest::<sha3::Sha3_512>(),
        Algorithm::Blake2b512 => input.digest::<blake2::Blake2b512>(),
        Algorithm::Blake2s256 => input.digest::<blake2::Blake2s256>(),
    }
}

fn resolve_jobs(
    cli_jobs: Option<NonZeroUsize>,
    env_jobs: Option<&str>,
    algorithm: Algorithm,
    file_count: usize,
) -> usize {
    let jobs = cli_jobs.or_else(|| env_jobs?.parse().ok());
    jobs.map(NonZeroUsize::get).unwrap_or_else(|| {
        let work = if matches!(algorithm, Algorithm::Blake3) {
            usize::MAX
        } else {
            file_count
        };
        jobs::automatic(work)
    })
}

fn main() -> io::Result<ExitCode> {
    let args = Args::parse();
    let env_jobs = std::env::var("RAYON_NUM_THREADS").ok();
    let jobs = resolve_jobs(
        args.jobs,
        env_jobs.as_deref(),
        args.algorithm,
        args.files.len(),
    );
    rayon::ThreadPoolBuilder::new()
        .num_threads(jobs)
        .build_global()
        .map_err(io::Error::other)?;
    let display = MultiProgress::new();
    let results: Vec<_> = args
        .files
        .par_iter()
        .map(|path| hash_file(path, &args, &display))
        .collect();
    let mut output = io::stdout().lock();
    let algorithm = args
        .algorithm
        .to_possible_value()
        .expect("CLI algorithm has a name");
    let mut status = ExitCode::SUCCESS;
    for (path, result) in args.files.iter().zip(results) {
        match result {
            Ok(hash) => writeln!(
                output,
                "{}:{hash}  {}",
                algorithm.get_name(),
                path.display()
            )?,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                status = ExitCode::FAILURE;
            }
        }
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir()
                .join(format!("hash-cli-main-test-{}-{id}", std::process::id()));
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

    struct ChunkedReader<'a> {
        data: &'a [u8],
        offset: usize,
        chunks: &'a [usize],
        call_count: usize,
        interrupt_on: &'a [usize],
        fail_on: Option<usize>,
    }

    impl<'a> ChunkedReader<'a> {
        fn new(data: &'a [u8], chunks: &'a [usize]) -> Self {
            Self {
                data,
                offset: 0,
                chunks,
                call_count: 0,
                interrupt_on: &[],
                fail_on: None,
            }
        }

        fn with_interrupts(mut self, calls: &'a [usize]) -> Self {
            self.interrupt_on = calls;
            self
        }

        fn with_error_on(mut self, call: usize) -> Self {
            self.fail_on = Some(call);
            self
        }
    }

    impl Read for ChunkedReader<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let call = self.call_count;
            self.call_count += 1;
            if self.fail_on == Some(call) {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "injected error"));
            }
            if self.interrupt_on.contains(&call) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "injected EINTR",
                ));
            }
            if self.offset >= self.data.len() || buf.is_empty() {
                return Ok(0);
            }
            let max_chunk = self.chunks[call % self.chunks.len()];
            let len = (self.data.len() - self.offset)
                .min(buf.len())
                .min(max_chunk);
            buf[..len].copy_from_slice(&self.data[self.offset..self.offset + len]);
            self.offset += len;
            Ok(len)
        }
    }

    #[test]
    fn streamed_blake3_matches_one_shot_across_partial_chunks() {
        let data: Vec<_> = (0..9 * 1024 * 1024 + 1).map(|i| (i % 251) as u8).collect();
        let expected = blake3::hash(&data).to_hex();
        for jobs in [1, 2] {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(jobs)
                .build()
                .unwrap();

            let bar = ProgressBar::hidden();
            let digest = pool
                .install(|| blake3_stream(data.as_slice(), &bar))
                .unwrap();
            assert_eq!(bar.position(), data.len() as u64);
            assert_eq!(digest, expected.as_str());

            let chunked = ChunkedReader::new(&data, &[1, 13, 4096, 4 * 1024 * 1024, 65537])
                .with_interrupts(&[0, 3, 7]);
            let bar = ProgressBar::hidden();
            let digest = pool.install(|| blake3_stream(chunked, &bar)).unwrap();
            assert_eq!(bar.position(), data.len() as u64);
            assert_eq!(digest, expected.as_str());
        }
    }

    #[test]
    fn blake3_stream_handles_empty_and_exact_block_multiples() {
        const BLOCK: usize = 4 * 1024 * 1024;
        for len in [0, BLOCK, 2 * BLOCK] {
            let data: Vec<_> = (0..len).map(|i| (i % 199) as u8).collect();
            let expected = blake3::hash(&data).to_hex();
            for jobs in [1, 2] {
                let pool = rayon::ThreadPoolBuilder::new()
                    .num_threads(jobs)
                    .build()
                    .unwrap();
                let bar = ProgressBar::hidden();
                let digest = pool
                    .install(|| blake3_stream(data.as_slice(), &bar))
                    .unwrap();
                assert_eq!(bar.position(), len as u64);
                assert_eq!(digest, expected.as_str());
            }
        }
    }

    #[test]
    fn blake3_stream_propagates_read_errors() {
        const BLOCK: usize = 4 * 1024 * 1024;
        let data = vec![0x5a; BLOCK + 1024];

        let pool1 = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .unwrap();
        let err = pool1
            .install(|| {
                let reader = ChunkedReader::new(&data, &[1024]).with_error_on(0);
                blake3_stream(reader, &ProgressBar::hidden())
            })
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);

        let err = pool1
            .install(|| {
                let reader = ChunkedReader::new(&data, &[4096]).with_error_on(2);
                blake3_stream(reader, &ProgressBar::hidden())
            })
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);

        let pool2 = rayon::ThreadPoolBuilder::new()
            .num_threads(2)
            .build()
            .unwrap();
        let err = pool2
            .install(|| {
                let reader = ChunkedReader::new(&data, &[BLOCK]).with_error_on(1);
                blake3_stream(reader, &ProgressBar::hidden())
            })
            .unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn read_buffered_handles_partial_reads_eintr_large_input_and_errors() {
        let mut out = Vec::new();
        let bar = ProgressBar::hidden();
        read_buffered(b"".as_slice(), &bar, |bytes| out.extend_from_slice(bytes)).unwrap();
        assert!(out.is_empty());
        assert_eq!(bar.position(), 0);

        let data: Vec<_> = (0..600 * 1024).map(|i| (i % 251) as u8).collect();
        let reader = ChunkedReader::new(&data, &[1, 777, 16 * 1024, 300 * 1024])
            .with_interrupts(&[0, 2, 5]);
        let mut out = Vec::new();
        let bar = ProgressBar::hidden();
        read_buffered(reader, &bar, |bytes| out.extend_from_slice(bytes)).unwrap();
        assert_eq!(out, data);
        assert_eq!(bar.position(), data.len() as u64);

        let reader = ChunkedReader::new(&data, &[1024]).with_error_on(1);
        let err = read_buffered(reader, &ProgressBar::hidden(), |_| {}).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::BrokenPipe);
    }

    #[test]
    fn hash_input_matches_known_vectors_for_all_algorithms() {
        let dir = TempDir::new();
        let empty = dir.write("empty", b"");
        let abc = dir.write("abc", b"abc");

        let vectors = [
            (
                Algorithm::Blake3,
                "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
                "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
            ),
            (Algorithm::Xxh3, "2d06800538d394c2", "78af5f94892f3950"),
            (Algorithm::Crc32, "00000000", "352441c2"),
            (
                Algorithm::Md5,
                "d41d8cd98f00b204e9800998ecf8427e",
                "900150983cd24fb0d6963f7d28e17f72",
            ),
            (
                Algorithm::Sha1,
                "da39a3ee5e6b4b0d3255bfef95601890afd80709",
                "a9993e364706816aba3e25717850c26c9cd0d89d",
            ),
            (
                Algorithm::Sha224,
                "d14a028c2a3a2bc9476102bb288234c415a2b01f828ea62ac5b3e42f",
                "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7",
            ),
            (
                Algorithm::Sha256,
                "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
                "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            ),
            (
                Algorithm::Sha384,
                "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b",
                "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
            ),
            (
                Algorithm::Sha512,
                "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
                "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
            ),
            (
                Algorithm::Sha3_224,
                "6b4e03423667dbb73b6e15454f0eb1abd4597f9a1b078e3f5b5a6bc7",
                "e642824c3f8cf24ad09234ee7d3c766fc9a3a5168d0c94ad73b46fdf",
            ),
            (
                Algorithm::Sha3_256,
                "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a",
                "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532",
            ),
            (
                Algorithm::Sha3_384,
                "0c63a75b845e4f7d01107d852e4c2485c51a50aaaa94fc61995e71bbee983a2ac3713831264adb47fb6bd1e058d5f004",
                "ec01498288516fc926459f58e2c6ad8df9b473cb0fc08c2596da7cf0e49be4b298d88cea927ac7f539f1edf228376d25",
            ),
            (
                Algorithm::Sha3_512,
                "a69f73cca23a9ac5c8b567dc185a756e97c982164fe25859e0d1dcc1475c80a615b2123af1f5f94c11e3e9402c3ac558f500199d95b6d3e301758586281dcd26",
                "b751850b1a57168a5693cd924b6b096e08f621827444f70d884f5d0240d2712e10e116e9192af3c91a7ec57647e3934057340b4cf408d5a56592f8274eec53f0",
            ),
            (
                Algorithm::Blake2b512,
                "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce",
                "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923",
            ),
            (
                Algorithm::Blake2s256,
                "69217a3079908094e11121d042354a7c1f55b6482ca1a51e1b250dfd1ed0eef9",
                "508c5e8c327c14e2e1a72ba34eeb452f37458b209ed63a294d999b4c86675982",
            ),
        ];

        for (algorithm, expected_empty, expected_abc) in vectors {
            let args = Args {
                #[cfg(target_os = "linux")]
                uring: false,
                jobs: None,
                algorithm,
                files: vec![],
            };
            let bar = ProgressBar::hidden();
            let got = hash_input(File::open(&empty).unwrap(), &args, &bar).unwrap();
            assert_eq!(got, expected_empty);
            assert_eq!(bar.position(), 0);

            let bar = ProgressBar::hidden();
            let got = hash_input(File::open(&abc).unwrap(), &args, &bar).unwrap();
            assert_eq!(got, expected_abc);
            assert_eq!(bar.position(), 3);
        }
    }

    #[test]
    fn cli_args_parsing_defaults_and_validation() {
        let args = Args::try_parse_from(["hash-cli", "a.bin", "b.bin"]).unwrap();
        assert_eq!(args.algorithm, Algorithm::Blake3);
        assert_eq!(args.jobs, None);
        assert_eq!(args.files, vec![PathBuf::from("a.bin"), PathBuf::from("b.bin")]);
        #[cfg(target_os = "linux")]
        assert!(!args.uring);

        for (name, expected) in [
            ("blake3", Algorithm::Blake3),
            ("xxh3", Algorithm::Xxh3),
            ("crc32", Algorithm::Crc32),
            ("md5", Algorithm::Md5),
            ("sha1", Algorithm::Sha1),
            ("sha224", Algorithm::Sha224),
            ("sha256", Algorithm::Sha256),
            ("sha384", Algorithm::Sha384),
            ("sha512", Algorithm::Sha512),
            ("sha3-224", Algorithm::Sha3_224),
            ("sha3-256", Algorithm::Sha3_256),
            ("sha3-384", Algorithm::Sha3_384),
            ("sha3-512", Algorithm::Sha3_512),
            ("blake2b-512", Algorithm::Blake2b512),
            ("blake2s-256", Algorithm::Blake2s256),
        ] {
            let parsed = Args::try_parse_from(["hash-cli", "-a", name, "file"]).unwrap();
            assert_eq!(parsed.algorithm, expected);
            assert_eq!(parsed.algorithm.to_possible_value().unwrap().get_name(), name);
        }

        let with_jobs = Args::try_parse_from(["hash-cli", "-j", "4", "file"]).unwrap();
        assert_eq!(with_jobs.jobs, NonZeroUsize::new(4));

        #[cfg(target_os = "linux")]
        {
            let with_uring = Args::try_parse_from(["hash-cli", "--uring", "file"]).unwrap();
            assert!(with_uring.uring);
        }

        assert!(Args::try_parse_from(["hash-cli"]).is_err());
        assert!(Args::try_parse_from(["hash-cli", "-j", "0", "file"]).is_err());
        assert!(Args::try_parse_from(["hash-cli", "-a", "invalid", "file"]).is_err());
    }

    #[test]
    fn resolve_jobs_precedence_and_fallback() {
        let three = NonZeroUsize::new(3);
        assert_eq!(resolve_jobs(three, Some("7"), Algorithm::Sha256, 1), 3);
        assert_eq!(resolve_jobs(None, Some("5"), Algorithm::Sha256, 1), 5);

        for bad in ["", "0", "abc", "-2"] {
            assert_eq!(resolve_jobs(None, Some(bad), Algorithm::Sha256, 1), 1);
            assert!(resolve_jobs(None, Some(bad), Algorithm::Blake3, 1) >= 1);
        }
        assert_eq!(resolve_jobs(None, None, Algorithm::Sha256, 1), 1);
    }

    #[test]
    fn input_size_returns_regular_file_length() {
        let dir = TempDir::new();
        let empty = dir.write("empty", b"");
        let non_empty = dir.write("data", b"hello world");

        assert_eq!(
            input_size(&mut File::open(&empty).unwrap()).unwrap(),
            Some(0)
        );
        assert_eq!(
            input_size(&mut File::open(&non_empty).unwrap()).unwrap(),
            Some(11)
        );
    }
}
