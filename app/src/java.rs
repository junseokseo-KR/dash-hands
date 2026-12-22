//! Short ways to call Android from Rust.

use jni::{JNIEnv, JavaVM, errors::Result, objects::{JObject, JString, JValue}, sys::{JNI_VERSION_1_6, jint}};
use std::sync::OnceLock;

static VM: OnceLock<JavaVM> = OnceLock::new();

#[unsafe(no_mangle)]
extern "system" fn JNI_OnLoad(vm: JavaVM, _: *mut std::ffi::c_void) -> jint {
    let _ = VM.set(vm);
    JNI_VERSION_1_6
}

/// Runs `work`, reports a failure in the log, and leaves no exception behind.
pub fn check<'a, T>(env: &mut JNIEnv<'a>, what: &str, work: impl FnOnce(&mut JNIEnv<'a>) -> Result<T>) -> Option<T> {
    match work(env) {
        Ok(value) => Some(value),
        Err(error) => {
            if env.exception_check().unwrap_or(false) { let _ = env.exception_describe(); let _ = env.exception_clear(); }
            crate::log(&format!("{what} failed: {error}"));
            None
        }
    }
}

/// The same from a thread that Java does not know.
pub fn attached<T>(what: &str, work: impl FnOnce(&mut JNIEnv) -> Result<T>) -> Option<T> {
    let mut env = VM.get()?.attach_current_thread().ok()?;
    // Objects made here would otherwise live as long as the thread.
    check(&mut env, what, |env| env.with_local_frame(32, work))
}

pub trait Java<'a> {
    fn call(&mut self, on: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<JObject<'a>>;
    fn run(&mut self, on: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<()>;
    fn int(&mut self, on: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<i32>;
    fn text(&mut self, text: &str) -> Result<JObject<'a>>;
    fn string(&mut self, text: JObject<'a>) -> Result<Option<String>>;
}

impl<'a> Java<'a> for JNIEnv<'a> {
    fn call(&mut self, on: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<JObject<'a>> { self.call_method(on, name, sig, args)?.l() }
    fn run(&mut self, on: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<()> { self.call_method(on, name, sig, args).map(drop) }
    fn int(&mut self, on: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<i32> { self.call_method(on, name, sig, args)?.i() }
    fn text(&mut self, text: &str) -> Result<JObject<'a>> { Ok(self.new_string(text)?.into()) }
    fn string(&mut self, text: JObject<'a>) -> Result<Option<String>> {
        if text.is_null() { return Ok(None) }
        Ok(Some(self.get_string(&JString::from(text))?.into()))
    }
}
