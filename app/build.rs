//! Embeds Usul's icon and version in the program file. The icon images come from the same drawing
//! code the tray uses and the version from the same text the log writes. Both go straight into a
//! Windows resource file that the linker accepts as is, so no resource compiler is needed.

use std::path::PathBuf;
use std::{env, fs};

#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;
#[path = "src/version.rs"]
mod version;

/// Sizes Windows picks from for Explorer, the taskbar and the Start menu.
const ICON_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];
const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
/// Resource id of the icon group; Windows shows the lowest one as the file icon.
const GROUP_ID: u16 = 1;
/// MOVEABLE | DISCARDABLE | PURE, as resource compilers mark icons.
const ICON_MEMORY_FLAGS: u16 = 0x1030;
const LANGUAGE_NEUTRAL: u16 = 0;
const BITS_PER_PIXEL: u16 = 32;
const RT_VERSION: u16 = 16;
const VERSION_ID: u16 = 1;
/// MOVEABLE | PURE, as resource compilers mark version information.
const VERSION_MEMORY_FLAGS: u16 = 0x0030;
/// The file properties are written in Turkish, as Unicode text.
const LANGUAGE_TURKISH: u16 = 0x041F;
const CODE_PAGE_UNICODE: u16 = 1200;
const PRODUCT_NAME: &str = "Usul";
const FILE_NAME: &str = "Usul.exe";
/// Kinds of node in the version information: raw bytes or text.
const BINARY: u16 = 0;
const TEXT: u16 = 1;

fn main() {
    for input in ["src/icon.rs", "src/version.rs", "build.rs", "Cargo.toml"] {
        println!("cargo:rerun-if-changed={input}");
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let mut resources = Vec::new();
    // A resource file starts with an empty entry that marks its format.
    push_resource(&mut resources, 0, 0, 0, &[]);
    let mut group = Vec::new();
    for value in [0u16, 1, ICON_SIZES.len() as u16] {
        group.extend_from_slice(&value.to_le_bytes()); // reserved, type 1 = icon, image count
    }
    for (id, size) in (1u16..).zip(ICON_SIZES) {
        let image = dib(&icon::rgba(icon::COLOR_ON, size), size);
        let edge = if size >= 256 { 0 } else { size as u8 }; // 0 means 256
        group.extend_from_slice(&[edge, edge, 0, 0]); // width, height, palette, reserved
        group.extend_from_slice(&1u16.to_le_bytes()); // colour planes
        group.extend_from_slice(&BITS_PER_PIXEL.to_le_bytes());
        group.extend_from_slice(&(image.len() as u32).to_le_bytes());
        group.extend_from_slice(&id.to_le_bytes());
        push_resource(&mut resources, RT_ICON, id, ICON_MEMORY_FLAGS, &image);
    }
    push_resource(
        &mut resources,
        RT_GROUP_ICON,
        GROUP_ID,
        ICON_MEMORY_FLAGS,
        &group,
    );

    push_resource(
        &mut resources,
        RT_VERSION,
        VERSION_ID,
        VERSION_MEMORY_FLAGS,
        &version_info(),
    );

    let path =
        PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("resources.res");
    fs::write(&path, resources).expect("resource file can be written");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

/// Appends one resource with a numeric type and id.
fn push_resource(out: &mut Vec<u8>, kind: u16, id: u16, flags: u16, data: &[u8]) {
    const HEADER_SIZE: u32 = 32;
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&HEADER_SIZE.to_le_bytes());
    for value in [0xFFFF, kind, 0xFFFF, id] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&LANGUAGE_NEUTRAL.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

/// An icon image in the format icon resources use: a bitmap header, BGRA rows from the bottom up
/// and an all-clear 1-bit mask (transparency comes from the alpha channel).
fn dib(rgba: &[u8], size: u32) -> Vec<u8> {
    let mask_row = size.div_ceil(32) as usize * 4;
    let mut out = Vec::new();
    for value in [40, size, size * 2] {
        out.extend_from_slice(&value.to_le_bytes()); // header size, width, height of image + mask
    }
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&BITS_PER_PIXEL.to_le_bytes());
    out.extend_from_slice(&[0; 24]); // no compression, default sizes and palette
    for row in rgba.chunks_exact(size as usize * 4).rev() {
        for [red, green, blue, alpha] in row.as_chunks::<4>().0 {
            out.extend_from_slice(&[*blue, *green, *red, *alpha]);
        }
    }
    out.resize(out.len() + mask_row * size as usize, 0);
    out
}

/// The file version and product details shown in the file's properties.
fn version_info() -> Vec<u8> {
    let number = |text: &str| text.parse::<u32>().expect("version parts are numbers");
    let major = number(env!("CARGO_PKG_VERSION_MAJOR"));
    let minor = number(env!("CARGO_PKG_VERSION_MINOR"));
    let patch = number(env!("CARGO_PKG_VERSION_PATCH"));
    let fixed = [
        0xFEEF_04BD,         // signature
        0x0001_0000,         // structure version
        major << 16 | minor, // file version, high and low halves
        patch << 16,
        major << 16 | minor, // product version
        patch << 16,
        0x3F,        // flags mask
        0,           // flags
        0x0004_0004, // for Windows NT
        1,           // an application
        0,           // no subtype
        0,           // no date
        0,
    ];
    let fixed: Vec<u8> = fixed
        .iter()
        .flat_map(|value: &u32| value.to_le_bytes())
        .collect();

    let text = version::text();
    let strings: Vec<Vec<u8>> = [
        ("FileDescription", PRODUCT_NAME),
        ("FileVersion", text.as_str()),
        ("ProductName", PRODUCT_NAME),
        ("ProductVersion", text.as_str()),
        ("OriginalFilename", FILE_NAME),
    ]
    .iter()
    .map(|(key, value)| {
        let characters = value.encode_utf16().count() as u16 + 1; // with the terminator
        node(key, &utf16(value), characters, TEXT, &[])
    })
    .collect();
    let table_key = format!("{LANGUAGE_TURKISH:04X}{CODE_PAGE_UNICODE:04X}");
    let string_info = node(
        "StringFileInfo",
        &[],
        0,
        TEXT,
        &[node(&table_key, &[], 0, TEXT, &strings)],
    );
    let translation: Vec<u8> = [LANGUAGE_TURKISH, CODE_PAGE_UNICODE]
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let var_info = node(
        "VarFileInfo",
        &[],
        0,
        TEXT,
        &[node(
            "Translation",
            &translation,
            translation.len() as u16,
            BINARY,
            &[],
        )],
    );
    node(
        "VS_VERSION_INFO",
        &fixed,
        fixed.len() as u16,
        BINARY,
        &[string_info, var_info],
    )
}

/// One node of the version information: a header, its name, its value, then its children,
/// each part starting on a 4-byte boundary.
fn node(key: &str, value: &[u8], value_length: u16, kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = vec![0; 6]; // length, value length and kind, filled in below
    out.extend_from_slice(&utf16(key));
    out.resize(out.len().next_multiple_of(4), 0);
    out.extend_from_slice(value);
    for child in children {
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend_from_slice(child);
    }
    let length = out.len() as u16;
    for (index, field) in [length, value_length, kind].into_iter().enumerate() {
        out[index * 2..index * 2 + 2].copy_from_slice(&field.to_le_bytes());
    }
    out
}

/// NUL-terminated UTF-16 bytes.
fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain(Some(0))
        .flat_map(|unit| unit.to_le_bytes())
        .collect()
}
