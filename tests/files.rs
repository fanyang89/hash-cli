use std::{fs, process::Command};

#[test]
fn hashes_abc_and_reports_missing_files() {
    let dir = std::env::temp_dir().join(format!("hash-cli-test-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("sample"), b"abc").unwrap();
    for (args, digest) in [
        (
            &[][..],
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
        (
            &["-a", "sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_hash-cli"))
            .current_dir(&dir)
            .args(args)
            .args(["missing", "sample"])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1));
        let algorithm = args.last().copied().unwrap_or("blake3");
        assert_eq!(
            output.stdout,
            format!("{algorithm}:{digest}  sample\n").as_bytes()
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("missing"));
    }
    fs::remove_file(dir.join("sample")).unwrap();
    fs::remove_dir(dir).unwrap();
}
