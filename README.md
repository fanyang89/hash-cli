# hash-cli

English | [简体中文](README.zh-CN.md)

`hash-cli` is a command-line tool written in Rust (2024 edition) for hashing one or more files in parallel and printing digests to `stdout` in input argument order.

## Features

- **Parallel file hashing**: Hashes multiple files concurrently using a `rayon` thread pool and outputs results in the exact order given on the command line.
- **15 hash and checksum algorithms**: Defaults to `blake3` (with multi-threaded intra-file hashing via `blake3`'s `rayon` feature) and supports `xxh3`, `crc32`, `md5`, `sha1`, SHA-2, SHA-3, and BLAKE2 variants.
- **Resource-aware thread sizing**: Automatically selects worker thread counts based on available CPU parallelism, plus Linux 1-minute CPU load and available memory/cgroup limits when `-j` and `RAYON_NUM_THREADS` are unset.
- **Optional Linux `io_uring` I/O**: Supports `--uring` on Linux to overlap 4 MiB asynchronous `io_uring` reads with hashing across all algorithms.
- **Interactive progress display**: Renders per-file progress bars on TTYs (including size detection for regular files and Linux block devices) and clears them upon completion; hidden when output is non-interactive.
- **musl allocator support**: Automatically configures `tikv-jemallocator` (`jemalloc`) as the global allocator when targeting `musl`.

## Build and Install

Requires a Rust toolchain that supports the Rust 2024 edition.

```bash
# Build release binary (outputs to target/release/hash-cli)
cargo build --release

# Or install directly into Cargo's bin directory
cargo install --path .
```

## Usage

```text
hash-cli [OPTIONS] <FILES>...
```

### Examples

Hash files with the default `blake3` algorithm:

```bash
hash-cli file1.bin file2.bin
```

Select another algorithm (for example, `sha256`):

```bash
hash-cli -a sha256 sample
```

Example output (for a file `sample` containing `abc`):

```text
blake3:6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85  sample
sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  sample
```

Specify the number of worker threads:

```bash
hash-cli -j 4 *.iso
```

Use Linux `io_uring` for file reads (Linux only):

```bash
hash-cli --uring -a blake3 large.img
```

## CLI Options

| Option | Description | Default |
| --- | --- | --- |
| `<FILES>...` | One or more input file paths (required) | — |
| `-a`, `--algorithm <ALGORITHM>` | Hash or checksum algorithm | `blake3` |
| `-j`, `--jobs <N>` | Worker thread count (positive integer) | `RAYON_NUM_THREADS`, or auto-detected |
| `--uring` | Read inputs using Linux `io_uring` (Linux only) | Disabled |
| `-h`, `--help` | Print help (`-h` for summary) | — |
| `-V`, `--version` | Print version (`0.1.0`) | — |

## Supported Algorithms

| Name | Algorithm / Variant | Digest Width | Notes |
| --- | --- | --- | --- |
| `blake3` | BLAKE3 | 256-bit (64 hex chars) | Default; multi-threaded intra-file hashing |
| `xxh3` | XXH3-64 | 64-bit (16 hex chars) | Non-cryptographic |
| `crc32` | IEEE CRC-32 | 32-bit (8 hex chars) | Non-cryptographic checksum |
| `md5` | MD5 | 128-bit (32 hex chars) | Legacy digest |
| `sha1` | SHA-1 | 160-bit (40 hex chars) | Legacy digest |
| `sha224` | SHA-224 | 224-bit (56 hex chars) | SHA-2 family |
| `sha256` | SHA-256 | 256-bit (64 hex chars) | SHA-2 family |
| `sha384` | SHA-384 | 384-bit (96 hex chars) | SHA-2 family |
| `sha512` | SHA-512 | 512-bit (128 hex chars) | SHA-2 family |
| `sha3-224` | SHA3-224 | 224-bit (56 hex chars) | SHA-3 family |
| `sha3-256` | SHA3-256 | 256-bit (64 hex chars) | SHA-3 family |
| `sha3-384` | SHA3-384 | 384-bit (96 hex chars) | SHA-3 family |
| `sha3-512` | SHA3-512 | 512-bit (128 hex chars) | SHA-3 family |
| `blake2b-512` | BLAKE2b-512 | 512-bit (128 hex chars) | BLAKE2 family |
| `blake2s-256` | BLAKE2s-256 | 256-bit (64 hex chars) | BLAKE2 family |

## Output Format and Exit Codes

- **Output format**: Each succeeded file prints one line to `stdout` in argument order using lowercase hexadecimal:

  ```text
  <algorithm>:<hex>  <path>
  ```

  Note the two spaces between `<hex>` and `<path>`.

- **Error handling and exit codes**:
  - If all files are hashed successfully, `hash-cli` exits with status `0`.
  - If opening or reading a file fails, `hash-cli` prints `<path>: <error>` to `stderr`, continues processing the remaining files, prints successful results in argument order, and exits with status `1`.
- **Progress bars**: When attached to a TTY, `hash-cli` renders per-file progress bars via `indicatif` and clears them when finished. For regular files and Linux block devices whose size can be determined, it displays percentage, transferred/total bytes, throughput, and ETA; when input size is unknown, it displays transferred bytes, throughput, and `ETA --`. Progress output is hidden when non-interactive.

## Concurrency and I/O Behavior

- **Worker thread resolution**: Precedence is `-j` / `--jobs`, then the `RAYON_NUM_THREADS` environment variable, then automatic sizing.
- **Automatic thread sizing**: Starts from `std::thread::available_parallelism()`. On Linux, it scales down according to 1-minute host CPU load (`/proc/loadavg` and `/proc/stat`) and available memory (`MemAvailable` in `/proc/meminfo` and cgroup v2 `memory.max` / `memory.current` across ancestor cgroups, budgeting 32 MiB per worker). For algorithms other than `blake3`, worker threads are capped at the number of input files; at least 1 thread is always used.
- **I/O paths**:
  - **Default `blake3`**: Reads in 4 MiB blocks with double-buffering (overlapping file reads with `blake3` `rayon` hashing when more than 1 worker thread is active), and applies `fadvise` sequential advice on Linux.
  - **Default other algorithms**: Reads sequentially via `BufReader` with a 256 KiB buffer.
  - **`--uring` (Linux only)**: Uses `tokio-uring` to perform 4 MiB double-buffered asynchronous reads overlapped with hashing for all supported algorithms.

## Testing

```bash
cargo test
```
