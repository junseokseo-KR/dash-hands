//! Greeting sprites share the cursor's 3D model. The build script bakes them into the APK.
use super::{IDLE, SIZE, V3, blend, step};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clip {
    Enter,
    Listen,
    Celebrate,
    Leave,
    CatchBreath,
    Think,
}
use Clip::*;
const FIRST: usize = super::WAVE + 4 * super::STEPS;
const WAVE_START: usize = 5;
impl Clip {
    /// Start the phone farewell after both raised arms and the last star have settled.
    pub fn wave_start_ms() -> u64 {
        WAVE_START as u64 * Leave.range().2
    }
    fn range(self) -> (usize, usize, u64) {
        match self {
            Enter => (0, 22, 40),
            Listen => (22, 16, 75),
            Celebrate => (38, 14, 40),
            Leave => (52, 30, 40),
            CatchBreath => (82, 24, 40),
            Think => (106, 24, 60),
        }
    }
    pub fn duration(self) -> u64 {
        let (_, n, ms) = self.range();
        n as u64 * ms
    }
    pub fn sample(self, elapsed: u64) -> (usize, u64) {
        let (start, n, ms) = self.range();
        let frame = (elapsed / ms) as usize;
        (
            FIRST
                + start
                + if matches!(self, Listen | Think) {
                    frame % n
                } else {
                    frame.min(n - 1)
                },
            ms - elapsed % ms,
        )
    }
    fn time(self, i: usize) -> f32 {
        let (_, n, _) = self.range();
        let t = i as f32 / (n - 1) as f32;
        match self {
            Enter => 0.08 + 1.84 * t,
            Listen => 1.92 + 1.12 * t,
            Celebrate => 3.19 + 0.97 * t,
            Leave => 4.16 + 3.00 * t,
            CatchBreath => 8. + t,
            Think => 10. + i as f32 / self.range().1 as f32,
        }
    }
}
pub fn frames() -> impl Iterator<Item = f32> {
    [Enter, Listen, Celebrate, Leave, CatchBreath, Think]
        .into_iter()
        .flat_map(|clip| (0..clip.range().1).map(move |i| clip.time(i)))
}

/// Continue the Android pocket_pet animation on the phone overlay's clock.
pub fn pocket_pose(elapsed_ms: u64) -> (usize, u64) {
    let (start, count, _) = Listen.range();
    let interval = 98;
    let index = (elapsed_ms / interval) % count as u64;
    (
        FIRST + start + index as usize,
        interval - elapsed_ms % interval,
    )
}
fn dist(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}
pub fn pixels(t: f32) -> impl Fn(f32, f32) -> [f32; 4] {
    // Start with both arms down and ease into the one-handed wave.
    let thinking = t >= 10.;
    let phase = (t - 10.) * std::f32::consts::TAU;
    let resting = (8.0..10.).contains(&t);
    let rest = if resting { t - 8. } else { 0. };
    let t = if thinking {
        2.32
    } else if resting {
        Leave.time(WAVE_START)
    } else {
        t
    };
    let greet = if resting { step(0.79, 1., rest) } else { 1. };
    let pause = step(0., 0.17, rest) * step(1., 0.82, rest);
    let breath = pause * (rest * std::f32::consts::TAU * 2.).cos();
    let e = |a, b| step(a, b, t);
    let bump = |a: f32, b: f32| {
        let f = ((t - a) / (b - a)).clamp(0., 1.);
        4. * f * (1. - f)
    };
    let pulse = |a: f32| (-((t - a) / 0.072).powi(2)).exp();
    let peek = e(0., 0.34) - e(5.93, 6.23) + e(6.31, 6.54) - e(6.85, 7.16);
    let up = e(1.04, 1.42) - e(5.53, 5.95);
    let yay = e(3.19, 3.42) - e(4.12, 4.37);
    let wave = (e(4.12, 4.42) - e(5.47, 5.82)) * greet;
    let listen = e(1.55, 1.92) - e(3.05, 3.31);
    let hop = bump(3.28, 3.76) + 0.64 * bump(3.79, 4.16);
    let lift = bump(1.27, 1.72);
    let squash =
        pulse(1.73) + pulse(3.26) + pulse(3.77) + 0.7 * pulse(4.17) * (1. - pause) - 0.52 * breath;
    let stretch = 1. + 0.11 * pulse(1.26) + 0.06 * hop - 0.15 * squash;
    let cy = 476. - 119. * peek - 121. * up - 52. * lift - 59. * hop
        + 16. * squash
        + 23. * pulse(1.02)
        + 5. * (t * 5.).sin() * up
        - 13. * bump(5.36, 5.61)
        + 12. * pause
        - 6. * breath;
    let cx = 400. - 12. * wave + 8. * (t * 4.).sin() * listen;
    let mut p = IDLE;
    let w = ((t - 4.36) * 15.).sin();
    p.tilt = 0.13 * (e(0.25, 0.56) - e(0.94, 1.32)) - 0.16 * listen + 0.12 * wave + 0.06 * w * wave
        - 0.16 * (1. - up) * e(5.65, 6.1);
    p.v[10] = -0.68 + 0.07 * yay;
    p.v[11] = -0.24 + 0.26 * up + 0.59 * yay + 0.35 * lift + 0.08 * (t * 6.).sin();
    p.v[18] = 0.72 + wave * (0.18 * w - 0.08);
    p.v[19] =
        -0.24 + 0.28 * up + 0.58 * yay + 0.36 * lift + 0.24 * listen + wave * (0.58 - 0.13 * w);
    let gaze = 0.055 * (e(0.26, 0.42) - 2. * e(0.57, 0.71) + e(0.93, 1.15)) + 0.045 * listen;
    p.v[32] += gaze;
    p.blink = 1. - 0.88 * (pulse(0.83) + pulse(1.74) + pulse(2.97) + pulse(5.49) + pulse(6.71));
    p.tilt -= 0.12 * pause;
    for arm in [11, 19] {
        p.v[arm] += (-0.22 - p.v[arm]) * pause + 0.10 * breath;
    }
    p.blink *= 1. - 0.79 * pause;
    if thinking {
        let ponder = 0.5 - 0.5 * phase.cos();
        p.tilt += 0.36 * ponder;
        p.v[32] += 0.038 * phase.sin();
        p.v[18] -= 0.14 * ponder;
        p.v[19] += 0.16 * ponder;
        p.blink = 1. - 0.87 * (-((phase - 4.7) / 0.23).powi(2)).exp();
    }
    let smile = (e(3.3, 3.43) - e(5.13, 5.29)) * greet;
    p.v[33] = 3.;
    let (s, c) = p.tilt.sin_cos();
    // Feather the peek along a curved edge. Clear the mask once the body lifts off.
    let edge = 366. + 36. * up;
    let opacity = step(0., 0.18, t) * (1. - step(6.94, 7.16, t));

    move |x: f32, y: f32| {
        let mut alpha = 0.;
        let mut col = [0.; 3];
        let dx = x - 400.;
        if thinking && y < 126. && dx > 38. {
            for i in 0..3 {
                let beat = (phase * 2. - i as f32 * 1.38).cos().max(0.);
                let d = dist(dx - 62. - 37. * i as f32, y - 101. + 12. * beat);
                let r = 10. + 4. * beat;
                if d < r + 4. {
                    let a = step(r + 4., r + 2., d);
                    let rgb = blend([56., 39., 85.], [239., 224., 255.], step(r + 1., r - 1., d));
                    return [rgb[0] * a, rgb[1] * a, rgb[2] * a, 255. * a];
                }
            }
        }
        if dx.abs() < 210. && y < edge && (y - cy).abs() < 172. {
            let u = (x - cx) * stretch.sqrt() / 148.;
            let v = (cy - y) / 148. / stretch;
            if let Some(rgb) = p.color(u, v) {
                let a = c * u + s * v - p.v[32];
                let b = c * v - s * u - 0.1;
                let rim = edge - (1. - up) * 0.0015 * (x - cx).powi(2);
                alpha = step(rim, rim - 21., y);
                col = rgb.map(|z| 255. * z);
                let cheek = dist((a.abs() - 0.26) / 0.103, (b + 0.106) / 0.063);
                col = blend(
                    col,
                    [255., 125., 169.],
                    (0.36 + 0.33 * smile) * step(1.1, 0., cheek),
                );
                let f = a.abs() - 0.155;
                let oval = (dist(f, b / p.blink * 0.63) - 0.052) * p.blink.sqrt();
                let arc = dist(
                    f - f.clamp(-0.052, 0.052),
                    b - 0.022 + 13. * f.clamp(-0.052, 0.052).powi(2),
                ) - 0.016;
                col = blend(
                    col,
                    [26., 19., 49.],
                    step(0.006, -0.005, oval * (1. - smile) + arc * smile),
                );
                col = blend(
                    col,
                    [255.; 3],
                    step(0.016, 0.007, dist(f + 0.012, b - 0.028)) * (1. - smile) * p.blink,
                );
                col = col.map(|v| v * alpha);
            }
        }
        for (side, start, yy, size, tint) in [
            (-1., 3.27, 186., 26., [255., 221., 134.]),
            (1., 3.42, 122., 20., [151., 255., 237.]),
            (1., 3.78, 244., 26., [255., 213., 137.]),
            (-1., 3.93, 136., 15., [230., 201., 255.]),
            (-1., 1.26, 227., 16., [251., 219., 159.]),
            (1., 1.38, 187., 12., [235., 232., 255.]),
        ] {
            let k = (t - start) / 0.65;
            if k > 0. && k < 1. {
                let r = size * (k * 3.14159).sin();
                let ax = (dx - side * (122. + 50. * k)).abs();
                let ay = (y - yy + 55. * k).abs();
                if ax < 50. && ay < 50. {
                    col = over(&mut alpha, col, tint, 0.21 * (-dist(ax, ay) / r).exp());
                    col = over(
                        &mut alpha,
                        col,
                        tint,
                        step(1.04, 0.96, (ax / r * 1.33).sqrt() + (ay / r).sqrt()),
                    );
                }
            }
        }
        if pause > 0. {
            let u = x - 478. - rest * 32.;
            let v = y - 168. - 104. * rest * rest;
            let r = 13. * pause;
            let drop = dist(u, v.max(0.) * 0.85) - r - v.min(0.) * 0.48;
            col = over(
                &mut alpha,
                col,
                [112., 215., 255.],
                step(1., -1., drop) * pause,
            );
            col = over(
                &mut alpha,
                col,
                [244., 253., 255.],
                step(4., 2., dist(u + 4., v)) * pause,
            );
        }
        [col[0], col[1], col[2], alpha * 255.].map(|v| v * opacity)
    }
}
// Premultiplied RGBA for the transparent Android surface.
fn over(alpha: &mut f32, col: V3, tint: V3, a: f32) -> V3 {
    *alpha += (1. - *alpha) * a;
    blend(col, tint, a)
}
pub fn draw(t: f32) -> Vec<u8> {
    draw_at(t, SIZE)
}
pub fn draw_at(t: f32, size: usize) -> Vec<u8> {
    let sample = pixels(t);
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0.; 4];
            for j in 0..2 {
                for i in 0..2 {
                    let u = (x as f32 + 0.25 + 0.5 * i as f32) / size as f32 - 0.5;
                    let v = (y as f32 + 0.25 + 0.5 * j as f32) / size as f32 - 0.5;
                    let px = sample(400. + u * 390., 252. + v * 390.);
                    for k in 0..4 {
                        sum[k] += px[k];
                    }
                }
            }
            out.extend(sum.map(|v| (v * 0.25).round() as u8));
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pocket_matches_android_frame_order() {
        for i in 0..16 {
            assert_eq!(pocket_pose(i * 98 + 57), (Listen.sample(i * 75).0, 41));
        }
        assert_eq!(pocket_pose(16 * 98), pocket_pose(0));
    }
    #[test]
    fn playback_matches_packed_order() {
        let mut next = FIRST;
        for clip in [Enter, Listen, Celebrate, Leave, CatchBreath, Think] {
            let mut ms = 0;
            while ms < clip.duration() {
                let (index, delta) = clip.sample(ms);
                assert_eq!(index, next);
                next += 1;
                ms += delta;
            }
        }
        assert_eq!(next, FIRST + frames().count());
        assert_eq!(Listen.sample(0), Listen.sample(Listen.duration()));
        assert_eq!(Think.sample(0), Think.sample(Think.duration()));
    }
    #[test]
    fn no_status_bar_below_character() {
        for t in frames() {
            let sample = pixels(t);
            for x in (250..=550).step_by(5) {
                assert_eq!(sample(x as f32, 389.), [0.; 4], "t={t}, x={x}");
            }
        }
    }
    #[test]
    fn breathing_joins_the_one_handed_wave() {
        let start = Leave.sample(Clip::wave_start_ms()).0 - FIRST;
        let wave = frames().nth(start).unwrap();
        assert!(wave > 4.58 && wave < 5.13);
        assert_eq!(draw(9.), draw(wave));
    }
    #[test]
    fn transparent_exit_and_visible_smile() {
        assert!(draw(7.16).iter().all(|v| *v == 0));
        let happy = draw(3.5);
        assert!(happy.chunks_exact(4).filter(|p| p[3] == 255).count() > 3000);
        assert!(
            happy
                .chunks_exact(4)
                .all(|p| p[..3].iter().all(|v| *v <= p[3]))
        );
    }
}
