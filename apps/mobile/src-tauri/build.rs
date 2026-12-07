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

fn main() {
    let icon = std::path::Path::new("icons/icon.png");
    if !icon.exists() {
        std::fs::create_dir_all("icons").expect("create the generated icon directory");
        std::fs::write(
            icon,
            [
                137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 32, 0, 0, 0,
                32, 8, 6, 0, 0, 0, 115, 122, 122, 244, 0, 0, 0, 47, 73, 68, 65, 84, 120, 218, 237,
                206, 33, 1, 0, 0, 8, 3, 48, 250, 144, 131, 246, 116, 130, 24, 55, 19, 243, 171,
                237, 185, 164, 18, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16, 16,
                16, 16, 72, 7, 30, 161, 63, 236, 121, 133, 3, 175, 109, 0, 0, 0, 0, 73, 69, 78, 68,
                174, 66, 96, 130,
            ],
        )
        .expect("write the generated application icon");
    }
    // A workspace build on Windows compiles this crate too, and tauri-build
    // gives a Windows program the icon in `icons/icon.ico`: the PNG above,
    // as the one image of a Windows icon.
    let ico = std::path::Path::new("icons/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") && !ico.exists() {
        let png = std::fs::read(icon).expect("read the application icon");
        let length = u32::try_from(png.len()).expect("an icon under 4 GiB");
        // The side from the PNG's header; 0 stands for 256 and larger.
        let side = png
            .get(16..20)
            .and_then(|width| <[u8; 4]>::try_from(width).ok())
            .map(u32::from_be_bytes)
            .and_then(|width| u8::try_from(width).ok())
            .unwrap_or(0);
        let mut bytes = vec![0, 0, 1, 0, 1, 0];
        bytes.extend_from_slice(&[side, side, 0, 0, 1, 0, 32, 0]);
        bytes.extend_from_slice(&length.to_le_bytes());
        bytes.extend_from_slice(&22_u32.to_le_bytes());
        bytes.extend_from_slice(&png);
        std::fs::write(ico, bytes).expect("write the generated Windows icon");
    }
    // The phone's screens (`frontendDist`, `../dist`) are built by
    // `tauri ios build`; a workspace build without them (CI, a fresh
    // checkout) compiles the crate around an empty folder.
    let screens = std::path::Path::new("../dist");
    if !screens.exists() {
        std::fs::create_dir_all(screens).expect("create the phone screens' folder");
    }
    tauri_build::build()
}
