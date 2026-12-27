//! Files that several connections write to at once, and the mark of files that came from the internet.

use std::{
    fs::{File, OpenOptions},
    io,
    path::Path,
};

pub fn open(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    // Otherwise Windows fills everything before the first far write with zeros, which takes long for large files.
    #[cfg(windows)]
    unsafe {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::{IO::DeviceIoControl, Ioctl::FSCTL_SET_SPARSE};
        let mut got = 0;
        DeviceIoControl(file.as_raw_handle(), FSCTL_SET_SPARSE, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut got, std::ptr::null_mut());
    }
    Ok(file)
}

#[cfg(unix)]
pub fn write_at(file: &File, data: &[u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, data, at)
}

#[cfg(windows)]
pub fn write_at(file: &File, mut data: &[u8], mut at: u64) -> io::Result<()> {
    while !data.is_empty() {
        let written = std::os::windows::fs::FileExt::seek_write(file, data, at)?;
        if written == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        data = &data[written..];
        at += written as u64;
    }
    Ok(())
}

/// Tells the system that the file came from the internet, so that it checks programs before they run. `source` is left
/// empty for private downloads.
#[cfg(windows)]
pub fn mark(path: &Path, source: &str) {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let source = if source.is_empty() { String::new() } else { format!("HostUrl={source}\r\n") };
    let _ = std::fs::write(stream, format!("[ZoneTransfer]\r\nZoneId=3\r\n{source}"));
}

#[cfg(target_os = "macos")]
pub fn mark(path: &Path, _source: &str) {
    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let value = format!("0083;{time:08x};IngUn Downloader;");
    let _ = std::process::Command::new("/usr/bin/xattr").args(["-w", "com.apple.quarantine", &value]).arg(path).status();
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn mark(_path: &Path, _source: &str) {}

/// Replaces a file in one step, readable only for this user.
pub fn replace(path: &Path, data: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        io::Write::write_all(&mut file, data)?;
        file.sync_all()?;
    }
    std::fs::rename(new, path)
}
