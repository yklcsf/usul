//! Usul's icon, drawn in code: a disc in the status colour with one calm white sound wave that
//! fades out at both ends, like a voice rising out of silence. The tray uses it at run time and
//! the build script embeds it as the program's file icon, so there is one design to keep.

use std::f32::consts::{PI, TAU};

/// Status colours: running, switched off, something wrong. The file icon uses the first.
pub const COLOR_ON: [u8; 3] = [0x2E, 0xA0, 0x43];
pub const COLOR_OFF: [u8; 3] = [0xD2, 0x99, 0x22];
pub const COLOR_ERROR: [u8; 3] = [0xDA, 0x36, 0x33];

/// Gap between the disc and the icon's edge, as a share of the icon size.
const MARGIN: f32 = 1.0 / 32.0;
/// Share of the disc's width the wave spans.
const WAVE_WIDTH: f32 = 0.64;
/// Height of the wave from crest to trough, as a share of the disc's radius.
const WAVE_HEIGHT: f32 = 0.6;
/// Line thickness, as a share of the icon size.
const STROKE: f32 = 0.12;
const WAVE_COLOR: [u8; 3] = [0xFF, 0xFF, 0xFF];
/// Points the wave is drawn through; plenty for a smooth curve at this size.
const WAVE_POINTS: usize = 48;

/// The icon in the given colour, as `size` x `size` RGBA pixels, top row first.
pub fn rgba(color: [u8; 3], size: u32) -> Vec<u8> {
    let center = size as f32 / 2.0;
    let radius = center - size as f32 * MARGIN;
    let wave = wave_points(center, radius);
    let half_stroke = size as f32 * STROKE / 2.0;

    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let point = (x as f32 + 0.5, y as f32 + 0.5);
            let disc = coverage(radius - distance(point, (center, center)));
            let line = coverage(half_stroke - distance_to_path(point, &wave));
            for (base, mark) in color.iter().zip(WAVE_COLOR) {
                pixels.push(mix(*base, mark, line));
            }
            pixels.push((disc * 255.0).round() as u8);
        }
    }
    pixels
}

/// One period of a sine, centred in the disc, its height easing to zero at both ends.
fn wave_points(center: f32, radius: f32) -> Vec<(f32, f32)> {
    let half_width = radius * WAVE_WIDTH;
    let amplitude = radius * WAVE_HEIGHT / 2.0;
    (0..=WAVE_POINTS)
        .map(|i| {
            let t = i as f32 / WAVE_POINTS as f32;
            let x = center - half_width + 2.0 * half_width * t;
            let fade = (PI * t).sin();
            let y = center - amplitude * fade * (TAU * t).sin();
            (x, y)
        })
        .collect()
}

/// How much of a pixel lies inside an edge `signed_distance` away (positive = inside).
fn coverage(signed_distance: f32) -> f32 {
    (signed_distance + 0.5).clamp(0.0, 1.0)
}

fn mix(from: u8, to: u8, amount: f32) -> u8 {
    (f32::from(from) + (f32::from(to) - f32::from(from)) * amount).round() as u8
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn distance_to_path(point: (f32, f32), path: &[(f32, f32)]) -> f32 {
    path.windows(2)
        .map(|segment| distance_to_segment(point, segment[0], segment[1]))
        .fold(f32::INFINITY, f32::min)
}

fn distance_to_segment(point: (f32, f32), start: (f32, f32), end: (f32, f32)) -> f32 {
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let along = ((point.0 - start.0) * dx + (point.1 - start.1) * dy) / (dx * dx + dy * dy);
    let t = along.clamp(0.0, 1.0);
    distance(point, (start.0 + t * dx, start.1 + t * dy))
}
