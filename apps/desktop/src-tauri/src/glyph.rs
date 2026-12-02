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

//! The Oikome mark of `apps/web/public/favicon.svg`, drawn without image
//! files: the app icon (from `build.rs`) and the menu-bar template image.
//! Shapes are in the favicon's 24-unit box.

const CRIMSON: [u8; 3] = [0xcc, 0x2b, 0x45];
const SAMPLES: usize = 4;

fn rounded_box(x: f32, y: f32, center: f32, half: f32, radius: f32) -> f32 {
    let qx = (x - center).abs() - half + radius;
    let qy = (y - center).abs() - half + radius;
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    outside + qx.max(qy).min(0.0) - radius
}

fn background(x: f32, y: f32) -> bool {
    rounded_box(x, y, 12.0, 12.0, 6.0) <= 0.0
}

/// The open square and the dot inside it.
fn mark(x: f32, y: f32) -> bool {
    const HALF_STROKE: f32 = 0.95;
    let outline = rounded_box(x, y, 12.0, 6.0, 2.6).abs() <= HALF_STROKE;
    let in_gap = y > 15.0 && x > 10.4 && x < 13.6;
    let caps =
        (x - 10.4).hypot(y - 18.0) <= HALF_STROKE || (x - 13.6).hypot(y - 18.0) <= HALF_STROKE;
    let dot = (x - 12.0).hypot(y - 12.0) <= 1.9;
    (outline && !in_gap) || caps || dot
}

/// Coverage of `shape` over one pixel, by supersampling.
fn coverage(px: usize, py: usize, scale: f32, inset: f32, shape: fn(f32, f32) -> bool) -> f32 {
    let mut inside = 0;
    for sy in 0..SAMPLES {
        for sx in 0..SAMPLES {
            let x = (px as f32 + (sx as f32 + 0.5) / SAMPLES as f32 - inset) / scale;
            let y = (py as f32 + (sy as f32 + 0.5) / SAMPLES as f32 - inset) / scale;
            if shape(x, y) {
                inside += 1;
            }
        }
    }
    inside as f32 / (SAMPLES * SAMPLES) as f32
}

/// The app icon: white mark on a crimson rounded square, with the margin
/// macOS icons leave around their artwork. RGBA, `size` × `size`.
#[allow(dead_code)]
pub fn app_icon(size: usize) -> Vec<u8> {
    let inset = size as f32 * 0.1;
    let scale = (size as f32 - 2.0 * inset) / 24.0;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let back = coverage(x, y, scale, inset, background);
            let front = coverage(x, y, scale, inset, mark);
            let channel = |c: u8| (f32::from(c) * (1.0 - front) + 255.0 * front).round() as u8;
            rgba.extend_from_slice(&[
                channel(CRIMSON[0]),
                channel(CRIMSON[1]),
                channel(CRIMSON[2]),
                (back * 255.0).round() as u8,
            ]);
        }
    }
    rgba
}

/// The menu-bar template image: the mark alone, black on transparent; macOS
/// tints it for light and dark menu bars. RGBA, `size` × `size`.
#[allow(dead_code)]
pub fn template_icon(size: usize) -> Vec<u8> {
    let inset = -(size as f32) * 0.2;
    let scale = (size as f32 - 2.0 * inset) / 24.0;
    let mut rgba = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let alpha = coverage(x, y, scale, inset, mark);
            rgba.extend_from_slice(&[0, 0, 0, (alpha * 255.0).round() as u8]);
        }
    }
    rgba
}
