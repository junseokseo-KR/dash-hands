//! A repeatable local demonstration on the unlocked phone. No AI, microphone or AA session.
use super::{Change, Glass, java, picture, run};
use crate::java::Java;
use hands::greeting::Clip;
use jni::{errors::Result, objects::JValue};
use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

const CALC: &str = "com.sec.android.app.popupcalculator";
fn focused() -> Option<(f32, f32)> {
    let windows = run(&["dumpsys", "window", "displays"]);
    let display = windows
        .split("Display: mDisplayId=")
        .find(|d| d.starts_with("0 "))?;
    if !display.lines().any(|l|l.trim_start().starts_with("mCurrentFocus=Window{") && l.contains(" u0 com.sec.android.app.popupcalculator/com.sec.android.app.popupcalculator.Calculator}")){return None}
    let (w, h) = display
        .split_once(" cur=")?
        .1
        .split_whitespace()
        .next()?
        .split_once('x')?;
    let (w, h) = (w.parse::<f32>().ok()?, h.parse::<f32>().ok()?);
    (w > 0. && h > w).then_some((w, h))
}

pub fn demo(stop: &AtomicBool) -> bool {
    if stop.load(Relaxed)
        || !run(&["dumpsys", "window", "policy"])
            .lines()
            .any(|l| l.trim() == "showing=false")
    {
        return false;
    }
    if focused().is_none() {
        let component = format!("{CALC}/.Calculator");
        run(&[
            "am",
            "start",
            "-W",
            "--user",
            "0",
            "--display",
            "0",
            "-n",
            &component,
        ]);
    }
    let Some((w, h)) = focused() else {
        return false;
    };
    let begun = Instant::now();
    let side = w * 0.39;
    let home = (w * 0.5, h * 0.36);
    java::attached("phone demo", |env| {
        let glass = Glass::new(
            env,
            "Hands phone",
            0,
            hands::SIZE as i32,
            hands::SIZE as i32,
        )?;
        let result = java::check(env, "phone cursor", |env| {
            let mut c = Change::new(env)?;
            let scale = side / hands::SIZE as f32;
            c.set(
                "setScale",
                "FF",
                glass.control.as_obj(),
                &[scale.into(), scale.into()],
            )?;
            c.apply()?;
            let input = env
                .call_static_method(
                    "android/hardware/input/InputManagerGlobal",
                    "getInstance",
                    "()Landroid/hardware/input/InputManagerGlobal;",
                    &[],
                )?
                .l()?;
            let mut last = None;
            let mut draw = |frame: usize, (x, y): (f32, f32)| -> Result<()> {
                if last != Some(frame) {
                    glass.paint(&picture(frame), hands::SIZE);
                    last = Some(frame)
                }
                env.with_local_frame(12, |env| {
                    let mut c = Change::new(env)?;
                    c.place(glass.control.as_obj(), x - side / 2., y - side / 2.)?;
                    c.show(glass.control.as_obj(), true)?;
                    c.apply()
                })
            };
            let mut from = home;
            let (tx, ty) = hands::tip();
            let unit = side / hands::SPAN;
            // Button locations animate the finger only. Android receives calculator key events.
            let steps = [(0.155, 0.617, 14), (0.844, 0.822, 81), (0.385, 0.719, 12)];
            for clip in [Clip::Enter, Clip::CatchBreath, Clip::Leave] {
                if clip == Clip::CatchBreath {
                    for (x, y, key) in steps {
                        let to = (x * w - tx * unit, y * h + ty * unit);
                        let start = Instant::now();
                        loop {
                            if stop.load(Relaxed) {
                                return Ok(false);
                            }
                            let t = (start.elapsed().as_secs_f32() / 0.145).min(1.);
                            let s = t * t * (3. - 2. * t);
                            draw(
                                hands::WAVE + ((t * 8.) as usize).min(hands::STEPS - 1),
                                (
                                    from.0 + (to.0 - from.0) * s,
                                    from.1 + (to.1 - from.1) * s
                                        - 65. * (t * std::f32::consts::PI).sin(),
                                ),
                            )?;
                            if t >= 1. {
                                break;
                            }
                            thread::sleep(Duration::from_millis(12));
                        }
                        for i in (0..hands::STEPS).step_by(2) {
                            draw(hands::WAVE + hands::STEPS + i, to)?;
                            thread::sleep(Duration::from_millis(11))
                        }
                        if focused() != Some((w, h)) || stop.load(Relaxed) {
                            return Ok(false);
                        }
                        // Send each key to the focused phone app without starting a shell per key.
                        let accepted = java::attached("phone key", |env| {
                            let now = super::super::media::now() / 1000;
                            for action in [0, 1] {
                                let event = env.new_object(
                                    "android/view/KeyEvent",
                                    "(JJIIIIIIII)V",
                                    &[
                                        now.into(),
                                        now.into(),
                                        action.into(),
                                        key.into(),
                                        0.into(),
                                        0.into(),
                                        JValue::Int(-1),
                                        0.into(),
                                        0.into(),
                                        JValue::Int(0x101),
                                    ],
                                )?;
                                env.run(&event, "setDisplayId", "(I)V", &[0.into()])?;
                                if !env
                                    .call_method(
                                        &input,
                                        "injectInputEvent",
                                        "(Landroid/view/InputEvent;I)Z",
                                        &[(&event).into(), 0.into()],
                                    )?
                                    .z()?
                                {
                                    return Ok(false);
                                }
                            }
                            Ok(true)
                        });
                        if accepted != Some(true) {
                            return Ok(false);
                        }
                        crate::log(&format!(
                            "phone demo input at {} ms",
                            begun.elapsed().as_millis()
                        ));
                        thread::sleep(Duration::from_millis(30));
                        from = to;
                    }
                    for i in 1..=9 {
                        let t = i as f32 / 9.;
                        draw(
                            hands::WAVE + hands::STEPS - 1,
                            (
                                from.0 + (home.0 - from.0) * t,
                                from.1 + (home.1 - from.1) * t,
                            ),
                        )?;
                        thread::sleep(Duration::from_millis(16));
                    }
                }
                let start = Instant::now();
                // The phone goes straight from catching its breath to waving.
                let offset = if clip == Clip::Leave {
                    Clip::wave_start_ms()
                } else {
                    0
                };
                let speed = if clip == Clip::Enter { 3 } else { 1 };
                while !stop.load(Relaxed)
                    && offset + (start.elapsed().as_millis() as u64) * speed < clip.duration()
                {
                    let (frame, ms) =
                        clip.sample(offset + start.elapsed().as_millis() as u64 * speed);
                    draw(frame, home)?;
                    thread::sleep(Duration::from_millis(ms.div_ceil(speed)));
                }
            }
            Ok(!stop.load(Relaxed))
        });
        glass.drop(env);
        Ok(result.unwrap_or(false))
    })
    .unwrap_or(false)
}

pub fn unlocked() -> bool {
    java::attached("phone display state", super::super::power::interactive) == Some(true)
        && run(&["dumpsys", "window", "policy"])
            .lines()
            .any(|l| l.trim() == "showing=false")
}

pub(super) fn phone_size() -> Option<(i32, i32)> {
    crate::panel::phone_size(&run(&["dumpsys", "window", "displays"]))
}
