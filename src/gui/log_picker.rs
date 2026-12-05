use std::{ffi::OsString, io, mem::size_of, os::windows::ffi::OsStringExt, path::PathBuf};

const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_EXPLORER: u32 = 0x0008_0000;

#[repr(C)]
#[derive(Default)]
struct OpenFileName {
    size: u32,
    owner: usize,
    instance: usize,
    filter: *const u16,
    custom_filter: *mut u16,
    custom_filter_capacity: u32,
    filter_index: u32,
    file: *mut u16,
    file_capacity: u32,
    file_title: *mut u16,
    file_title_capacity: u32,
    initial_directory: *const u16,
    title: *const u16,
    flags: u32,
    file_offset: u16,
    extension_offset: u16,
    default_extension: *const u16,
    custom_data: isize,
    hook: usize,
    template_name: *const u16,
    reserved: usize,
    reserved_value: u32,
    extended_flags: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(dialog: *mut OpenFileName) -> i32;
    fn CommDlgExtendedError() -> u32;
}

pub(in crate::gui) fn pick() -> io::Result<Option<PathBuf>> {
    let title = super::controls::wide("Covalex Relay — Sélectionner Game.log");
    let filter = super::controls::wide("Journal Star Citizen (Game.log)\0Game.log\0Journaux (*.log)\0*.log\0Tous les fichiers\0*.*\0");
    let mut file = vec![0u16; 32_768];
    let mut dialog = OpenFileName {
        size: size_of::<OpenFileName>() as u32,
        filter: filter.as_ptr(),
        filter_index: 1,
        file: file.as_mut_ptr(),
        file_capacity: file.len() as u32,
        title: title.as_ptr(),
        flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } != 0 {
        let length = file.iter().position(|&unit| unit == 0).unwrap_or(file.len());
        return Ok(Some(PathBuf::from(OsString::from_wide(&file[..length]))));
    }
    match unsafe { CommDlgExtendedError() } {
        0 => Ok(None),
        code => Err(io::Error::other(format!("Sélecteur de journal indisponible (0x{code:04X})"))),
    }
}
