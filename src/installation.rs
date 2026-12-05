use std::path::{Path, PathBuf};

pub fn directory() -> PathBuf {
    if let Ok(executable) = std::env::current_exe() {
        if let Some(folder) = executable.parent().filter(|folder| {
            folder.join("scripts/ocr-mobiglas.ps1").is_file()
        }) {
            return folder.to_owned();
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).to_owned()
}
