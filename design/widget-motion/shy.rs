//! Regenerate Pocket's right-edge animation from the same model as the widget.
//! From the repo root, run
//! rustc --edition 2024 -O design/widget-motion/shy.rs -o target/shy.exe
//! target/shy.exe
#![allow(dead_code)]
#[path = "../../hands/src/lib.rs"]
mod hands;

use std::{
    fmt::Write as _,
    io::Write,
    process::{Command, Stdio},
};

const SIZE: usize = 448;

// Listening pose time, horizontal reach, vertical bob, tilt in degrees.
// At the fullest reach Hands closes both eyes and slowly settles back.
const POSES: [(f32, f32, f32, f32); 13] = [
    (2.12, 0.00, 0., 1.),
    (2.20, 0.10, -1., 0.),
    (2.30, 0.33, -3., -3.),
    (2.40, 0.66, -7., -7.),
    (2.50, 0.90, -11., -12.),
    (2.58, 1.00, -13., -16.),
    (2.66, 0.95, -11., -14.),
    (2.75, 0.90, -9., -13.),
    (2.85, 0.88, -8., -13.),
    (2.91, 0.87, -7., -13.),
    (2.97, 0.87, -6., -13.),
    (3.03, 0.87, -7., -13.),
    (3.08, 0.88, -8., -13.),
];

// Reuse the outward poses on the return. Long holds are deliberate.
const TIMELINE: &[(usize, u32)] = &[
    (0, 130),
    (1, 75),
    (2, 70),
    (3, 70),
    (4, 75),
    (5, 105),
    (6, 100),
    (7, 350),
    (8, 190),
    (9, 45),
    (10, 65),
    (11, 45),
    (12, 155),
    (8, 340),
    (7, 260),
    (6, 145),
    (7, 220),
    (3, 120),
    (2, 135),
    (1, 135),
    (0, 540),
];

fn frame((t, reach, bob, degrees): (f32, f32, f32, f32)) -> Vec<u8> {
    let sample = hands::greeting::pixels(t);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    let (mut left, mut top, mut right, mut bottom) = (SIZE, SIZE, 0, 0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut sum = [0.; 4];
            for j in [0.25, 0.75] {
                for i in [0.25, 0.75] {
                    let u = ((x as f32 + i) / SIZE as f32 - 0.78) * 300. + 41. * reach;
                    let v = ((y as f32 + j) / SIZE as f32 - 0.50) * 300. - bob;
                    // Mirror the listening gaze and the raised arm toward screen center.
                    let p = sample(400. - u * cos - v * sin, 236. - u * sin + v * cos);
                    for k in 0..4 {
                        sum[k] += p[k];
                    }
                }
            }
            let alpha = (sum[3] * 0.25).round() as u8;
            if alpha > 0 {
                left = left.min(x);
                top = top.min(y);
                right = right.max(x);
                bottom = bottom.max(y);
                for c in &sum[..3] {
                    rgba.push((255. * c / sum[3]).round() as u8);
                }
            } else {
                rgba.extend([0; 3]);
            }
            rgba.push(alpha);
        }
    }
    println!("pose {t} bounds {left},{top} to {right},{bottom}");
    assert_eq!(right, SIZE - 1);
    rgba
}

fn main() {
    let mut encoder = Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-y",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgba",
            "-video_size",
            &format!("{SIZE}x{SIZE}"),
            "-i",
            "pipe:0",
            "-start_number",
            "0",
            "app/res/drawable-xxxhdpi/pocket_shy_%02d.png",
        ])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = encoder.stdin.take().unwrap();
    for pose in POSES {
        pipe.write_all(&frame(pose)).unwrap();
    }
    drop(pipe);
    assert!(encoder.wait().unwrap().success());
    let mut xml = String::from(
        "<animation-list xmlns:android=\"http://schemas.android.com/apk/res/android\" android:oneshot=\"false\">\n",
    );
    for &(i, ms) in TIMELINE {
        assert!(i < POSES.len());
        writeln!(
            xml,
            "    <item android:drawable=\"@drawable/pocket_shy_{i:02}\" android:duration=\"{ms}\"/>"
        )
        .unwrap();
    }
    xml.push_str("</animation-list>\n");
    std::fs::write("app/res/drawable/pocket_shy.xml", xml).unwrap();
}
