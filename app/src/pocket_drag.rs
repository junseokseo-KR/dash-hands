//! Drag Pocket using raw screen coordinates. Moving the window changes local
//! coordinates under a stationary finger, so local deltas would oscillate.
use super::*;

type Point = (i32, i32);

#[derive(Default)]
pub(super) struct Drag {
    // Retain the user's preferred offset when the IME or a wider pill temporarily
    // forces the window to move. Only another drag changes this preference.
    preferred: Option<Point>,
    finger: Option<Finger>,
}

impl Drag {
    pub(super) fn touching(&self) -> bool {
        self.finger.is_some()
    }
}

struct Finger {
    down: Point,
    start: Point,
    bounds: Bounds,
    slop: i32,
    moved: bool,
}

struct Bounds {
    left: i32,
    right: i32,
    top: i32,
    bottom: i32,
}

impl Bounds {
    fn clamp(&self, (x, y): Point) -> Point {
        (
            x.clamp(self.left, self.right),
            y.clamp(self.top, self.bottom),
        )
    }

    fn rest(&self, dp: f32) -> Point {
        // Leave the launcher dock free below Follow, in addition to the
        // navigation bar (or keyboard) already excluded from the bounds.
        self.clamp((self.right, self.bottom - (100. * dp).round() as i32))
    }
}

pub(super) fn attach(env: &mut JNIEnv, this: &JObject, logo: &JObject) -> Result<()> {
    env.run(
        logo,
        "setOnTouchListener",
        "(Landroid/view/View$OnTouchListener;)V",
        &[this.into()],
    )?;
    let observer = env.call(
        logo,
        "getViewTreeObserver",
        "()Landroid/view/ViewTreeObserver;",
        &[],
    )?;
    env.run(
        &observer,
        "addOnGlobalLayoutListener",
        "(Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;)V",
        &[this.into()],
    )
}

fn window<'a>(env: &mut JNIEnv<'a>, this: &JObject) -> Result<JObject<'a>> {
    env.call(this, "getWindow", "()Landroid/view/Window;", &[])
}

fn attrs<'a>(env: &mut JNIEnv<'a>, window: &JObject) -> Result<JObject<'a>> {
    env.call(
        window,
        "getAttributes",
        "()Landroid/view/WindowManager$LayoutParams;",
        &[],
    )
}

fn offset(env: &mut JNIEnv, params: &JObject) -> Result<Point> {
    Ok((
        env.get_field(params, "x", "I")?.i()?,
        env.get_field(params, "y", "I")?.i()?,
    ))
}

fn move_to(env: &mut JNIEnv, this: &JObject, at: Point) -> Result<()> {
    let window = window(env, this)?;
    let params = attrs(env, &window)?;
    if offset(env, &params)? == at {
        return Ok(());
    }
    env.set_field(&params, "x", "I", at.0.into())?;
    env.set_field(&params, "y", "I", at.1.into())?;
    env.run(
        &window,
        "setAttributes",
        "(Landroid/view/WindowManager$LayoutParams;)V",
        &[(&params).into()],
    )
}

pub(super) fn reset(env: &mut JNIEnv, this: &JObject) -> Result<()> {
    move_to(env, this, (0, 0))
}

fn measured(env: &mut JNIEnv, this: &JObject) -> Result<Point> {
    let window = window(env, this)?;
    let decor = env.call(&window, "getDecorView", "()Landroid/view/View;", &[])?;
    Ok((
        env.int(&decor, "getWidth", "()I", &[])?,
        env.int(&decor, "getHeight", "()I", &[])?,
    ))
}

fn bounds(env: &mut JNIEnv, this: &JObject, (w, h): Point, edge: bool) -> Result<Bounds> {
    let wm = env.call(
        this,
        "getWindowManager",
        "()Landroid/view/WindowManager;",
        &[],
    )?;
    let metrics = env.call(
        &wm,
        "getCurrentWindowMetrics",
        "()Landroid/view/WindowMetrics;",
        &[],
    )?;
    let rect = env.call(&metrics, "getBounds", "()Landroid/graphics/Rect;", &[])?;
    let width = env.int(&rect, "width", "()I", &[])?;
    let height = env.int(&rect, "height", "()I", &[])?;
    let insets = env.call(
        &metrics,
        "getWindowInsets",
        "()Landroid/view/WindowInsets;",
        &[],
    )?;
    // The expanded panel already reserves a top margin. The smaller Follow
    // panel needs its own top limit while dragged. Gravity is TOP | CENTER_HORIZONTAL.
    let safe = env.call(
        &insets,
        "getInsets",
        "(I)Landroid/graphics/Insets;",
        &[JValue::Int(1 | 2 | 8 | 128)],
    )?;
    let room = ((width - w) / 2).max(0);
    let bottom = (height - h - env.get_field(&safe, "bottom", "I")?.i()?).max(0);
    Ok(Bounds {
        left: (env.get_field(&safe, "left", "I")?.i()? - room).min(0),
        right: (room - env.get_field(&safe, "right", "I")?.i()?).max(0),
        top: if edge {
            env.get_field(&safe, "top", "I")?.i()?.min(bottom)
        } else {
            0
        },
        bottom,
    })
}

pub(super) fn place(
    env: &mut JNIEnv,
    this: &JObject,
    drag: &mut Drag,
    width_dp: f32,
    edge: bool,
) -> Result<()> {
    let dp = density(env, this)?;
    let h = if edge { 74. } else { 208. };
    let area = bounds(
        env,
        this,
        ((width_dp * dp).round() as i32, (h * dp).round() as i32),
        edge,
    )?;
    let at = drag
        .preferred
        .unwrap_or(if edge { area.rest(dp) } else { (0, 0) });
    move_to(env, this, area.clamp(at))
}

// Re-clamp after the keyboard, caption or input mode changes the actual bounds.
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Quick_onGlobalLayout(mut env: JNIEnv, this: JObject) {
    java::check(&mut env, "pocket bounds", |env| {
        let Ok(mut current) = CURRENT.try_lock() else {
            return Ok(());
        };
        let Some(p) = current.as_mut() else {
            return Ok(());
        };
        if p.leaving
            || p.idle.is_some()
            || p.bridge.is_some()
            || (!p.waiting && p.drag.preferred.is_none() && !p.drag.touching())
            || !env.is_same_object(p.activity.as_obj(), &this)?
        {
            return Ok(());
        }
        let size = measured(env, &this)?;
        if size.0 <= 0 || size.1 <= 0 {
            return Ok(());
        }
        let area = bounds(env, &this, size, p.waiting)?;
        if let Some(finger) = &mut p.drag.finger {
            // Do not move under the finger. The next MotionEvent uses these
            // updated limits with its original screen-space drag anchor.
            finger.bounds = area;
            return Ok(());
        }
        let at = match p.drag.preferred {
            Some(at) => at,
            None => area.rest(density(env, &this)?),
        };
        move_to(env, &this, area.clamp(at))
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Quick_onTouch(
    mut env: JNIEnv,
    this: JObject,
    view: JObject,
    event: JObject,
) -> jni::sys::jboolean {
    java::check(&mut env, "pocket drag", |env| {
        let mut current = CURRENT.lock().unwrap();
        let Some(p) = current.as_mut() else {
            return Ok(false);
        };
        if p.leaving || !env.is_same_object(p.activity.as_obj(), &this)? {
            return Ok(false);
        }
        let action = env.int(&event, "getActionMasked", "()I", &[])?;
        let x = env.call_method(&event, "getRawX", "()F", &[])?.f()?.round() as i32;
        let y = env.call_method(&event, "getRawY", "()F", &[])?.f()?.round() as i32;
        let drag = &mut p.drag;
        match action {
            0 => {
                if p.idle.is_some() {
                    return Ok(false);
                }
                let config = env
                    .call_static_method(
                        "android/view/ViewConfiguration",
                        "get",
                        "(Landroid/content/Context;)Landroid/view/ViewConfiguration;",
                        &[(&this).into()],
                    )?
                    .l()?;
                let slop = env.int(&config, "getScaledTouchSlop", "()I", &[])?;
                let window = window(env, &this)?;
                let params = attrs(env, &window)?;
                let size = measured(env, &this)?;
                drag.finger = Some(Finger {
                    down: (x, y),
                    start: offset(env, &params)?,
                    bounds: bounds(env, &this, size, p.waiting)?,
                    slop,
                    moved: false,
                });
            }
            1 | 2 => {
                let Some(f) = drag.finger.as_mut() else {
                    return Ok(true);
                };
                let (dx, dy) = (x - f.down.0, y - f.down.1);
                f.moved |= dx * dx + dy * dy > f.slop * f.slop;
                if f.moved {
                    let at = f.bounds.clamp((f.start.0 + dx, f.start.1 + dy));
                    drag.preferred = Some(at);
                    move_to(env, &this, at)?;
                }
                if action == 1 {
                    let click = !f.moved;
                    drag.finger = None;
                    // performClick re-enters Quick.onClick synchronously.
                    drop(current);
                    if click {
                        env.run(&view, "performClick", "()Z", &[])?
                    }
                }
            }
            // Cancel multi-touch rather than jumping to a second pointer.
            _ => drag.finger = None,
        }
        Ok(true)
    })
    .unwrap_or(false) as jni::sys::jboolean
}
