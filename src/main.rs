use std::fs::File;
use std::io::{self, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, ValueEnum};
use rayon::prelude::*;
use sha2::{Digest, Sha256};
use xxhash_rust::xxh3::Xxh3;

#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: tikv_jemallocator::Jemalloc = tikv_jemallocator::Jemalloc;

#[derive(Clone, Copy, ValueEnum)]
enum Algorithm {
    Blake3,
    /// XXH3-64 (non-cryptographic).
    Xxh3,
    Sha256,
}

#[derive(Parser)]
#[command(
    version,
    about = "Hash files in parallel, printing results in argument order"
)]
struct Args {
    #[arg(short, long, value_enum, default_value = "blake3")]
    algorithm: Algorithm,
    #[arg(required = true)]
    files: Vec<PathBuf>,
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
        Algorithm::Sha256 => {
            let mut hasher = Sha256::new();
            io::copy(&mut reader()?, &mut hasher)?;
            Ok(format!("{:x}", hasher.finalize()))
        }
    }
}

fn main() -> io::Result<ExitCode> {
    let args = Args::parse();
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
