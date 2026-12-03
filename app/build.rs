//! Embeds Usul's icon as the program's file icon. The images come from the same drawing code the
//! tray uses, written straight into a Windows resource file that the linker accepts as is, so no
//! resource compiler or image files are needed.

use std::path::PathBuf;
use std::{env, fs};

#[path = "src/icon.rs"]
#[allow(dead_code)]
mod icon;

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

fn main() {
    println!("cargo:rerun-if-changed=src/icon.rs");
    println!("cargo:rerun-if-changed=build.rs");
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

    let path = PathBuf::from(env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("icon.res");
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
