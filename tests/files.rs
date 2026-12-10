use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir()
            .join(format!("hash-cli-int-test-{}-{id}", std::process::id()));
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

const ABC_VECTORS: &[(&[&str], &str)] = &[
    (
        &[],
        "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
    ),
    (&["-a", "xxh3"], "78af5f94892f3950"),
    (&["-a", "crc32"], "352441c2"),
    (&["-a", "md5"], "900150983cd24fb0d6963f7d28e17f72"),
    (&["-a", "sha1"], "a9993e364706816aba3e25717850c26c9cd0d89d"),
    (
        &["-a", "sha224"],
        "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7",
    ),
    (
        &["-a", "sha256"],
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    ),
    (
        &["-a", "sha384"],
        "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7",
    ),
    (
        &["-a", "sha512"],
        "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f",
    ),
    (
        &["-a", "sha3-224"],
        "e642824c3f8cf24ad09234ee7d3c766fc9a3a5168d0c94ad73b46fdf",
    ),
    (
        &["-a", "sha3-256"],
        "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532",
    ),
    (
        &["-a", "sha3-384"],
        "ec01498288516fc926459f58e2c6ad8df9b473cb0fc08c2596da7cf0e49be4b298d88cea927ac7f539f1edf228376d25",
    ),
    (
        &["-a", "sha3-512"],
        "b751850b1a57168a5693cd924b6b096e08f621827444f70d884f5d0240d2712e10e116e9192af3c91a7ec57647e3934057340b4cf408d5a56592f8274eec53f0",
    ),
    (
        &["-a", "blake2b-512"],
        "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923",
    ),
    (
        &["-a", "blake2s-256"],
        "508c5e8c327c14e2e1a72ba34eeb452f37458b209ed63a294d999b4c86675982",
    ),
];

const EMPTY_VECTORS: &[(&[&str], &str)] = &[
    (
        &[],
        "af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262",
    ),
    (&["-a", "xxh3"], "2d06800538d394c2"),
    (&["-a", "crc32"], "00000000"),
    (&["-a", "md5"], "d41d8cd98f00b204e9800998ecf8427e"),
    (&["-a", "sha1"], "da39a3ee5e6b4b0d3255bfef95601890afd80709"),
    (
        &["-a", "sha224"],
        "d14a028c2a3a2bc9476102bb288234c415a2b01f828ea62ac5b3e42f",
    ),
    (
        &["-a", "sha256"],
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
    ),
    (
        &["-a", "sha384"],
        "38b060a751ac96384cd9327eb1b1e36a21fdb71114be07434c0cc7bf63f6e1da274edebfe76f65fbd51ad2f14898b95b",
    ),
    (
        &["-a", "sha512"],
        "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
    ),
    (
        &["-a", "sha3-224"],
        "6b4e03423667dbb73b6e15454f0eb1abd4597f9a1b078e3f5b5a6bc7",
    ),
    (
        &["-a", "sha3-256"],
        "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a",
    ),
    (
        &["-a", "sha3-384"],
        "0c63a75b845e4f7d01107d852e4c2485c51a50aaaa94fc61995e71bbee983a2ac3713831264adb47fb6bd1e058d5f004",
    ),
    (
        &["-a", "sha3-512"],
        "a69f73cca23a9ac5c8b567dc185a756e97c982164fe25859e0d1dcc1475c80a615b2123af1f5f94c11e3e9402c3ac558f500199d95b6d3e301758586281dcd26",
    ),
    (
        &["-a", "blake2b-512"],
        "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce",
    ),
    (
        &["-a", "blake2s-256"],
        "69217a3079908094e11121d042354a7c1f55b6482ca1a51e1b250dfd1ed0eef9",
    ),
];

#[test]
fn hashes_abc_for_all_algorithms_succeeds() {
    let dir = TempDir::new();
    dir.write("sample", b"abc");
    for &(args, digest) in ABC_VECTORS {
        let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
            .current_dir(&dir.0)
            .args(args)
            .arg("sample")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        let algorithm = args.last().copied().unwrap_or("blake3");
        assert_eq!(
            output.stdout,
            format!("{algorithm}:{digest}  sample\n").as_bytes()
        );
    }
}

#[test]
fn hashes_empty_file_for_all_algorithms() {
    let dir = TempDir::new();
    dir.write("empty", b"");
    for &(args, digest) in EMPTY_VECTORS {
        let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
            .current_dir(&dir.0)
            .args(args)
            .arg("empty")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert!(output.stderr.is_empty());
        let algorithm = args.last().copied().unwrap_or("blake3");
        assert_eq!(
            output.stdout,
            format!("{algorithm}:{digest}  empty\n").as_bytes()
        );
    }
}

#[test]
fn preserves_argument_order_across_multiple_and_duplicate_files() {
    let dir = TempDir::new();
    let large = vec![b'x'; 300 * 1024];
    dir.write("zeta", b"abc");
    dir.write("alpha", b"");
    dir.write("mid", &large);

    let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
        .current_dir(&dir.0)
        .args(["-j", "4", "-a", "sha256", "zeta", "alpha", "mid", "zeta"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());

    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 4);
    assert_eq!(
        lines[0],
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  zeta"
    );
    assert_eq!(
        lines[1],
        "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  alpha"
    );
    assert!(lines[2].starts_with("sha256:") && lines[2].ends_with("  mid"));
    assert_eq!(lines[3], lines[0]);
}

#[test]
fn reports_missing_files_and_directories_while_hashing_valid_files() {
    let dir = TempDir::new();
    dir.write("sample", b"abc");
    dir.write("empty", b"");
    fs::create_dir(dir.0.join("subdir")).unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
        .current_dir(&dir.0)
        .args(["-a", "sha256", "missing", "sample", "subdir", "empty"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        concat!(
            "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  sample\n",
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  empty\n",
        )
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("missing"));
    assert!(stderr.contains("subdir"));
}

#[test]
fn respects_jobs_flag_and_rayon_num_threads() {
    let dir = TempDir::new();
    dir.write("sample", b"abc");
    let expected =
        b"blake3:6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85  sample\n";

    for args in [&["-j", "1", "sample"][..], &["-j", "2", "sample"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
            .current_dir(&dir.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, expected);
    }

    for env_val in ["2", "0", "invalid"] {
        let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
            .current_dir(&dir.0)
            .env("RAYON_NUM_THREADS", env_val)
            .arg("sample")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0));
        assert_eq!(output.stdout, expected);
    }
}

#[test]
fn rejects_invalid_cli_arguments() {
    for args in [&[][..], &["-a", "nope", "sample"][..], &["-j", "0", "sample"][..]] {
        let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(!output.stderr.is_empty());
    }
}
