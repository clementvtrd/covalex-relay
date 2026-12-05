use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::{ffi::OsStrExt, io::AsRawHandle};
use std::path::Path;

type Handle = *mut c_void;

#[derive(Default, PartialEq, Eq)]
#[repr(C)]
pub(super) struct FileId {
    volume: u64,
    id: [u8; 16],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetFileInformationByHandleEx(handle: Handle, class: i32, info: *mut c_void, size: u32) -> i32;
    fn FindFirstChangeNotificationW(path: *const u16, subtree: i32, filter: u32) -> Handle;
    fn FindNextChangeNotification(handle: Handle) -> i32;
    fn FindCloseChangeNotification(handle: Handle) -> i32;
    fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
}

pub(super) fn file_id(file: &File) -> io::Result<FileId> {
    const FILE_ID_INFO: i32 = 18;
    let mut id = FileId::default();
    // The open file owns the handle and id matches the Win32 FILE_ID_INFO layout.
    let result = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FILE_ID_INFO,
            (&mut id as *mut FileId).cast(),
            std::mem::size_of::<FileId>() as u32,
        )
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(id)
}

pub(super) struct DirectoryChanges(Handle);

impl DirectoryChanges {
    pub(super) fn open(directory: &Path) -> io::Result<Self> {
        const FILE_NAME_SIZE_LAST_WRITE: u32 = 0x01 | 0x08 | 0x10;
        let path: Vec<u16> = directory.as_os_str().encode_wide().chain([0]).collect();
        // The path is NUL terminated and remains alive for the call.
        let handle = unsafe { FindFirstChangeNotificationW(path.as_ptr(), 0, FILE_NAME_SIZE_LAST_WRITE) };
        if handle as isize == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(handle))
    }

    pub(super) fn wait(&self, millis: u32) -> io::Result<()> {
        const SIGNALED: u32 = 0;
        const TIMEOUT: u32 = 258;
        // The notification handle stays open for the wait and rearm.
        unsafe {
            match WaitForSingleObject(self.0, millis) {
                TIMEOUT => Ok(()),
                SIGNALED if FindNextChangeNotification(self.0) != 0 => Ok(()),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
}

impl Drop for DirectoryChanges {
    fn drop(&mut self) {
        // This instance owns the notification handle.
        unsafe { FindCloseChangeNotification(self.0) };
    }
}
