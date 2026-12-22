//! The car screen. Android Auto draws each part of it on a private display of its own. This joins them into
//! one picture for Skydive, sends touches to the right one, and lays Hands and a line of text over them.

use super::media::Video;
use crate::{java::{self, Java}, layout::{Display, Part, Reader, SERVICE}};
use jni::{JNIEnv, errors::Result, objects::{GlobalRef, JObject, JValue}, sys::jobject};
use skydive::pointer::{Device, Key, Touch};
use std::{collections::HashMap, ffi::c_void, process::Command, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, thread, time::{Duration, Instant}};

#[repr(C)] struct Buffer { w: i32, h: i32, stride: i32, format: i32, bits: *mut u8, reserved: [u32; 6] }
#[link(name = "android")]
unsafe extern "C" {
    fn ANativeWindow_fromSurface(env: *mut c_void, surface: jobject) -> *mut c_void;
    fn ANativeWindow_toSurface(env: *mut c_void, window: *mut c_void) -> jobject;
    fn ANativeWindow_setBuffersGeometry(w: *mut c_void, width: i32, height: i32, format: i32) -> i32;
    fn ANativeWindow_lock(w: *mut c_void, out: *mut Buffer, dirty: *mut c_void) -> i32;
    fn ANativeWindow_unlockAndPost(w: *mut c_void) -> i32;
}

pub fn run(command: &[&str]) -> String {
    Command::new(command[0]).args(&command[1..]).output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default()
}

// ---- layers

const TRANSACTION: &str = "android/view/SurfaceControl$Transaction";
const CONTROL: &str = "Landroid/view/SurfaceControl;";
/// All changes of one transaction appear together.
struct Change<'a, 'e> { env: &'a mut JNIEnv<'e>, it: JObject<'e> }
impl<'a, 'e> Change<'a, 'e> {
    fn new(env: &'a mut JNIEnv<'e>) -> Result<Self> { let it = env.new_object(TRANSACTION, "()V", &[])?; Ok(Change { env, it }) }
    fn set(&mut self, name: &str, types: &str, on: &JObject, args: &[JValue]) -> Result<()> {
        let mut all = vec![JValue::from(on)];
        all.extend_from_slice(args);
        self.env.run(&self.it, name, &format!("({CONTROL}{types})L{TRANSACTION};"), &all)
    }
    fn place(&mut self, on: &JObject, x: f32, y: f32) -> Result<()> { self.set("setPosition", "FF", on, &[x.into(), y.into()]) }
    fn show(&mut self, on: &JObject, yes: bool) -> Result<()> { self.set("setVisibility", "Z", on, &[yes.into()]) }
    fn apply(self) -> Result<()> { self.env.run(&self.it, "apply", "()V", &[])?; self.env.run(&self.it, "close", "()V", &[]) }
}

fn control<'a>(env: &mut JNIEnv<'a>, name: &str, size: Option<(i32, i32)>) -> Result<JObject<'a>> {
    const B: &str = "android/view/SurfaceControl$Builder";
    let (builder, name) = (env.new_object(B, "()V", &[])?, env.text(name)?);
    env.run(&builder, "setName", &format!("(Ljava/lang/String;)L{B};"), &[(&name).into()])?;
    if let Some((w, h)) = size {
        env.run(&builder, "setBufferSize", &format!("(II)L{B};"), &[w.into(), h.into()])?;
        env.run(&builder, "setFormat", &format!("(I)L{B};"), &[JValue::Int(-3)])?;
    }
    env.call(&builder, "build", &format!("(){CONTROL}"), &[])
}

/// A layer with pixels, on top of everything on one display.
struct Glass { control: GlobalRef, surface: GlobalRef, window: *mut c_void }
unsafe impl Send for Glass {}
impl Glass {
    fn new(env: &mut JNIEnv, name: &str, display: i32, w: i32, h: i32) -> Result<Glass> {
        let layer = control(env, name, Some((w, h)))?;
        let mut c = Change::new(env)?;
        c.set("setLayerStack", "I", &layer, &[display.into()])?;
        c.set("setLayer", "I", &layer, &[JValue::Int(i32::MAX - 10)])?;
        // Android refuses touches under a window it does not trust, even one that takes no input.
        if c.set("setTrustedOverlay", "Z", &layer, &[true.into()]).is_err() {
            c.env.exception_clear()?;
            c.set("setTrustedOverlay", "I", &layer, &[JValue::Int(2)])?;
        }
        c.apply()?;
        let surface = env.new_object("android/view/Surface", format!("({CONTROL})V"), &[(&layer).into()])?;
        let window = unsafe { ANativeWindow_fromSurface(env.get_raw().cast(), surface.as_raw()) };
        unsafe { ANativeWindow_setBuffersGeometry(window, w, h, 1) };
        Ok(Glass { control: env.new_global_ref(layer)?, surface: env.new_global_ref(surface)?, window })
    }
    fn paint(&self, pixels: &[u8], w: usize) {
        let mut b = Buffer { w: 0, h: 0, stride: 0, format: 0, bits: std::ptr::null_mut(), reserved: [0; 6] };
        unsafe {
            if ANativeWindow_lock(self.window, &mut b, std::ptr::null_mut()) != 0 { return }
            for (y, row) in pixels.chunks(w * 4).enumerate().take(b.h as usize) { std::ptr::copy_nonoverlapping(row.as_ptr(), b.bits.add(y * b.stride as usize * 4), row.len().min(b.stride as usize * 4)) }
            ANativeWindow_unlockAndPost(self.window);
        }
    }
    fn drop(self, env: &mut JNIEnv) {
        unsafe { super::media::ANativeWindow_release(self.window) };
        let _ = env.run(self.surface.as_obj(), "release", "()V", &[]);
        let _ = remove(env, self.control.as_obj());
    }
}
fn remove(env: &mut JNIEnv, layer: &JObject) -> Result<()> {
    let mut c = Change::new(env)?;
    c.set("reparent", CONTROL, layer, &[(&JObject::null()).into()])?;
    c.apply()?;
    env.run(layer, "release", "()V", &[])
}

/// Black over the phone's own screen. An OLED panel shows black by switching its pixels off.
pub struct Curtain(Glass);
impl Curtain {
    pub fn new(env: &mut JNIEnv) -> Result<Curtain> {
        const SIDE: i32 = 8;
        let glass = Glass::new(env, "Dashhands dark", 0, SIDE, SIDE)?;
        glass.paint(&[0, 0, 0, 255].repeat((SIDE * SIDE) as usize), SIDE as usize);
        let mut c = Change::new(env)?;
        c.set("setScale", "FF", glass.control.as_obj(), &[JValue::Float(1000.), JValue::Float(1000.)])?;
        c.apply()?;
        Ok(Curtain(glass))
    }
    pub fn show(&self, env: &mut JNIEnv, yes: bool) -> Result<()> {
        let mut c = Change::new(env)?;
        c.show(self.0.control.as_obj(), yes)?;
        c.apply()
    }
    pub fn open(self, env: &mut JNIEnv) { self.0.drop(env) }
}

// ---- Hands

static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/hands.bin"));
fn picture(index: usize) -> Vec<u8> {
    let mut at = PACKED;
    for i in 0.. {
        let (size, rest) = at.split_at(4);
        let size = u32::from_le_bytes(size.try_into().unwrap()) as usize;
        if i == index { return miniz_oxide::inflate::decompress_to_vec(&rest[..size]).unwrap() }
        at = &rest[size..];
    }
    unreachable!()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mood { Hidden, Listen, Move, Press, Cheer }

struct Hands { mood: Mood, from: (f32, f32), to: (f32, f32), start: Instant, time: Duration, pressed: Option<Instant>, cheer: Option<Instant> }
impl Hands {
    fn place(&self) -> (f32, f32) {
        if self.time.is_zero() { return self.to }
        let t = (self.start.elapsed().as_secs_f32() / self.time.as_secs_f32()).min(1.);
        let t = 1. - (1. - t).powi(3);
        (self.from.0 + (self.to.0 - self.from.0) * t, self.from.1 + (self.to.1 - self.from.1) * t)
    }
}

struct Inner {
    parts: Vec<Part>, glasses: HashMap<i32, Glass>, caption: Option<(i32, Glass)>, mirrors: Vec<GlobalRef>,
    hands: Hands, text: Option<(String, Instant)>, changed: bool, down: Option<(Part, i64)>,
}

pub struct Car { pub width: i32, pub height: i32, inner: Mutex<Inner>, root: GlobalRef, virtual_display: GlobalRef, input: GlobalRef, windows: GlobalRef, alive: AtomicBool }

/// The size of the car screen, or None when no car is connected.
pub fn size() -> Option<(i32, i32)> {
    let dump = run(&["dumpsys", "activity", "service", SERVICE]);
    let reader = Reader::default();
    let shown = reader.shown(&dump);
    let size = (shown.iter().map(|r| r.right).max()?, shown.iter().map(|r| r.bottom).max()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

const CAPTION: (i32, i32) = (1100, 172);
pub static LOOK: Mutex<Option<crate::look::Look>> = Mutex::new(None);
pub fn look() -> crate::look::Look { LOOK.lock().unwrap().unwrap_or_default() }
/// Hands is drawn this large on a screen 480 high.
const HANDS: f32 = 105. / 480.;

impl Car {
    /// `picture` receives the car screen, scaled to `w` by `h`.
    pub fn open(video: &Video, w: i32, h: i32, (width, height): (i32, i32)) -> Option<Arc<Car>> {
        let window = video.window;
        let car = java::attached("car screen", |env| {
            let surface = unsafe { JObject::from_raw(ANativeWindow_toSurface(env.get_raw().cast(), window)) };
            let context = super::context(env)?;
            let manager = env.new_object("android/hardware/display/DisplayManager", "(Landroid/content/Context;)V", &[(&context).into()])?;
            let name = env.text("Dashhands")?;
            // Presentation, own content only, trusted. Not public: public displays go off together with the phone's.
            let flags = 2 | 8 | 1 << 10;
            let display = env.call(&manager, "createVirtualDisplay", "(Ljava/lang/String;IIILandroid/view/Surface;I)Landroid/hardware/display/VirtualDisplay;",
                &[(&name).into(), w.into(), h.into(), JValue::Int(160), (&surface).into(), JValue::Int(flags)])?;
            let shown = env.call(&display, "getDisplay", "()Landroid/view/Display;", &[])?;
            let id = env.int(&shown, "getDisplayId", "()I", &[])?;
            let root = control(env, "Dashhands picture", None)?;
            let mut c = Change::new(env)?;
            c.set("setLayerStack", "I", &root, &[id.into()])?;
            c.set("setScale", "FF", &root, &[JValue::Float(w as f32 / width as f32), JValue::Float(h as f32 / height as f32)])?;
            c.show(&root, true)?;
            c.apply()?;
            let input = env.call_static_method("android/hardware/input/InputManagerGlobal", "getInstance", "()Landroid/hardware/input/InputManagerGlobal;", &[])?.l()?;
            let service = env.text("window")?;
            let binder = env.call_static_method("android/os/ServiceManager", "getService", "(Ljava/lang/String;)Landroid/os/IBinder;", &[(&service).into()])?.l()?;
            let windows = env.call_static_method("android/view/IWindowManager$Stub", "asInterface", "(Landroid/os/IBinder;)Landroid/view/IWindowManager;", &[(&binder).into()])?.l()?;
            let now = Instant::now();
            let middle = (width as f32 / 2., height as f32 * 0.55);
            Ok(Car { width, height, root: env.new_global_ref(root)?, virtual_display: env.new_global_ref(display)?, input: env.new_global_ref(input)?, windows: env.new_global_ref(windows)?,
                alive: AtomicBool::new(true), inner: Mutex::new(Inner { parts: Vec::new(), glasses: HashMap::new(), caption: None, mirrors: Vec::new(), text: None, changed: false, down: None,
                    hands: Hands { mood: Mood::Hidden, from: middle, to: middle, start: now, time: Duration::ZERO, pressed: None, cheer: None } }) })
        })?;
        let car = Arc::new(car);
        car.follow();
        let animated = car.clone();
        thread::spawn(move || animated.animate());
        Some(car)
    }

    pub fn close(&self) {
        self.alive.store(false, Relaxed);
        java::attached("close car screen", |env| {
            let mut inner = self.inner.lock().unwrap();
            for (_, glass) in inner.glasses.drain() { glass.drop(env) }
            if let Some((_, glass)) = inner.caption.take() { glass.drop(env) }
            for mirror in inner.mirrors.drain(..) { let _ = remove(env, mirror.as_obj()); }
            remove(env, self.root.as_obj())?;
            env.run(self.virtual_display.as_obj(), "release", "()V", &[])
        });
    }

    /// Android Auto opens and closes displays all the time. Looks for changes until the car is closed.
    fn follow(self: &Arc<Self>) {
        let reader = Reader::default();
        let look = move |car: &Car, state: &mut (String, Vec<Display>, u32)| {
            let dump = run(&["dumpsys", "activity", "service", SERVICE]);
            let line = reader.windows(&dump).unwrap_or("").to_string();
            // A covered display switches off a moment after the new one appears, so look again for a while.
            if line != state.0 { state.2 = 6 }
            if state.2 > 0 { state.2 -= 1; state.1 = reader.displays(&run(&["dumpsys", "display"])) }
            let (parts, whole) = reader.parts(&dump, &state.1);
            state.0 = line;
            if !whole { state.2 = state.2.max(1) }
            java::attached("layout", |env| car.arrange(env, parts));
        };
        let mut state = (String::new(), Vec::new(), 0);
        look(self, &mut state);
        let car = self.clone();
        thread::spawn(move || while car.alive.load(Relaxed) { thread::sleep(Duration::from_millis(300)); look(&car, &mut state) });
    }

    fn arrange(&self, env: &mut JNIEnv, parts: Vec<Part>) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        if parts == inner.parts || !self.alive.load(Relaxed) { return Ok(()) }
        let mut mirrors = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            let mirror = env.new_object("android/view/SurfaceControl", "()V", &[])?;
            if !env.call_method(self.windows.as_obj(), "mirrorDisplay", format!("(I{CONTROL})Z"), &[part.display.into(), (&mirror).into()])?.z()? {
                crate::log(&format!("display {} cannot be copied", part.display));
                continue;
            }
            let s = part.shown;
            let crop = env.new_object("android/graphics/Rect", "(IIII)V", &[(s.left - part.left).into(), (s.top - part.top).into(), (s.right - part.left).into(), (s.bottom - part.top).into()])?;
            let mut c = Change::new(env)?;
            c.set("reparent", CONTROL, &mirror, &[self.root.as_obj().into()])?;
            c.set("setLayer", "I", &mirror, &[JValue::Int((parts.len() - i) as i32)])?;
            c.set("setCrop", "Landroid/graphics/Rect;", &mirror, &[(&crop).into()])?;
            c.place(&mirror, part.left as f32, part.top as f32)?;
            c.show(&mirror, true)?;
            c.apply()?;
            mirrors.push(env.new_global_ref(mirror)?);
        }
        for old in std::mem::replace(&mut inner.mirrors, mirrors) { let _ = remove(env, old.as_obj()); }
        let gone: Vec<i32> = inner.glasses.keys().copied().filter(|d| !parts.iter().any(|p| p.display == *d)).collect();
        for display in gone { if let Some(glass) = inner.glasses.remove(&display) { glass.drop(env) } }
        for part in &parts { if !inner.glasses.contains_key(&part.display) {
            let glass = Glass::new(env, "Dashhands cursor", part.display, hands::SIZE as i32, hands::SIZE as i32)?;
            let scale = self.height as f32 * HANDS / hands::SIZE as f32;
            let mut c = Change::new(env)?;
            c.set("setScale", "FF", glass.control.as_obj(), &[scale.into(), scale.into()])?;
            c.apply()?;
            inner.glasses.insert(part.display, glass);
        } }
        crate::log(&format!("car screen: {}", parts.iter().map(|p| format!("{}#{} {:?}", p.name, p.display, (p.shown.left, p.shown.top, p.shown.right, p.shown.bottom))).collect::<Vec<_>>().join(", ")));
        inner.parts = parts;
        inner.changed = true;
        let text = inner.text.clone();
        self.write(env, &mut inner, text.as_ref().map(|t| t.0.as_str()))
    }

    /// True once after the windows have changed.
    pub fn changed(&self) -> bool { std::mem::take(&mut self.inner.lock().unwrap().changed) }

    pub fn mood(&self, mood: Mood) {
        let mut inner = self.inner.lock().unwrap();
        inner.hands.mood = mood;
        if mood == Mood::Cheer { inner.hands.cheer = Some(Instant::now()) }
    }

    /// Shows a line at the bottom of the largest part for a while, or takes it away.
    pub fn say(&self, text: &str) {
        java::attached("caption", |env| {
            let mut inner = self.inner.lock().unwrap();
            inner.text = (!text.is_empty()).then(|| (text.into(), Instant::now() + Duration::from_millis(2500 + 90 * text.chars().count().min(80) as u64)));
            self.write(env, &mut inner, (!text.is_empty()).then_some(text))
        });
    }

    fn write(&self, env: &mut JNIEnv, inner: &mut Inner, text: Option<&str>) -> Result<()> {
        let part = inner.parts.iter().max_by_key(|p| p.shown.area()).cloned();
        if let Some((_, old)) = inner.caption.take_if(|(d, _)| text.is_none() || part.as_ref().is_none_or(|p| p.display != *d)) { old.drop(env) }
        let (Some(text), Some(part)) = (text, part) else { return Ok(()) };
        if inner.caption.is_none() { inner.caption = Some((part.display, Glass::new(env, "Dashhands text", part.display, CAPTION.0, CAPTION.1)?)) }
        let glass = &inner.caption.as_ref().unwrap().1;
        let scale = self.height as f32 / 480. * look().points as f32 / 40.;
        let room = (part.shown.right - part.shown.left) as f32 * 0.97 / scale;
        glass.paint(&super::text::draw(text, CAPTION.0 as usize, CAPTION.1 as usize, room, look()), CAPTION.0 as usize);
        let mut c = Change::new(env)?;
        let on = glass.control.as_obj();
        c.set("setScale", "FF", on, &[scale.into(), scale.into()])?;
        c.place(on, (part.shown.left + part.shown.right) as f32 / 2. - part.left as f32 - CAPTION.0 as f32 * scale / 2., (part.shown.bottom - part.top) as f32 - (CAPTION.1 as f32 + 8.) * scale)?;
        c.show(on, true)?;
        c.apply()
    }

    fn animate(&self) {
        java::attached("cursor", |env| {
            let (mut sprite, mut shown, mut last) = (usize::MAX, HashMap::<i32, (usize, i32, i32, bool)>::new(), Mood::Hidden);
            let (mut kind, mut frame, begun, mut turned) = (Mood::Listen, 0usize, Instant::now(), Instant::now());
            let mut pixels = Vec::new();
            while self.alive.load(Relaxed) {
                thread::sleep(Duration::from_millis(16));
                let mut inner = self.inner.lock().unwrap();
                if inner.text.as_ref().is_some_and(|t| t.1 < Instant::now()) { inner.text = None; env.with_local_frame(16, |env| self.write(env, &mut inner, None))? }
                let h = &mut inner.hands;
                if h.cheer.is_some_and(|c| c.elapsed() > Duration::from_millis(900)) { h.cheer = None; if h.mood == Mood::Cheer { h.mood = Mood::Listen } }
                let mood = if h.pressed.is_some_and(|p| p.elapsed() < Duration::from_millis(260)) { Mood::Press } else if h.mood == Mood::Press { Mood::Move } else { h.mood };
                if mood != Mood::Hidden && mood != kind && turned.elapsed() > Duration::from_millis(80) { kind = mood; frame = 0; turned = Instant::now() }
                if last == Mood::Hidden && mood != last { kind = mood }
                last = mood;
                // One new picture every other round.
                let step = (turned.elapsed().as_millis() as usize / 16).min(hands::STEPS - 1);
                let steps = |group: usize| hands::WAVE + group * hands::STEPS + step;
                let next = match kind {
                    Mood::Move => steps(0), Mood::Press => steps(1), Mood::Cheer => steps(2),
                    _ if frame == 0 && step < hands::STEPS - 1 => steps(3),
                    _ => { frame = 1; (begun.elapsed().as_millis() / 90) as usize % hands::WAVE }
                };
                if next != sprite { sprite = next; pixels = picture(next) }
                let (x, y) = h.place();
                let bounce = match kind { Mood::Cheer => (h.cheer.map_or(0., |c| c.elapsed().as_secs_f32() * 7.).sin().abs()) * 10., _ => 0. } * self.height as f32 / 480.;
                let unit = self.height as f32 * HANDS / hands::SPAN;
                let (tx, ty) = hands::tip();
                let half = self.height as f32 * HANDS / 2.;
                let (left, top) = (x - tx * unit - half, y + ty * unit - half - bounce);
                let parts = inner.parts.clone();
                env.with_local_frame(16, |env| {
                    for part in &parts {
                        let Some(glass) = inner.glasses.get(&part.display) else { continue };
                        let s = part.shown;
                        let seen = mood != Mood::Hidden && left + 2. * half > s.left as f32 && left < s.right as f32 && top + 2. * half > s.top as f32 && top < s.bottom as f32;
                        let now = (sprite, left as i32, top as i32, seen);
                        let old = shown.insert(part.display, now);
                        if old == Some(now) || (!seen && old.is_some_and(|o| !o.3)) { continue }
                        if seen && old.is_none_or(|o| o.0 != sprite || !o.3) { glass.paint(&pixels, hands::SIZE) }
                        let mut c = Change::new(env)?;
                        c.place(glass.control.as_obj(), left - part.left as f32, top - part.top as f32)?;
                        if old.is_none_or(|o| o.3 != seen) { c.show(glass.control.as_obj(), seen)? }
                        c.apply()?;
                    }
                    Ok::<(), jni::errors::Error>(())
                })?;
                shown.retain(|d, _| parts.iter().any(|p| p.display == *d));
            }
            Ok(())
        });
    }

    fn inject(&self, env: &mut JNIEnv, event: &JObject, display: i32) -> Result<bool> {
        env.run(event, "setDisplayId", "(I)V", &[display.into()])?;
        env.call_method(self.input.as_obj(), "injectInputEvent", "(Landroid/view/InputEvent;I)Z", &[event.into(), 0.into()])?.z()
    }
}

impl Device for &Car {
    fn touch(&mut self, kind: Touch, x: f32, y: f32) -> bool {
        let now = super::media::now() / 1000;
        let mut inner = self.inner.lock().unwrap();
        if kind == Touch::Down {
            inner.down = inner.parts.iter().find(|p| p.shown.has(x, y)).cloned().map(|p| (p, now));
            inner.hands.pressed = Some(Instant::now());
        } else if kind == Touch::Move { inner.hands.pressed = Some(Instant::now()); if inner.hands.time.is_zero() || inner.hands.to != (x, y) { inner.hands.to = (x, y); inner.hands.time = Duration::ZERO } }
        let Some((part, down)) = inner.down.clone() else { return false };
        if matches!(kind, Touch::Up | Touch::Cancel) { inner.down = None }
        drop(inner);
        java::attached("touch", |env| {
            let action = match kind { Touch::Down => 0, Touch::Up => 1, Touch::Move => 2, Touch::Cancel => 3 };
            let (x, y) = ((x - part.left as f32).clamp(0., part.w as f32 - 1.), (y - part.top as f32).clamp(0., part.h as f32 - 1.));
            let event = env.call_static_method("android/view/MotionEvent", "obtain", "(JJIFFFFIFFII)Landroid/view/MotionEvent;",
                &[JValue::Long(down), JValue::Long(now), action.into(), x.into(), y.into(), 1f32.into(), 1f32.into(), 0.into(), 1f32.into(), 1f32.into(), 0.into(), 0.into()])?.l()?;
            env.run(&event, "setSource", "(I)V", &[JValue::Int(0x1002)])?;
            let ok = self.inject(env, &event, part.display)?;
            env.run(&event, "recycle", "()V", &[])?;
            Ok(ok)
        }).unwrap_or(false)
    }

    /// Keys go to the largest part, which is the app in front.
    fn key(&mut self, key: Key) -> bool {
        let Some(display) = self.inner.lock().unwrap().parts.iter().max_by_key(|p| p.shown.area()).map(|p| p.display) else { return false };
        let code = match key { Key::Back => 4, Key::Up => 19, Key::Down => 20, Key::Left => 21, Key::Right => 22, Key::Enter => 66, Key::Tab => 61 };
        java::attached("key", |env| {
            let now = super::media::now() / 1000;
            for action in [0, 1] {
                let event = env.new_object("android/view/KeyEvent", "(JJIIIIIIII)V", &[JValue::Long(now), JValue::Long(now), action.into(), code.into(), 0.into(), 0.into(), JValue::Int(-1), 0.into(), 0.into(), JValue::Int(0x101)])?;
                if !self.inject(env, &event, display)? { return Ok(false) }
            }
            Ok(true)
        }).unwrap_or(false)
    }

    // A desktop shortcut has no reliable vehicle equivalent. The model must click the visible launcher.
    fn home(&mut self) -> bool { false }

    fn aim(&mut self, x: f32, y: f32) {
        let mut inner = self.inner.lock().unwrap();
        let h = &mut inner.hands;
        let from = h.place();
        let far = ((x - from.0).powi(2) + (y - from.1).powi(2)).sqrt() / self.height as f32;
        (h.from, h.to, h.start) = (from, (x, y), Instant::now());
        h.time = if far < 0.01 { Duration::ZERO } else { Duration::from_millis((70. + far * 130.).min(240.) as u64) };
        h.mood = Mood::Move;
    }
    fn travel(&self) -> Duration { let inner = self.inner.lock().unwrap(); inner.hands.time.saturating_sub(inner.hands.start.elapsed()) }
}
