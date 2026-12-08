// Copyright 2025 The Oikome Authors
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Draws the app icon (`icons/icon.png`, and `icons/icon.ico` for Windows;
//! neither kept in git) before Tauri reads its configuration, then runs
//! `tauri-build`.

#[path = "src/glyph.rs"]
mod glyph;

const ICON_SIZE: usize = 512;

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (0_u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1_u32;
    let mut b = 0_u32;
    for byte in bytes {
        a = (a + u32::from(*byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    let length = u32::try_from(data.len()).expect("a PNG chunk under 4 GiB");
    png.extend_from_slice(&length.to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    let mut checked = kind.to_vec();
    checked.extend_from_slice(data);
    png.extend_from_slice(&crc32(&checked).to_be_bytes());
}

/// An RGBA PNG, its zlib stream in stored (uncompressed) deflate blocks: the
/// bundler compresses the icon it makes from it.
fn png(rgba: &[u8], size: usize) -> Vec<u8> {
    let mut rows = Vec::with_capacity(rgba.len() + size);
    for row in rgba.chunks(size * 4) {
        rows.push(0);
        rows.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = rows.chunks(usize::from(u16::MAX)).collect();
    for (index, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(index + 1 == blocks.len()));
        let length = u16::try_from(block.len()).expect("a stored block under 64 KiB");
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&rows).to_be_bytes());

    let side = u32::try_from(size).expect("an icon side under 4 G");
    let mut header = Vec::new();
    header.extend_from_slice(&side.to_be_bytes());
    header.extend_from_slice(&side.to_be_bytes());
    header.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &zlib);
    chunk(&mut png, b"IEND", &[]);
    png
}

/// A Windows icon holding a PNG of each size, as Windows Vista and later
/// read them: the program's icon in File Explorer, the taskbar and the
/// installer.
fn ico(sizes: &[usize]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&size| png(&glyph::app_icon(size), size))
        .collect();
    let count = u16::try_from(sizes.len()).expect("a few icon sizes");
    let mut ico = Vec::new();
    ico.extend_from_slice(&0_u16.to_le_bytes());
    ico.extend_from_slice(&1_u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());
    let mut offset = 6 + 16 * sizes.len();
    for (&size, image) in sizes.iter().zip(&images) {
        // 0 stands for 256.
        let side = u8::try_from(size % 256).expect("an icon side up to 256");
        ico.extend_from_slice(&[side, side, 0, 0]);
        ico.extend_from_slice(&1_u16.to_le_bytes());
        ico.extend_from_slice(&32_u16.to_le_bytes());
        let length = u32::try_from(image.len()).expect("an icon image under 4 GiB");
        ico.extend_from_slice(&length.to_le_bytes());
        let at = u32::try_from(offset).expect("an icon under 4 GiB");
        ico.extend_from_slice(&at.to_le_bytes());
        offset += image.len();
    }
    for image in images {
        ico.extend_from_slice(&image);
    }
    ico
}

/// Write `bytes` to `path` unless it already holds them.
fn write_icon(path: &str, bytes: &[u8]) {
    if std::fs::read(path).ok().as_deref() != Some(bytes) {
        std::fs::write(path, bytes).expect("write the generated application icon");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/glyph.rs");
    println!("cargo:rerun-if-changed=icons/icon.png");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    std::fs::create_dir_all("icons").expect("create the generated icon directory");
    write_icon(
        "icons/icon.png",
        &png(&glyph::app_icon(ICON_SIZE), ICON_SIZE),
    );
    write_icon("icons/icon.ico", &ico(&[16, 24, 32, 48, 64, 256]));
    tauri_build::build()
}
