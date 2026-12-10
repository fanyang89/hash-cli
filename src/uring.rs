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
