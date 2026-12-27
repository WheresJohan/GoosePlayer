//! Which disk a folder is on. Windows can give the drive letter of a tracked
//! folder to another disk, and a path alone does not show that.

use std::path::Path;

/// The serial number of the file system that holds an open folder. It stays the
/// same over restarts, other drive letters and other USB ports; formatting
/// changes it. `None` when the folder does not open or its disk has no lasting
/// number: a network share, or a virtual drive that Windows' mount manager does
/// not know, because such a drive can get a new number at every mount.
#[cfg(windows)]
pub fn id(folder: &Path) -> Option<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, GetVolumeInformationByHandleW, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_READ_ATTRIBUTES, VOLUME_NAME_GUID,
    };
    if folder.to_string_lossy().replace('/', "\\").starts_with("\\\\") {
        return None;
    }
    // The open folder, not its drive letter, so a disk that is mounted in a
    // folder is recognised too.
    let open = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(folder)
        .ok()?;
    let handle = HANDLE(open.as_raw_handle());
    // A result longer than the buffer is an answer too; 0 is the failure.
    if unsafe { GetFinalPathNameByHandleW(handle, &mut [0u16; 64], VOLUME_NAME_GUID) } == 0 {
        return None;
    }
    let mut serial = 0u32;
    unsafe { GetVolumeInformationByHandleW(handle, None, Some(&mut serial), None, None, None) }
        .ok()?;
    (serial != 0).then(|| format!("{serial:08x}"))
}

#[cfg(not(windows))]
pub fn id(_folder: &Path) -> Option<String> {
    None
}
