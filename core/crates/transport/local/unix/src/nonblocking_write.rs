use crate::{blocking_wait::poll_milliseconds, constants::POLL_DESCRIPTOR_COUNT};
use std::{
    io::{self, Write},
    os::fd::RawFd,
    time::Instant,
};

/// Completes one admitted buffer, advancing only by successful kernel byte counts.
/// The descriptor must stay open and nonblocking throughout the call.
pub fn write_nonblocking_until(
    writer: &mut dyn Write,
    descriptor: RawFd,
    mut bytes: &[u8],
    deadline: Instant,
    mut authorized: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    while !bytes.is_empty() {
        if Instant::now() >= deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        authorized()?;
        match writer.write(bytes) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(count) => bytes = bytes.get(count..).ok_or(io::ErrorKind::InvalidData)?,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                let mut interest = libc::pollfd {
                    fd: descriptor,
                    events: libc::POLLOUT,
                    revents: 0,
                };
                let timeout = poll_milliseconds(Some(deadline))?;
                let result = unsafe { libc::poll(&mut interest, POLL_DESCRIPTOR_COUNT, timeout) };
                if result == 0 {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                if result < 0 {
                    let error = io::Error::last_os_error();
                    if error.kind() != io::ErrorKind::Interrupted {
                        return Err(error);
                    }
                } else if interest.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
                    return Err(io::ErrorKind::BrokenPipe.into());
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}
