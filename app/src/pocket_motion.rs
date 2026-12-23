//! Timing from design/widget-motion/pocket.html, normalized to the widget and screen.
pub struct Pose {
    pub frame: i32,
    pub remaining: f32,
    pub lift: f32,
    pub angle: f32,
    pub width: f32,
    pub height: f32,
    pub fade: f32,
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub fn entrance(ms: f32, start_scale: f32) -> Pose {
    let f = ((ms - 95.) / 475.).clamp(0., 1.);
    let arc = (std::f32::consts::PI * f).sin().max(0.);
    let squash = smooth(ms / 95.) - smooth((ms - 95.) / 110.);
    let remaining = 1. - smooth(f);
    let scale = 1. - (1. - start_scale) * remaining;
    Pose {
        frame: if ms < 95. {
            0
        } else {
            1 + (f * 7.).floor().min(6.) as i32
        },
        remaining,
        lift: arc * 31. / 181.,
        angle: (-0.13 * arc).to_degrees(),
        width: scale * (1. + 0.10 * squash),
        height: scale * (1. - 0.16 * squash),
        fade: smooth((ms - 310.) / 280.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pocket_sequence() {
        let start = entrance(0., 0.53);
        assert_eq!((start.frame, start.remaining, start.fade), (0, 1., 0.));
        let compressed = entrance(95., 0.53);
        assert!(compressed.width > start.width && compressed.height < start.height);
        let mid = entrance(332.5, 0.53);
        assert_eq!(mid.remaining, 0.5);
        assert!(mid.lift > 0.17 && mid.angle < -7.);
        let mut frames = [false; 8];
        for t in (0..570).step_by(16) {
            frames[entrance(t as f32, 0.53).frame as usize] = true;
        }
        assert!(frames.into_iter().all(|f| f));
        let end = entrance(590., 0.53);
        assert_eq!(
            (end.remaining, end.width, end.height, end.fade),
            (0., 1., 1., 1.)
        );
    }
}
