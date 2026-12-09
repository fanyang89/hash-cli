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
        assert_eq!(output.stdout, format!("{digest}  sample\n").as_bytes());
        assert!(String::from_utf8_lossy(&output.stderr).contains("missing"));
    }
    fs::remove_file(dir.join("sample")).unwrap();
    fs::remove_dir(dir).unwrap();
}
