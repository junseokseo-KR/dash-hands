//! Observe keys already dispatched to a player, without owning a media session.
use super::{button_event, context};
use crate::{java::{self, Java}, press::Event};
use jni::{JNIEnv, errors::Result, objects::{GlobalRef, JObject}};
use std::sync::{Mutex, atomic::{AtomicBool, Ordering::Relaxed}};

pub(super) static KEYS: Mutex<Option<Keys>> = Mutex::new(None);
pub(super) static ACTIVE: AtomicBool = AtomicBool::new(false);

pub(super) struct Keys {
    manager: GlobalRef,
    executor: GlobalRef,
    listener: GlobalRef,
}

impl Keys {
    pub(super) fn new(env: &mut JNIEnv) -> Result<Self> {
        // app_process skips the media framework initialization normally done by Zygote.
        let init = "android/media/MediaFrameworkPlatformInitializer";
        if env.call_static_method(init, "getMediaServiceManager", "()Landroid/media/MediaServiceManager;", &[])?.l()?.is_null() {
            let service = env.new_object("android/media/MediaServiceManager", "()V", &[])?;
            env.call_static_method(init, "setMediaServiceManager", "(Landroid/media/MediaServiceManager;)V", &[(&service).into()])?;
        }
        let ctx = context(env)?;
        let name = env.text("media_session")?;
        let manager = env.call(&ctx, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&name).into()])?;
        let executor = env.call_static_method("java/util/concurrent/Executors", "newSingleThreadExecutor", "()Ljava/util/concurrent/ExecutorService;", &[])?.l()?;
        let listener = env.new_object("dev/dashhands/MediaKeys", "()V", &[])?;
        Ok(Self { manager: env.new_global_ref(manager)?, executor: env.new_global_ref(executor)?, listener: env.new_global_ref(listener)? })
    }

    pub(super) fn enable(&mut self, on: bool) {
        if ACTIVE.load(Relaxed) == on { return }
        let ok = java::attached("media listener", |env| {
            let listener = self.listener.as_obj().into();
            if on {
                env.run(self.manager.as_obj(), "addOnMediaKeyEventDispatchedListener",
                    "(Ljava/util/concurrent/Executor;Landroid/media/session/MediaSessionManager$OnMediaKeyEventDispatchedListener;)V",
                    &[self.executor.as_obj().into(), listener])
            } else {
                env.run(self.manager.as_obj(), "removeOnMediaKeyEventDispatchedListener",
                    "(Landroid/media/session/MediaSessionManager$OnMediaKeyEventDispatchedListener;)V", &[listener])
            }
        });
        if ok.is_some() { ACTIVE.store(on, Relaxed) }
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_MediaKeys_onMediaKeyEventDispatched(
    mut env: JNIEnv, _: JObject, key: JObject, _: JObject, _: JObject,
) {
    if !ACTIVE.load(Relaxed) { return }
    java::check(&mut env, "media key", |env| {
        // An UP includes the original down time, even if Android coalesced repeats.
        if env.int(&key, "getAction", "()I", &[])? != 1 || env.call_method(&key, "isCanceled", "()Z", &[])?.z()? { return Ok(()) }
        let code = i64::from(env.int(&key, "getKeyCode", "()I", &[])?);
        if !matches!(code, 79 | 85 | 87 | 88 | 126 | 127) { return Ok(()) }
        let down = env.call_method(&key, "getDownTime", "()J", &[])?.j()?;
        let up = env.call_method(&key, "getEventTime", "()J", &[])?.j()?;
        button_event(Event { at: down, code, down: true, long: false }, true);
        button_event(Event { at: up, code, down: false, long: false }, true);
        Ok(())
    });
}
