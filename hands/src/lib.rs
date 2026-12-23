//! Draws Hands, the character that is also the cursor. A soft 3D body made of a few merged round shapes.

pub mod greeting;

/// Width and height of every picture.
pub const SIZE: usize = 160;
/// The part of the world a picture shows, in body units.
pub const SPAN: f32 = 3.2;

/// Body, head or folded finger, left arm or index finger, right arm, thumb, eyes, and the tilt.
#[derive(Clone, Copy)]
pub struct Pose { v: [f32; 34], blink: f32, tilt: f32 }

const IDLE: Pose = Pose { v: [0.02,-0.26,0.6,0.46, 0.02,0.14,0.44,0.42, -0.36,0.,-0.72,0.42, 0.16,0.14,0.24,0., 0.42,-0.1,0.72,0.02, 0.15,0.14,0.24,0., -0.1,-0.2,-0.2,-0.2, 0.15,0.15,0.24,0., 0.02,0.1], blink: 1., tilt: 0. };
const DROP: Pose = Pose { v: [0.1,-0.12,0.62,0.6, 0.1,0.,0.44,0.42, -0.1,0.05,-0.56,0.5, 0.44,0.15,0.5,0., 0.3,-0.1,0.4,-0.1, 0.15,0.14,0.24,0., -0.1,-0.2,-0.2,-0.2, 0.15,0.15,0.24,0., 0.16,-0.03], blink: 1., tilt: 0.16 };
const FIST: Pose = Pose { v: [0.12,-0.16,0.56,0.52, 0.2,0.2,0.26,0.22, -0.18,0.1,-0.34,0.62, 0.22,0.18,0.24,0., 0.46,0.02,0.5,0.05, 0.2,0.2,0.2,0., -0.3,-0.2,-0.66,-0.04, 0.18,0.16,0.24,0., 0.16,-0.09], blink: 0.8, tilt: 0.32 };
const YAY: Pose = Pose { v: [0.02,-0.24,0.57,0.49, 0.02,0.16,0.43,0.42, -0.36,0.05,-0.62,0.62, 0.16,0.15,0.24,0., 0.4,0.05,0.66,0.62, 0.16,0.15,0.24,0., -0.1,-0.2,-0.2,-0.2, 0.15,0.15,0.24,0., 0.02,0.13], blink: 1., tilt: 0. };

/// Where the finger touches, in body units from the middle of the picture, y up.
pub fn tip() -> (f32, f32) {
    let (s, c) = FIST.tilt.sin_cos();
    (c * FIST.v[10] - s * FIST.v[11] - 0.03, s * FIST.v[10] + c * FIST.v[11] + 0.02)
}

/// Pictures of each kind. Changes from one kind to the next have `STEPS` pictures.
pub const WAVE: usize = 12;
pub const STEPS: usize = 5;
/// Listening (a loop), listening to moving, moving to pressing, moving to done, done to listening.
pub fn poses() -> Vec<Pose> {
    let mut all: Vec<Pose> = (0..WAVE).map(|i| {
        let w = (i as f32 / WAVE as f32 * std::f32::consts::TAU).sin();
        let mut p = IDLE;
        p.v[10] += 0.07 * w; p.v[11] += 0.1 * w; p.v[18] += 0.03 * w; p.v[19] -= 0.09 * w;
        if i == WAVE / 2 { p.blink = 0.15 }
        p
    }).collect();
    for (a, b) in [(IDLE, DROP), (DROP, FIST), (DROP, YAY), (YAY, IDLE)] {
        for i in 1..=STEPS {
            let t = i as f32 / STEPS as f32;
            let t = t * t * (3. - 2. * t);
            let mix = |a: f32, b: f32| a + (b - a) * t;
            all.push(Pose { v: std::array::from_fn(|i| mix(a.v[i], b.v[i])), blink: mix(a.blink, b.blink), tilt: mix(a.tilt, b.tilt) });
        }
    }
    all
}

type V3 = [f32; 3];
fn length(v: V3) -> f32 { (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt() }
fn unit(v: V3) -> V3 { let l = length(v); v.map(|x| x / l) }
fn soft(a: f32, b: f32, k: f32) -> f32 { let h = (k - (a - b).abs()).max(0.) / k; a.min(b) - h * h * h * k / 6. }
fn step(a: f32, b: f32, x: f32) -> f32 { let t = ((x - a) / (b - a)).clamp(0., 1.); t * t * (3. - 2. * t) }
fn blend(a: V3, b: V3, t: f32) -> V3 { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) }

impl Pose {
    fn ball(&self, p: V3, i: usize) -> f32 {
        let v = &self.v[i..];
        let r = [v[2], v[3], v[2].max(v[3]).min(0.44)];
        let q = [p[0] - v[0], p[1] - v[1], p[2]];
        let k = length(std::array::from_fn(|i| q[i] / r[i]));
        k * (k - 1.) / length(std::array::from_fn(|i| q[i] / (r[i] * r[i]))).max(1e-4)
    }
    fn limb(&self, p: V3, i: usize) -> f32 {
        let v = &self.v[i..];
        let (q, d) = ([p[0] - v[0], p[1] - v[1]], [v[2] - v[0], v[3] - v[1]]);
        let h = ((q[0] * d[0] + q[1] * d[1]) / (d[0] * d[0] + d[1] * d[1]).max(1e-4)).clamp(0., 1.);
        length([q[0] - d[0] * h, q[1] - d[1] * h, p[2]]) - (v[4] + (v[5] - v[4]) * h)
    }
    fn far(&self, p: V3) -> f32 {
        let mut d = soft(self.ball(p, 0), self.ball(p, 4), 0.33);
        for i in [8, 16, 24] { d = soft(d, self.limb(p, i), self.v[i + 6]) }
        d
    }
    fn color(&self, x: f32, y: f32) -> Option<V3> {
        let (s, c) = self.tilt.sin_cos();
        let (x, y) = (c * x + s * y, c * y - s * x);
        let (mut z, mut d) = (1.3, 1.);
        for _ in 0..60 { d = self.far([x, y, z]); if d < 0.002 || z < -1.2 { break } z -= d * 0.8 }
        if d > 0.012 { return None }
        let e = 0.004;
        let slope = |i: usize| { let (mut a, mut b) = ([x, y, z], [x, y, z]); a[i] += e; b[i] -= e; self.far(a) - self.far(b) };
        let n = unit([slope(0), slope(1), slope(2)]);
        let world = [c * n[0] - s * n[1], s * n[0] + c * n[1], n[2]];
        let light = unit([-0.45, 0.75, 0.65]);
        let l = world.iter().zip(light).map(|(a, b)| a * b).sum::<f32>() * 0.5 + 0.5;
        let (bright, dark, white) = ([0.863, 0.804, 1.], [0.58, 0.467, 0.839], [1.; 3]);
        let mut color = blend(dark, bright, step(0.12, 0.88, l));
        color = blend(color, white, 0.5 * step(0.86, 1.02, l));
        color = blend(color, blend(dark, white, 0.4), (1. - n[2].max(0.)).powf(2.2) * 0.5);
        let eye = |side: f32| { let (a, b) = ((x - self.v[32] + side) / 0.052, (y - self.v[33]) / (0.083 * self.blink)); (a * a + b * b).sqrt() };
        Some(blend([0.07, 0.07, 0.1], color, step(0.92, 1.08, eye(0.155).min(eye(-0.155)))))
    }
    /// RGBA with the colour already multiplied by the opacity, from the top left. A soft shadow lies underneath.
    pub fn draw(&self) -> Vec<u8> {
        const FINE: usize = 3;
        let place = |i: usize, n: usize| ((i as f32 + 0.5) / n as f32 - 0.5) * SPAN;
        let mut sum = vec![[0f32; 4]; SIZE * SIZE];
        for y in 0..SIZE * FINE { for x in 0..SIZE * FINE {
            if let Some(c) = self.color(place(x, SIZE * FINE), -place(y, SIZE * FINE)) {
                let p = &mut sum[y / FINE * SIZE + x / FINE];
                for i in 0..3 { p[i] += c[i] / (FINE * FINE) as f32 }
                p[3] += 1. / (FINE * FINE) as f32;
            }
        } }
        const REACH: i32 = 5;
        let shape: Vec<f32> = sum.iter().map(|p| p[3]).collect();
        let at = |x: i32, y: i32| if (0..SIZE as i32).contains(&x) && (0..SIZE as i32).contains(&y) { shape[y as usize * SIZE + x as usize] } else { 0. };
        (0..SIZE * SIZE).flat_map(|i| {
            let (x, y) = ((i % SIZE) as i32, (i / SIZE) as i32 - 4);
            let near: f32 = (-REACH..=REACH).flat_map(|v| (-REACH..=REACH).map(move |u| (u, v))).map(|(u, v)| at(x + u, y + v)).sum();
            let shadow = near / ((2 * REACH + 1) * (2 * REACH + 1)) as f32 * 0.4 * (1. - sum[i][3]);
            [sum[i][0], sum[i][1], sum[i][2], sum[i][3] + shadow].map(|v| (v * 255.).round().clamp(0., 255.) as u8)
        }).collect()
    }
}
