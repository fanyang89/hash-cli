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

#[derive(Clone, Copy, ValueEnum)]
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
    /// Read BLAKE3 or SHA-1 inputs using Linux io_uring.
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

fn digest<D: Digest + Write>(mut reader: impl BufRead) -> io::Result<String>
where
    sha2::digest::Output<D>: std::fmt::LowerHex,
{
    let mut hasher = D::new();
    io::copy(&mut reader, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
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
    #[cfg(target_os = "linux")]
    if args.uring && matches!(args.algorithm, Algorithm::Sha1) {
        let mut hasher = sha1::Sha1::new();
        uring::read_chunks(file, progress, |bytes| hasher.update(bytes))?;
        return Ok(format!("{:x}", hasher.finalize()));
    }
    let mut reader = BufReader::with_capacity(256 * 1024, progress.wrap_read(file));
    match args.algorithm {
        Algorithm::Blake3 => unreachable!(),
        Algorithm::Xxh3 => {
            let mut hasher = Xxh3::new();
            io::copy(&mut reader, &mut hasher)?;
            Ok(format!("{:016x}", hasher.digest()))
        }
        Algorithm::Crc32 => {
            let mut hasher = crc32fast::Hasher::new();
            loop {
                let bytes = reader.fill_buf()?;
                if bytes.is_empty() {
                    break;
                }
                hasher.update(bytes);
                let len = bytes.len();
                reader.consume(len);
            }
            Ok(format!("{:08x}", hasher.finalize()))
        }
        Algorithm::Md5 => digest::<md5::Md5>(reader),
        Algorithm::Sha1 => digest::<sha1::Sha1>(reader),
        Algorithm::Sha224 => digest::<sha2::Sha224>(reader),
        Algorithm::Sha256 => digest::<sha2::Sha256>(reader),
        Algorithm::Sha384 => digest::<sha2::Sha384>(reader),
        Algorithm::Sha512 => digest::<sha2::Sha512>(reader),
        Algorithm::Sha3_224 => digest::<sha3::Sha3_224>(reader),
        Algorithm::Sha3_256 => digest::<sha3::Sha3_256>(reader),
        Algorithm::Sha3_384 => digest::<sha3::Sha3_384>(reader),
        Algorithm::Sha3_512 => digest::<sha3::Sha3_512>(reader),
        Algorithm::Blake2b512 => digest::<blake2::Blake2b512>(reader),
        Algorithm::Blake2s256 => digest::<blake2::Blake2s256>(reader),
    }
}

fn main() -> io::Result<ExitCode> {
    let args = Args::parse();
    #[cfg(target_os = "linux")]
    if args.uring && !matches!(args.algorithm, Algorithm::Blake3 | Algorithm::Sha1) {
        return Err(io::Error::other("--uring supports blake3 and sha1"));
    }
    let jobs = args
        .jobs
        .or_else(|| std::env::var("RAYON_NUM_THREADS").ok()?.parse().ok());
    let jobs = jobs.map(NonZeroUsize::get).unwrap_or_else(|| {
        let work = if matches!(args.algorithm, Algorithm::Blake3) {
            usize::MAX
        } else {
            args.files.len()
        };
        jobs::automatic(work)
    });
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
        }
    }
}
