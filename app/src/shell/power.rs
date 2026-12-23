//! Android throws injected touches away while the phone sleeps, even those for the car. So the phone stays awake
//! during a session: still locked, and with a dark screen.

use crate::java::{self, Java};
use super::{car::Curtain, run};
use jni::{JNIEnv, errors::Result, objects::JValue};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}}, thread::{self, JoinHandle}, time::Duration};

pub struct Awake { on: Arc<AtomicBool>, guard: Option<JoinHandle<()>> }

/// Whether the phone's own screen is on. Android Auto's displays make `isInteractive` say yes even when it is not.
pub(super) fn interactive(env: &mut JNIEnv) -> Result<bool> {
    const GLOBAL: &str = "android/hardware/display/DisplayManagerGlobal";
    let displays = env.call_static_method(GLOBAL, "getInstance", format!("()L{GLOBAL};"), &[])?.l()?;
    let phone = env.call(&displays, "getRealDisplay", "(I)Landroid/view/Display;", &[0.into()])?;
    Ok(!phone.is_null() && env.int(&phone, "getState", "()I", &[])? == 2)
}

impl Awake {
    pub fn new() -> Awake {
        let on = Arc::new(AtomicBool::new(true));
        let (alive, (ready, wait)) = (on.clone(), std::sync::mpsc::channel());
        let guard = thread::spawn(move || {
            let Some(lock) = java::attached("wake lock", |env| {
                let (context, name, tag) = (super::context(env)?, env.text("power")?, env.text("dashhands:car")?);
                let power = env.call(&context, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&name).into()])?;
                // Dim screen, wakes the phone up
                let lock = env.call(&power, "newWakeLock", "(ILjava/lang/String;)Landroid/os/PowerManager$WakeLock;", &[JValue::Int(6 | 0x1000_0000), (&tag).into()])?;
                env.run(&lock, "setReferenceCounted", "(Z)V", &[false.into()])?;
                env.new_global_ref(lock)
            }) else { return };
            // A screen that someone is looking at stays on.
            let mut dark = !java::attached("power", interactive).unwrap_or(true);
            let curtain = java::attached("curtain", |env| Curtain::new(env));
            let wake = |dark: bool| {
                if let Some(curtain) = &curtain { java::attached("curtain", |env| curtain.show(env, dark)); }
                java::attached("wake", |env| env.run(lock.as_obj(), "acquire", "()V", &[]));
                run(&["input", "keyevent", "KEYCODE_WAKEUP"]);
            };
            wake(dark);
            for _ in 0..40 { if java::attached("power", interactive) != Some(false) { break } thread::sleep(Duration::from_millis(25)) }
            let _ = ready.send(());
            while alive.load(Relaxed) {
                thread::sleep(Duration::from_millis(100));
                if java::attached("power", interactive) == Some(false) && alive.load(Relaxed) {
                    // The power button was pressed: it switches between a dark and a lit screen.
                    dark = !dark;
                    wake(dark);
                }
            }
            if dark { run(&["input", "keyevent", "KEYCODE_SLEEP"]); }
            java::attached("sleep", |env| env.run(lock.as_obj(), "release", "()V", &[]));
            // The phone takes a moment to fall asleep.
            if dark { thread::sleep(Duration::from_millis(700)) }
            if let Some(curtain) = curtain { java::attached("curtain", |env| { curtain.open(env); Ok(()) }); }
        });
        let _ = wait.recv_timeout(Duration::from_secs(2));
        Awake { on, guard: Some(guard) }
    }
}
impl Drop for Awake {
    fn drop(&mut self) {
        self.on.store(false, Relaxed);
        if let Some(guard) = self.guard.take() { let _ = guard.join(); }
    }
}
