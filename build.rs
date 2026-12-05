use std::{env, fs, path::PathBuf};

const ICON: &str = "assets/covalex-relay.ico";
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() {
    println!("cargo:rerun-if-changed={ICON}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let (machine, rva_relocation) = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86_64") => (0x8664, 3),
        Ok("x86") => (0x014c, 7),
        Ok("aarch64") => (0xaa64, 2),
        _ => return,
    };
    let ico = fs::read(ICON).expect("read Covalex Relay icon");
    let (resources, relocations) = icon_resources(&ico);
    let object = coff_object(&resources, &relocations, machine, rva_relocation);
    let path = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output directory")).join("app-icon.obj");
    fs::write(&path, object).expect("write Windows icon resource");
    println!("cargo:rustc-link-arg-bin=covalex-relay={}", path.display());
}

// The group directory is the ICO directory with image offsets replaced by RT_ICON IDs.
fn icon_resources(ico: &[u8]) -> (Vec<u8>, Vec<u32>) {
    assert_eq!(&ico[..4], &[0, 0, 1, 0], "expected an ICO file");
    let count = u16::from_le_bytes(ico[4..6].try_into().unwrap());
    let mut group = ico[..6].to_vec();
    let mut images = Vec::new();
    for (index, entry) in ico[6..6 + 16 * usize::from(count)].chunks_exact(16).enumerate() {
        let length = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&((index + 1) as u16).to_le_bytes());
        images.push(&ico[offset..offset + length]);
    }
    let mut data = Vec::new();
    let root = directory(&mut data, &[RT_ICON, RT_GROUP_ICON]);
    let image_ids: Vec<_> = (1..=count).collect();
    let icons = directory(&mut data, &image_ids);
    let groups = directory(&mut data, &[1]);
    child(&mut data, root, 0, icons, true);
    child(&mut data, root, 1, groups, true);
    let mut relocations = Vec::new();
    for (parent, index, image) in images.into_iter().enumerate()
        .map(|(index, image)| (icons, index, image))
        .chain([(groups, 0, group.as_slice())])
    {
        let languages = directory(&mut data, &[0]);
        child(&mut data, parent, index, languages, true);
        let entry = data.len();
        child(&mut data, languages, 0, entry, false);
        relocations.push(entry as u32);
        data.extend_from_slice(&((entry + 16) as u32).to_le_bytes());
        data.extend_from_slice(&(image.len() as u32).to_le_bytes());
        data.extend_from_slice(&[0; 8]); // Code page and reserved field.
        data.extend_from_slice(image);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    (data, relocations)
}

fn directory(data: &mut Vec<u8>, ids: &[u16]) -> usize {
    let start = data.len();
    data.extend_from_slice(&[0; 14]);
    data.extend_from_slice(&(ids.len() as u16).to_le_bytes());
    for &id in ids {
        data.extend_from_slice(&u32::from(id).to_le_bytes());
        data.extend_from_slice(&[0; 4]);
    }
    start
}

fn child(data: &mut [u8], directory: usize, index: usize, offset: usize, is_directory: bool) {
    let slot = directory + 16 + 8 * index + 4;
    let pointer = offset as u32 | if is_directory { 0x8000_0000 } else { 0 };
    data[slot..slot + 4].copy_from_slice(&pointer.to_le_bytes());
}

// A single COFF resource section keeps the icon build independent of an SDK or windres.
fn coff_object(data: &[u8], relocations: &[u32], machine: u16, rva_relocation: u16) -> Vec<u8> {
    const DATA_OFFSET: u32 = 20 + 40; // File header and one section header.
    let relocation_offset = DATA_OFFSET + data.len() as u32;
    let symbol_offset = relocation_offset + relocations.len() as u32 * 10;
    let mut object = Vec::new();
    object.extend_from_slice(&machine.to_le_bytes());
    object.extend_from_slice(&1u16.to_le_bytes()); // One section.
    object.extend_from_slice(&0u32.to_le_bytes()); // Timestamp.
    object.extend_from_slice(&symbol_offset.to_le_bytes());
    object.extend_from_slice(&1u32.to_le_bytes()); // One symbol.
    object.extend_from_slice(&[0; 4]); // No optional header or flags.

    object.extend_from_slice(b".rsrc\0\0\0");
    object.extend_from_slice(&[0; 8]); // Virtual address and size are assigned by the linker.
    object.extend_from_slice(&(data.len() as u32).to_le_bytes());
    object.extend_from_slice(&DATA_OFFSET.to_le_bytes());
    object.extend_from_slice(&relocation_offset.to_le_bytes());
    object.extend_from_slice(&0u32.to_le_bytes()); // No line number table.
    object.extend_from_slice(&(relocations.len() as u16).to_le_bytes());
    object.extend_from_slice(&0u16.to_le_bytes());
    object.extend_from_slice(&0x4030_0040u32.to_le_bytes()); // Read-only, initialized and 4-byte aligned.
    object.extend_from_slice(data);
    for &offset in relocations {
        object.extend_from_slice(&offset.to_le_bytes());
        object.extend_from_slice(&0u32.to_le_bytes()); // Relocate against the start of .rsrc.
        object.extend_from_slice(&rva_relocation.to_le_bytes());
    }
    object.extend_from_slice(b".rsrc\0\0\0");
    object.extend_from_slice(&0u32.to_le_bytes());
    object.extend_from_slice(&1u16.to_le_bytes());
    object.extend_from_slice(&0u16.to_le_bytes());
    object.extend_from_slice(&[3, 0]); // Static symbol, no auxiliary records.
    object.extend_from_slice(&4u32.to_le_bytes()); // Empty string table.
    object
}
