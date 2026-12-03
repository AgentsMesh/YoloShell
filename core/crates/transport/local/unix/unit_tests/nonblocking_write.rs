use super::write_nonblocking_until;
use std::io::{self, Read, Write};
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::time::{Duration, Instant};

const BYTES: usize = 1024 * 1024;
const SHORT_WRITE: usize = 317;
const DEADLINE: Duration = Duration::from_secs(3);
const READER_DELAY: Duration = Duration::from_millis(60);

struct ShortWriter(UnixStream);
impl Write for ShortWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.write(&bytes[..bytes.len().min(SHORT_WRITE)])
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn short_writes_and_a_slow_receiver_preserve_every_byte_once() {
    let (write, mut read) = UnixStream::pair().unwrap();
    write.set_nonblocking(true).unwrap();
    let mut writer = ShortWriter(write);
    let descriptor = writer.0.as_raw_fd();
    let expected = (0..BYTES).map(|i| i as u8).collect::<Vec<_>>();
    let reader = std::thread::spawn(move || {
        std::thread::sleep(READER_DELAY);
        let mut output = Vec::new();
        read.read_to_end(&mut output).unwrap();
        output
    });
    write_nonblocking_until(
        &mut writer,
        descriptor,
        &expected,
        Instant::now() + DEADLINE,
        || Ok(()),
    )
    .unwrap();
    drop(writer);
    assert_eq!(reader.join().unwrap(), expected);
}

#[test]
fn cancellation_after_a_known_partial_write_preserves_only_its_prefix() {
    let (write, mut read) = UnixStream::pair().unwrap();
    let mut writer = ShortWriter(write);
    let descriptor = writer.0.as_raw_fd();
    let mut valid = true;
    let bytes = vec![b'x'; SHORT_WRITE * 2];
    let error = write_nonblocking_until(
        &mut writer,
        descriptor,
        &bytes,
        Instant::now() + DEADLINE,
        || {
            if std::mem::take(&mut valid) {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        },
    )
    .unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    drop(writer);
    let mut output = Vec::new();
    read.read_to_end(&mut output).unwrap();
    assert_eq!(output, bytes[..SHORT_WRITE]);
}
