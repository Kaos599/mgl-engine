//! Publication and positional I/O on Windows. Keep directory-relative
//! recovery of legacy Android entries disabled on Windows.
use std::{
    fs::File,
    io,
    os::windows::{ffi::OsStrExt, fs::FileExt, io::AsRawHandle},
    path::Path,
};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetFileInformationByHandle, MoveFileExW, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_REPARSE_POINT,
};

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut s: Vec<_> = path.as_os_str().encode_wide().collect();
    if s.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    s.push(0);
    Ok(s)
}

pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (a, b) = (wide(from)?, wide(to)?);
    // SAFETY: both wide paths remain NUL-terminated through the call. Zero
    // flags refuses both destination replacement and cross-volume copy.
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(crate) fn rename_no_replace_noted(from: &Path, to: &Path, _: impl FnOnce()) -> io::Result<()> {
    rename_no_replace(from, to)
}
pub(crate) fn rename_no_replace_at(
    a: Option<&File>,
    from: &Path,
    b: Option<&File>,
    to: &Path,
) -> io::Result<()> {
    if a.is_some() || b.is_some() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    rename_no_replace(from, to)
}

pub(crate) fn hard_link(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::hard_link(from, to)
}
pub(crate) fn is_reserved(_: &Path) -> bool {
    false
}

pub(crate) fn identity(f: &File) -> io::Result<(u64, u64)> {
    if !f.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: f owns the handle throughout this call and info is writable.
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((
        info.dwVolumeSerialNumber.into(),
        u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
    ))
}
pub(crate) fn space(path: &Path) -> Option<crate::http_dl::rules::Space> {
    let path = wide(path.ancestors().find(|p| p.exists())?).ok()?;
    let (mut free, mut total) = (0, 0);
    // SAFETY: the path is NUL-terminated, the two outputs are writable, and
    // the optional total-free output may be null.
    let ok =
        unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (ok != 0).then_some(crate::http_dl::rules::Space { free, total })
}

pub(crate) trait ExactRead {
    fn read_exact_at(&self, bytes: &mut [u8], at: u64) -> io::Result<()>;
}
impl ExactRead for File {
    fn read_exact_at(&self, mut bytes: &mut [u8], mut at: u64) -> io::Result<()> {
        while !bytes.is_empty() {
            let n = self.seek_read(bytes, at)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            at += n as u64;
            bytes = &mut bytes[n..];
        }
        Ok(())
    }
}
