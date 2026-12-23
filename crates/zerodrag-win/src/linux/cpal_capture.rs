//! Run the bundled worker from an anonymous descriptor, never from PATH or /tmp.
use std::{
    fs::File,
    io::{self, Write},
    os::fd::{AsRawFd, FromRawFd},
    process::Command,
    sync::OnceLock,
};

fn worker() -> io::Result<File> {
    // SAFETY: constant NUL-terminated name, returned descriptor owned solely by File.
    let fd = unsafe {
        libc::memfd_create(
            c"zerodrag-cpal".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_fd(fd) };
    file.write_all(include_bytes!(env!("ZERODRAG_AUDIO_BIN")))?;
    let seals = libc::F_SEAL_WRITE | libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
    if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, seals) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}
pub(crate) fn command() -> io::Result<Command> {
    static BIN: OnceLock<io::Result<File>> = OnceLock::new();
    let file = BIN
        .get_or_init(worker)
        .as_ref()
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok(Command::new(format!("/proc/self/fd/{}", file.as_raw_fd())))
}
