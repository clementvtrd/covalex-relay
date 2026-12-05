use std::{fs, io, num::NonZeroU32};

fn settings_path() -> std::path::PathBuf {
    std::env::var_os("STAR_CITIZEN_HAULING_CAPACITY").map_or_else(
        || star_citizen_hauling::installation::directory().join(".dev/soute-scu.txt"),
        std::path::PathBuf::from,
    )
}

pub(crate) fn load() -> Option<NonZeroU32> {
    fs::read_to_string(settings_path()).ok()?.trim().parse().ok()
}

pub(crate) fn save(capacity: Option<NonZeroU32>) -> io::Result<()> {
    let path = settings_path();
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    fs::write(path, capacity.map(|value| value.to_string()).unwrap_or_default())
}
