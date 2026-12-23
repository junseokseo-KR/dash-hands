//! The car screen. Android Auto draws each part of it on a private display of its own. This joins them into
//! one picture for Skydive, sends touches to the right one, and lays Hands and a line of text over them.

pub(super) mod projection;
pub(super) mod phone;
use super::media::Video;
use crate::{java::{self, Java}, layout::{Display, Part, Reader, SERVICE, ACTIVE_POLL, poll_delay}};
use jni::{JNIEnv, errors::Result, objects::{GlobalRef, JObject, JValue}, sys::jobject};
use skydive::pointer::{Device, Key, Touch};
use std::{collections::HashMap, ffi::c_void, process::Command, sync::{Arc, Condvar, Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, thread, time::{Duration, Instant}};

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
    Command::new(command[0]).args(&command[1..]).output().map(|o| {
        String::from_utf8(o.stdout).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
    }).unwrap_or_default()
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
    fn paint(&self, pixels: &[u8], w: usize) -> bool {
        let mut b = Buffer { w: 0, h: 0, stride: 0, format: 0, bits: std::ptr::null_mut(), reserved: [0; 6] };
        unsafe {
            if ANativeWindow_lock(self.window, &mut b, std::ptr::null_mut()) != 0 { return false }
            for (y, row) in pixels.chunks(w * 4).enumerate().take(b.h as usize) { std::ptr::copy_nonoverlapping(row.as_ptr(), b.bits.add(y * b.stride as usize * 4), row.len().min(b.stride as usize * 4)) }
            ANativeWindow_unlockAndPost(self.window)==0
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
pub enum Mood { Hidden, Listen, Move, Press, Cheer, Leave }

struct Hands { mood: Mood, from: (f32, f32), to: (f32, f32), start: Instant, time: Duration, pressed: Option<Instant>, cheer: Option<Instant>, return_to: Option<(f32, f32)>, diameter: Option<f32>, pose_epoch:u64, first_frame: Option<std::sync::mpsc::Sender<()>> }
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

#[derive(Default)]
struct Layout {
    reader: Reader,
    windows: String,
    displays: Vec<Display>,
    settling: u8,
    checked: Option<Instant>,
}

pub struct Car {
    pub phone: bool,
    pub confirmation: Mutex<crate::layout::Confirmation>,
    pub width: i32, pub height: i32, inner: Mutex<Inner>, root: GlobalRef, virtual_display: GlobalRef,
    input: GlobalRef, windows: GlobalRef, alive: AtomicBool,
    layout: Mutex<Layout>, active: AtomicBool, wake: Condvar, redraw: Condvar,
}

pub struct Probe { pub size: (i32, i32), dump: String, at: Instant, pub phone: bool }

impl Probe {
    pub fn phone() -> Option<Self> {
        if !phone::unlocked() { return None }
        Some(Self { size:phone::phone_size()?, dump:String::new(), at:Instant::now(), phone:true })
    }
    pub fn can_listen(&self) -> bool {
        crate::wake::available(&self.dump)
    }
}

/// Reuse the windows that supplied the dimensions for the initial picture only.
pub fn probe() -> Option<Probe> {
    static READER: std::sync::OnceLock<Reader> = std::sync::OnceLock::new();
    let at = Instant::now();
    let dump = run(&["dumpsys", "activity", "service", SERVICE]);
    let reader = READER.get_or_init(Reader::default);
    let shown = reader.shown(&dump);
    let size = (shown.iter().map(|r| r.right).max()?, shown.iter().map(|r| r.bottom).max()?);
    (size.0 > 0 && size.1 > 0).then_some(Probe { size, dump, at, phone:false })
}

pub fn displays() -> String { run(&["dumpsys", "display"]) }

const CAPTION: (i32, i32) = (1100, 172);
pub static LOOK: Mutex<Option<crate::look::Look>> = Mutex::new(None);
pub fn look() -> crate::look::Look { LOOK.lock().unwrap().unwrap_or_default() }
/// Hands is drawn this large on a screen 480 high.
const HANDS: f32 = 105. / 480.;

impl Car {
    /// `picture` receives the car screen, scaled to `w` by `h`.
    pub fn open(video: &Video, w: i32, h: i32, probe: Probe, snapshot: thread::JoinHandle<String>) -> Option<Arc<Car>> {
        let (width, height) = probe.size;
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
            Ok(Car { phone:probe.phone, width, height, root: env.new_global_ref(root)?, virtual_display: env.new_global_ref(display)?, input: env.new_global_ref(input)?, windows: env.new_global_ref(windows)?,
                confirmation: Mutex::default(), layout: Mutex::default(), active: AtomicBool::new(false), wake: Condvar::new(), redraw: Condvar::new(),
                alive: AtomicBool::new(true), inner: Mutex::new(Inner { parts: Vec::new(), glasses: HashMap::new(), caption: None, mirrors: Vec::new(), text: None, changed: false, down: None,
                    hands: Hands { mood: Mood::Hidden, from: middle, to: middle, start: now, time: Duration::ZERO, pressed: None, cheer: None, return_to: None, diameter:None, pose_epoch:0, first_frame:None } }) })
        })?;
        let car = Arc::new(car);
        if probe.phone {
            let part=Part { name:"Phone".into(),display:0,left:0,top:0,w:width,h:height,
                shown:crate::layout::Rect{left:0,top:0,right:width,bottom:height} };
            if java::attached("phone display",|env|car.arrange(env,vec![part])).is_none()
                || car.inner.lock().unwrap().mirrors.is_empty() {
                car.close();
                return None
            }
        } else { car.follow(probe, snapshot.join().ok()?); }
        let animated = car.clone();
        thread::spawn(move || animated.animate());
        Some(car)
    }

    pub fn close(&self) {
        self.alive.store(false, Relaxed);
        self.wake.notify_one();
        self.redraw.notify_one();
        java::attached("close car screen", |env| {
            let mut inner = self.inner.lock().unwrap();
            for (_, glass) in inner.glasses.drain() { glass.drop(env) }
            if let Some((_, glass)) = inner.caption.take() { glass.drop(env) }
            for mirror in inner.mirrors.drain(..) { let _ = remove(env, mirror.as_obj()); }
            remove(env, self.root.as_obj())?;
            env.run(self.virtual_display.as_obj(), "release", "()V", &[])
        });
    }

    // Never hold the drawing lock during a dump. Recheck on input if the observer was idle.
    fn refresh(&self, layout: &mut Layout) {
        // Both snapshots are needed on startup and during display transitions.
        let (dump, snapshot) = thread::scope(|scope| {
            let pending = (layout.settling > 0 || layout.windows.is_empty()).then(|| scope.spawn(displays));
            let dump = run(&["dumpsys", "activity", "service", SERVICE]);
            (dump, pending.map(|job| job.join().unwrap()))
        });
        self.apply_snapshot(layout, dump, snapshot);
    }

    fn apply_snapshot(&self, layout: &mut Layout, dump: String, snapshot: Option<String>) {
        let line = layout.reader.windows(&dump).unwrap_or("");
        if line != layout.windows {
            layout.windows.clear();
            layout.windows.push_str(line);
            // A covered display switches off a moment after the new one appears.
            layout.settling = 6;
        }
        if layout.settling > 0 {
            layout.settling -= 1;
            layout.displays = layout.reader.displays(&snapshot.unwrap_or_else(displays));
        }
        let (parts, whole) = layout.reader.parts(&dump, &layout.displays);
        if !whole { layout.settling = layout.settling.max(1) }
        let ready = whole && !parts.is_empty();
        let visible = crate::layout::Destination::visible(&parts);
        let applied = java::attached("layout", |env| self.arrange(env, parts)).is_some();
        layout.checked = (ready && applied).then(Instant::now);
        self.confirmation.lock().unwrap().observe(visible.filter(|_| ready && applied));
    }

    fn before_input(&self) -> bool {
        if self.phone {
            self.end_thought();
            return self.alive.load(Relaxed) && self.phone_ready()
        }
        let mut layout = self.layout.lock().unwrap();
        if layout.checked.is_none_or(|at| at.elapsed() >= ACTIVE_POLL) { self.refresh(&mut layout) }
        self.active.store(true, Relaxed);
        self.wake.notify_one();
        layout.checked.is_some() && self.alive.load(Relaxed)
    }

    // Query the window service directly for each outgoing frame. KeyguardManager
    // itself needs an application runtime unavailable to app_process on Android 17.
    pub fn phone_unlocked(&self) -> bool {
        java::attached("phone lock", |env| {
            if !super::power::interactive(env)? { return Ok(false) }
            env.call_method(self.windows.as_obj(), "isKeyguardLocked", "()Z", &[])?.z().map(|locked| !locked)
        }).unwrap_or_else(phone::unlocked)
    }

    pub fn phone_ready(&self) -> bool {
        self.phone_unlocked() && phone::phone_size() == Some((self.width, self.height))
    }

    fn cursor_size(&self)->f32 {
        if self.phone {self.width.min(self.height) as f32 * 0.36} else {self.height as f32 * HANDS}
    }

    fn follow(self: &Arc<Self>, probe: Probe, snapshot: String) {
        {
            let mut layout = self.layout.lock().unwrap();
            if probe.at.elapsed() < ACTIVE_POLL {
                self.apply_snapshot(&mut layout, probe.dump, Some(snapshot));
                layout.checked = layout.checked.map(|_| probe.at);
            } else {
                self.refresh(&mut layout);
            }
        }
        let car = self.clone();
        thread::spawn(move || {
            let mut layout = car.layout.lock().unwrap();
            let mut last_action = Instant::now();
            while car.alive.load(Relaxed) {
                if car.active.swap(false, Relaxed) { last_action = Instant::now() }
                let wait = poll_delay(layout.settling > 0, last_action.elapsed(), layout.checked.map_or(Duration::ZERO, |at| at.elapsed()));
                let (guard, timeout) = car.wake.wait_timeout(layout, wait).unwrap();
                layout = guard;
                if timeout.timed_out() && car.alive.load(Relaxed) { car.refresh(&mut layout) }
            }
        });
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
            let scale = self.cursor_size() / hands::SIZE as f32;
            let mut c = Change::new(env)?;
            c.set("setScale", "FF", glass.control.as_obj(), &[scale.into(), scale.into()])?;
            c.apply()?;
            inner.glasses.insert(part.display, glass);
        } }
        crate::log(&format!("car screen: {}", parts.iter().map(|p| format!("{}#{} {:?}", p.name, p.display, (p.shown.left, p.shown.top, p.shown.right, p.shown.bottom))).collect::<Vec<_>>().join(", ")));
        inner.parts = parts;
        inner.changed = true;
        self.redraw.notify_one();
        let text = inner.text.clone();
        self.write(env, &mut inner, text.as_ref().map(|t| t.0.as_str()))
    }

    /// True once after the windows have changed.
    pub fn changed(&self) -> bool { std::mem::take(&mut self.inner.lock().unwrap().changed) }

    // Seed only the visual cursor, before its first visible frame. Never inject input.
    pub fn resume_phone(&self, (x,y): (f32,f32), diameter:i32, pose_epoch:u64, ready:std::sync::mpsc::Sender<()>) {
        if !self.phone || !(0.0..self.width as f32).contains(&x) || !(0.0..self.height as f32).contains(&y) { return }
        let mut inner = self.inner.lock().unwrap();
        let h = &mut inner.hands;
        h.from = (x,y);
        h.to = (x,y);
        h.diameter = Some(if diameter > 0 { diameter.min(self.width.min(self.height)) as f32 } else { self.cursor_size() });
        h.first_frame = Some(ready);
        h.pose_epoch=pose_epoch;
        h.mood = Mood::Listen;
        self.redraw.notify_one();
    }

    pub fn end_thought(&self) {
        self.inner.lock().unwrap().hands.pose_epoch = 0;
    }

    pub fn mood(&self, mood: Mood) {
        let mut inner = self.inner.lock().unwrap();
        inner.hands.mood = mood;
        self.redraw.notify_one();
        if matches!(mood, Mood::Cheer | Mood::Leave) { inner.hands.pressed = None }
        if mood == Mood::Cheer { inner.hands.cheer = Some(Instant::now()) }
    }

    // The widget's center is already in physical display pixels. This is a
    // visual destination only and never changes the pointer or injects a tap.
    pub fn leave_phone(&self, origin: Option<(f32, f32)>) {
        let mut inner = self.inner.lock().unwrap();
        inner.hands.return_to = origin.filter(|&(x,y)| self.phone &&
            (0.0..self.width as f32).contains(&x) && (0.0..self.height as f32).contains(&y));
        inner.hands.pressed = None;
        inner.hands.mood = Mood::Leave;
        self.redraw.notify_one();
    }

    pub fn cheer_left(&self) -> Duration {
        self.inner.lock().unwrap().hands.cheer.map_or(Duration::ZERO, |start|
            Duration::from_millis(hands::greeting::Clip::CatchBreath.duration()).saturating_sub(start.elapsed()))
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
        let scale = (if self.phone { self.width.min(self.height) as f32 / 830. } else { self.height as f32 / 480. }) * look().points as f32 / 40.;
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
            use hands::greeting::Clip;
            let mut shown = HashMap::<i32, (usize, i32, i32, bool, u32)>::new();
            let (mut kind, mut turned, mut entering) = (Mood::Hidden, Instant::now(), false);
            // Decode a visible pose at most once per session. The cache dies with this thread.
            let mut poses = HashMap::new();
            let mut delay = Duration::from_millis(16);
            while self.alive.load(Relaxed) {
                let (mut inner, _) = self.redraw.wait_timeout(self.inner.lock().unwrap(), delay).unwrap();
                if !self.alive.load(Relaxed) { break }
                if inner.text.as_ref().is_some_and(|t| t.1 < Instant::now()) { inner.text = None; env.with_local_frame(16, |env| self.write(env, &mut inner, None))? }
                let h = &mut inner.hands;
                if h.cheer.is_some_and(|c| c.elapsed().as_millis() >= Clip::CatchBreath.duration() as u128) {
                    h.cheer = None;
                    if h.mood == Mood::Cheer { h.mood = Mood::Listen }
                }
                let mood = if h.pressed.is_some_and(|p| p.elapsed() < Duration::from_millis(260)) { Mood::Press }
                    else if h.mood == Mood::Press { Mood::Move } else { h.mood };
                if mood != kind {
                    entering = h.diameter.is_none() && kind == Mood::Hidden && mood == Mood::Listen;
                    kind = mood;
                    turned = Instant::now();
                }
                let ms = turned.elapsed().as_millis() as u64;
                let step = (ms as usize / 16).min(hands::STEPS - 1);
                let moving = h.start.elapsed() < h.time;
                // Keep the full-body pose at the end of the wave. Only the
                // normal non-widget farewell dives behind an imaginary ledge.
                const WAVE_MS: u64 = 360;
                let destination = h.return_to.filter(|_| kind == Mood::Leave);
                let (sprite, wait) = match kind {
                    Mood::Hidden => (0, 90),
                    Mood::Move => (hands::WAVE + step, if !moving && step == hands::STEPS - 1 { 90 } else { 16 }),
                    Mood::Press => (hands::WAVE + hands::STEPS + step, 16),
                    Mood::Cheer => Clip::CatchBreath.sample(h.cheer.map_or(ms, |c| c.elapsed().as_millis() as u64)),
                    Mood::Leave if destination.is_some() && ms >= WAVE_MS =>
                        (Clip::Leave.sample(Clip::wave_start_ms() + WAVE_MS).0, 16),
                    Mood::Leave => Clip::Leave.sample(Clip::wave_start_ms() + ms),
                    Mood::Listen if entering && ms < Clip::Enter.duration() => Clip::Enter.sample(ms),
                    // Match the widget during the handoff, then ponder until
                    // the first input, without delaying the pointer.
                    Mood::Listen if h.pose_epoch>0 && ms < 100 => {
                        let (frame, wait) = hands::greeting::pocket_pose((super::media::now() as u64 / 1000).saturating_sub(h.pose_epoch));
                        (frame, wait.min(100 - ms))
                    }
                    Mood::Listen if h.pose_epoch>0 => Clip::Think.sample(ms - 100),
                    Mood::Listen => Clip::Listen.sample(if entering { ms - Clip::Enter.duration() } else { ms }),
                };
                delay = Duration::from_millis(wait);
                let (x, y) = h.place();
                let diameter = h.diameter.unwrap_or_else(|| self.cursor_size());
                let unit = diameter / hands::SPAN;
                let (tx, ty) = hands::tip();
                let half = diameter / 2.;
                // Only the moving cursor tracks the fingertip. Keep the greeting clear of the screen edges.
                let (mut left, mut top) = if matches!(kind, Mood::Listen | Mood::Cheer | Mood::Leave) {
                    ((x - half).clamp(0., (self.width as f32 - 2. * half).max(0.)),
                     (y - half).clamp(0., self.height as f32 - 2. * half))
                } else { (x - tx * unit - half, y + ty * unit - half) };
                let mut radius = half;
                if let Some((target_x, target_y)) = destination && ms >= WAVE_MS {
                    let elapsed = (ms - WAVE_MS) as f32;
                    let smooth = |t: f32| { let t = t.clamp(0., 1.); t * t * (3. - 2. * t) };
                    let t = smooth(elapsed / 460.);
                    let tuck = smooth((elapsed - 460.) / 150.);
                    radius *= (1. - 0.62 * t) * (1. - 0.98 * tuck);
                    let (cx, cy) = (left + half, top + half);
                    let lift = (half * 0.72).min(cy.min(target_y) * 0.5);
                    left = cx + (target_x - cx) * t - radius;
                    top = cy + (target_y - cy) * t - lift * 4. * t * (1. - t) - radius;
                }
                let scale = 2. * radius / hands::SIZE as f32;
                let parts = &inner.parts;
                env.with_local_frame(16, |env| {
                    for part in parts {
                        let Some(glass) = inner.glasses.get(&part.display) else { continue };
                        let s = part.shown;
                        let seen = mood != Mood::Hidden && left + 2. * radius > s.left as f32 && left < s.right as f32 && top + 2. * radius > s.top as f32 && top < s.bottom as f32;
                        let now = (sprite, left as i32, top as i32, seen, scale.to_bits());
                        let old = shown.insert(part.display, now);
                        if old == Some(now) || (!seen && old.is_some_and(|o| !o.3)) { continue }
                        if seen && old.is_none_or(|o| o.0 != sprite || !o.3) {
                            if !glass.paint(poses.entry(sprite).or_insert_with(|| picture(sprite)), hands::SIZE) {
                                shown.remove(&part.display);
                                continue
                            }
                        }
                        let mut c = Change::new(env)?;
                        if old.is_some_and(|o| o.4 != now.4 || !o.3) || old.is_none() {
                            c.set("setScale", "FF", glass.control.as_obj(), &[scale.into(), scale.into()])?;
                        }
                        c.place(glass.control.as_obj(), left - part.left as f32, top - part.top as f32)?;
                        if old.is_none_or(|o| o.3 != seen) { c.show(glass.control.as_obj(), seen)? }
                        c.apply()?;
                    }
                    Ok::<(), jni::errors::Error>(())
                })?;
                shown.retain(|d, _| parts.iter().any(|p| p.display == *d));
                if shown.get(&0).is_some_and(|s|s.3) && let Some(ready)=inner.hands.first_frame.take(){
                    let _=ready.send(());
                }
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
        if kind == Touch::Down && !self.before_input() { return false }
        let now = super::media::now() / 1000;
        let mut inner = self.inner.lock().unwrap();
        if kind == Touch::Down {
            if inner.changed { return false }
            self.redraw.notify_one();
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
        if !self.before_input() { return false }
        let inner = self.inner.lock().unwrap();
        if inner.changed { return false }
        let Some(display) = inner.parts.iter().max_by_key(|p| p.shown.area()).map(|p| p.display) else { return false };
        drop(inner);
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
    fn home(&mut self) -> bool {
        self.phone && self.before_input() && Command::new("input").args(["-d","0","keyevent","KEYCODE_HOME"]).status().is_ok_and(|s|s.success())
    }

    fn aim(&mut self, x: f32, y: f32) {
        self.active.store(true, Relaxed);
        self.wake.notify_one();
        let mut inner = self.inner.lock().unwrap();
        self.redraw.notify_one();
        let h = &mut inner.hands;
        let from = h.place();
        let far = ((x - from.0).powi(2) + (y - from.1).powi(2)).sqrt() / self.height as f32;
        (h.from, h.to, h.start) = (from, (x, y), Instant::now());
        h.time = if far < 0.01 { Duration::ZERO } else { Duration::from_millis((35. + far * 60.).min(105.) as u64) };
        h.mood = Mood::Move;
        h.pose_epoch = 0;
    }
    fn travel(&self) -> Duration { let inner = self.inner.lock().unwrap(); inner.hands.time.saturating_sub(inner.hands.start.elapsed()) }
}
