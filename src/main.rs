mod jobs;

use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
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

fn hash_file(path: &Path, algorithm: Algorithm) -> io::Result<String> {
    let reader = || File::open(path).map(|file| BufReader::with_capacity(256 * 1024, file));
    match algorithm {
        Algorithm::Blake3 => {
            let mut hasher = blake3::Hasher::new();
            hasher.update_mmap_rayon(path)?;
            Ok(hasher.finalize().to_hex().to_string())
        }
        Algorithm::Xxh3 => {
            let mut hasher = Xxh3::new();
            io::copy(&mut reader()?, &mut hasher)?;
            Ok(format!("{:016x}", hasher.digest()))
        }
        Algorithm::Crc32 => {
            let mut reader = reader()?;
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
        Algorithm::Md5 => digest::<md5::Md5>(reader()?),
        Algorithm::Sha1 => digest::<sha1::Sha1>(reader()?),
        Algorithm::Sha224 => digest::<sha2::Sha224>(reader()?),
        Algorithm::Sha256 => digest::<sha2::Sha256>(reader()?),
        Algorithm::Sha384 => digest::<sha2::Sha384>(reader()?),
        Algorithm::Sha512 => digest::<sha2::Sha512>(reader()?),
        Algorithm::Sha3_224 => digest::<sha3::Sha3_224>(reader()?),
        Algorithm::Sha3_256 => digest::<sha3::Sha3_256>(reader()?),
        Algorithm::Sha3_384 => digest::<sha3::Sha3_384>(reader()?),
        Algorithm::Sha3_512 => digest::<sha3::Sha3_512>(reader()?),
        Algorithm::Blake2b512 => digest::<blake2::Blake2b512>(reader()?),
        Algorithm::Blake2s256 => digest::<blake2::Blake2s256>(reader()?),
    }
}

fn main() -> io::Result<ExitCode> {
    let args = Args::parse();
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
    let results: Vec<_> = args
        .files
        .par_iter()
        .map(|path| hash_file(path, args.algorithm))
        .collect();
    let mut output = io::stdout().lock();
    let mut status = ExitCode::SUCCESS;
    for (path, result) in args.files.iter().zip(results) {
        match result {
            Ok(hash) => writeln!(output, "{hash}  {}", path.display())?,
            Err(error) => {
                eprintln!("{}: {error}", path.display());
                status = ExitCode::FAILURE;
            }
        }
    }
    Ok(status)
}
