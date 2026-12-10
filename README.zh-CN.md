# hash-cli

[English](README.md) | 简体中文

`hash-cli` 是一个使用 Rust（2024 edition）编写的命令行文件哈希计算工具，支持并发处理多个文件，并按命令行参数顺序将结果输出到 `stdout`。

## 功能特性

- **并发文件哈希**：通过 `rayon` 线程池并发处理多个输入文件，并按输入参数顺序输出结果。
- **支持 15 种哈希与校验算法**：默认使用 `blake3`（通过 `blake3` 的 `rayon` 特性支持单文件内多线程并行计算），同时支持 `xxh3`、`crc32`、`md5`、`sha1`、SHA-2、SHA-3 与 BLAKE2 系列算法。
- **基于系统资源的线程数估算**：未指定 `-j` 和 `RAYON_NUM_THREADS` 时，根据可用 CPU 并发数自动选择工作线程数；在 Linux 上还会结合 1 分钟 CPU 负载以及可用内存与 cgroup 限额向下调整。
- **可选的 Linux `io_uring` 读取**：在 Linux 平台支持通过 `--uring` 启用 `io_uring`，对所有算法以 4 MiB 双缓冲方式将文件读取与哈希计算重叠执行。
- **交互式进度条**：在连接到 TTY 时通过 `indicatif` 为每个文件显示进度条并在完成后清除（支持识别常规文件与 Linux 块设备大小）；在非交互环境中自动隐藏。
- **musl 内存分配器支持**：针对 `musl` 目标构建时，自动将 `tikv-jemallocator`（`jemalloc`）配置为全局内存分配器。

## 构建与安装

需要支持 Rust 2024 edition 的 Rust 工具链。

```bash
# 构建 Release 可执行文件（产物位于 target/release/hash-cli）
cargo build --release

# 或直接安装到 Cargo 的 bin 目录
cargo install --path .
```

## 使用方法

```text
hash-cli [OPTIONS] <FILES>...
```

### 使用示例

使用默认的 `blake3` 算法计算文件哈希：

```bash
hash-cli file1.bin file2.bin
```

指定其他算法（例如 `sha256`）：

```bash
hash-cli -a sha256 sample
```

输出示例（文件 `sample` 的内容为 `abc`）：

```text
blake3:6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85  sample
sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  sample
```

指定工作线程数：

```bash
hash-cli -j 4 *.iso
```

在 Linux 上使用 `io_uring` 读取文件：

```bash
hash-cli --uring -a blake3 large.img
```

## 命令行选项

| 选项 | 说明 | 默认值 |
| --- | --- | --- |
| `<FILES>...` | 一个或多个输入文件路径（必填） | — |
| `-a`, `--algorithm <ALGORITHM>` | 哈希或校验算法 | `blake3` |
| `-j`, `--jobs <N>` | 工作线程数（正整数） | `RAYON_NUM_THREADS`，否则自动估算 |
| `--uring` | 使用 Linux `io_uring` 读取输入（仅限 Linux） | 关闭 |
| `-h`, `--help` | 打印帮助信息（`-h` 输出简明摘要） | — |
| `-V`, `--version` | 打印版本信息（`0.1.0`） | — |

## 支持的算法

| 算法名 | 算法 / 变体 | 摘要长度 | 说明 |
| --- | --- | --- | --- |
| `blake3` | BLAKE3 | 256 位（64 个十六进制字符） | 默认算法；支持单文件多线程计算 |
| `xxh3` | XXH3-64 | 64 位（16 个十六进制字符） | 非加密哈希 |
| `crc32` | IEEE CRC-32 | 32 位（8 个十六进制字符） | 非加密校验和 |
| `md5` | MD5 | 128 位（32 个十六进制字符） | 传统摘要算法 |
| `sha1` | SHA-1 | 160 位（40 个十六进制字符） | 传统摘要算法 |
| `sha224` | SHA-224 | 224 位（56 个十六进制字符） | SHA-2 系列 |
| `sha256` | SHA-256 | 256 位（64 个十六进制字符） | SHA-2 系列 |
| `sha384` | SHA-384 | 384 位（96 个十六进制字符） | SHA-2 系列 |
| `sha512` | SHA-512 | 512 位（128 个十六进制字符） | SHA-2 系列 |
| `sha3-224` | SHA3-224 | 224 位（56 个十六进制字符） | SHA-3 系列 |
| `sha3-256` | SHA3-256 | 256 位（64 个十六进制字符） | SHA-3 系列 |
| `sha3-384` | SHA3-384 | 384 位（96 个十六进制字符） | SHA-3 系列 |
| `sha3-512` | SHA3-512 | 512 位（128 个十六进制字符） | SHA-3 系列 |
| `blake2b-512` | BLAKE2b-512 | 512 位（128 个十六进制字符） | BLAKE2 系列 |
| `blake2s-256` | BLAKE2s-256 | 256 位（64 个十六进制字符） | BLAKE2 系列 |

## 输出格式与退出码

- **输出格式**：每个成功读取的文件按命令行参数顺序向 `stdout` 输出一行小写十六进制结果：

  ```text
  <algorithm>:<hex>  <path>
  ```

  `<hex>` 与 `<path>` 之间为两个半角空格。

- **错误处理与退出码**：
  - 全部文件均计算成功时，退出码为 `0`。
  - 某个文件无法打开或读取失败时，向 `stderr` 输出 `<path>: <error>`，程序会继续处理其余文件并按参数顺序输出成功结果，最终退出码为 `1`。
- **进度条行为**：在 TTY 环境下通过 `indicatif` 为每个文件显示进度条并在完成后清除。对于可获取大小的常规文件或 Linux 块设备，会显示百分比、已处理/总字节数、速率与预估剩余时间（ETA）；当输入大小未知时，显示已处理字节数、速率与 `ETA --`。非交互环境下不显示进度条。

## 并发与 I/O 策略

- **线程数确定顺序**：优先采用 `-j` / `--jobs`，其次读取环境变量 `RAYON_NUM_THREADS`，均未设置时自动估算。
- **自动估算策略**：以 `std::thread::available_parallelism()` 为基准；在 Linux 上会读取宿主机 1 分钟平均负载（`/proc/loadavg` 与 `/proc/stat`）以及可用内存（`/proc/meminfo` 的 `MemAvailable` 与各级祖先 cgroup v2 的 `memory.max` / `memory.current`，按每个工作线程预留 32 MiB 内存余量计算）进行限制。对于非 `blake3` 算法，线程数还会以输入文件数量为上限；所有情况下至少保留 1 个线程。
- **I/O 读取路径**：
  - **默认 `blake3`**：采用 4 MiB 分块双缓冲读取，在多于 1 个工作线程时将文件读取与 `blake3` `rayon` 哈希计算重叠执行；在 Linux 上会调用 `fadvise` 设置顺序读取提示。
  - **默认其他算法**：通过 `BufReader` 顺序读取，缓冲区大小为 256 KiB。
  - **`--uring`（仅限 Linux）**：通过 `tokio-uring` 对所有支持算法执行 4 MiB 异步双缓冲读取，并与哈希计算重叠执行。

## 测试

```bash
cargo test
```
