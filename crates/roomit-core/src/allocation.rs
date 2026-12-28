//! File identity and allocation are sampled together without reading content.
use std::{collections::HashSet, fs, io, path::Path};

#[cfg(windows)]
fn allocated(file: &fs::File, flags: u64) -> Option<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandleEx, FileStandardInfo, FileCompressionInfo,
        FILE_STANDARD_INFO, FILE_COMPRESSION_INFO,
    };
    // Query the same open handle. Sparse disk images can have large holes.
    if flags & (0x200 | 0x800) != 0 {
        let mut info = FILE_COMPRESSION_INFO::default();
        let ok = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileCompressionInfo,
            (&mut info as *mut FILE_COMPRESSION_INFO).cast(), size_of::<FILE_COMPRESSION_INFO>() as u32) };
        if ok == 0 { return None; }
        info.CompressedFileSize.try_into().ok()
    } else {
        let mut info = FILE_STANDARD_INFO::default();
        let ok = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileStandardInfo,
            (&mut info as *mut FILE_STANDARD_INFO).cast(), size_of::<FILE_STANDARD_INFO>() as u32) };
        if ok == 0 { return None; }
        info.AllocationSize.try_into().ok()
    }
}

// Only files with multiple names need a retained identity. Never read contents.
pub fn measure_file(path: &Path, meta: &fs::Metadata, links: &mut HashSet<(u64,u64)>, allocation: bool) -> io::Result<Option<(u64,Option<u64>)>> {
    #[cfg(windows)]
    let (size, count, volume, id, disk) = {
        use std::os::windows::fs::OpenOptionsExt;
        let file = fs::OpenOptions::new().access_mode(0x80).custom_flags(0x00200000).open(path)?;
        let info = winapi_util::file::information(&file)?;
        if info.file_attributes() & (0x400 | 4 | 0x10) != 0 || info.file_size() != meta.len() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "File changed during measurement"));
        }
        (info.file_size(), info.number_of_links(), info.volume_serial_number(), info.file_index(),
            allocation.then(|| allocated(&file, info.file_attributes())).flatten())
    };
    #[cfg(unix)]
    let (size, count, volume, id, disk) = {
        use std::os::unix::fs::MetadataExt;
        let _ = path;
        (meta.len(), meta.nlink(), meta.dev(), meta.ino(), allocation.then(|| meta.blocks().checked_mul(512)).flatten())
    };
    if count > 1 && id == 0 { return Err(io::Error::other("Missing file identity")); }
    Ok((count <= 1 || links.insert((volume, id))).then_some((size,disk)))
}
