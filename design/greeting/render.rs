// Compiled together with hands/src/lib.rs by preview.ps1.
const W: usize = 800;
const H: usize = 500;
fn dist(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}
fn line(x: f32, y: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    let (u, v) = (c - a, d - b);
    let k = (((x - a) * u + (y - b) * v) / (u * u + v * v).max(0.001)).clamp(0., 1.);
    dist(x - a - u * k, y - b - v * k)
}
fn map(x: f32, y: f32) -> V3 {
    let u = x * 0.94 + y * 0.342;
    let v = y * 0.94 - x * 0.342;
    let grid = |u: f32, d: f32| ((u + d / 2.).rem_euclid(d) - d / 2.).abs();
    let mut c = [19., 23., 44.];
    if grid(u + 51., 320.) < 43. && grid(v - 30., 260.) < 57. {
        c = [17., 43., 53.]
    }
    c = blend(
        c,
        [39., 44., 69.],
        step(3., 1., grid(u, 106.).min(grid(v, 65.))),
    );
    let river = (x - 640. - 80. * (y / 100.).cos()).abs();
    c = blend(c, [22., 52., 83.], step(39., 35., river));
    c = blend(
        c,
        [49., 55., 82.],
        step(7., 5., grid(v + 130., 260.).min(grid(u, 318.))),
    );
    let path = [
        (-10., 479.),
        (157., 418.),
        (170., 407.),
        (175., 389.),
        (111., 213.),
        (111., 199.),
        (120., 189.),
        (311., 119.),
        (327., 119.),
        (340., 126.),
        (418., 190.),
        (440., 197.),
        (671., 113.),
    ];
    let d = path
        .windows(2)
        .map(|p| line(x, y, p[0].0, p[0].1, p[1].0, p[1].1))
        .fold(900., f32::min);
    c = blend(
        c,
        [114., 94., 224.],
        0.42 * (-d / 14.).exp() + 0.58 * step(6., 4., d),
    );
    let pin = dist(x - 671., y - 89.);
    if (y > 95. && y < 114. && (x - 671.).abs() < (114. - y) * 0.76) || pin < 15. {
        c = [239., 142., 180.];
    }
    c = blend(c, [34., 32., 66.], step(6., 5., pin));
    let r = dist(x - 400., y - 255.);
    c = blend(c, [17., 16., 42.], 0.33 + 0.67 * step(335., 145., r));
    blend(c, [81., 61., 145.], 0.75 * (-r * r / 30500.).exp())
}
fn frame(bg: &[V3], t: f32) -> Vec<u8> {
    let sample = greeting::pixels(t);
    let mut buf = Vec::with_capacity(W * H * 3);
    for (i, base) in bg.iter().enumerate() {
        let p = sample((i % W) as f32, (i / W) as f32);
        for k in 0..3 {
            buf.push((p[k] + base[k] * (1. - p[3] / 255.)) as u8);
        }
    }
    buf
}
fn main() {
    use std::io::Write;
    let bg: Vec<_> = (0..W * H)
        .map(|i| map((i % W) as f32, (i / W) as f32))
        .collect();
    let mut file = std::fs::File::create("target/greeting.rgb").unwrap();
    for start in (0..224).step_by(8) {
        std::thread::scope(|scope| {
            let bg = &bg;
            let jobs: Vec<_> = (start..start + 8)
                .map(|n| scope.spawn(move || frame(bg, ((n + 16) % 224) as f32 / 30.)))
                .collect();
            for job in jobs {
                file.write_all(&job.join().unwrap()).unwrap();
            }
        });
    }
}
