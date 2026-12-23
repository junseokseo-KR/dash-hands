mod layout;
#[cfg(any(target_os = "android", test))] mod voice_input;
#[cfg(any(target_os = "android", test))] mod target;
#[cfg(any(target_os = "android", test))] mod pocket_motion;
#[cfg(any(target_os = "android", test))] mod panel;
#[cfg(any(target_os = "android", test))] mod requests;
#[cfg(any(target_os = "android", test))] mod wake;
#[cfg(any(target_os = "android", test))] mod audio_queue;
mod press;

#[cfg(target_os = "android")] mod account;
mod look;
#[cfg(target_os = "android")] mod door;
#[cfg(target_os = "android")] mod java;
#[cfg(target_os = "android")] mod link;
#[cfg(target_os = "android")] mod main_screen;
#[cfg(target_os = "android")] mod service;
#[cfg(target_os = "android")] mod setup;
#[cfg(target_os = "android")] mod widget;
#[cfg(any(target_os = "android", test))] mod widget_presence;
#[cfg(target_os = "android")] mod shell;

#[cfg(target_os = "android")] #[link(name = "log")]
unsafe extern "C" { fn __android_log_write(level: i32, tag: *const std::ffi::c_char, text: *const std::ffi::c_char) -> i32; }

#[cfg(target_os = "android")]
pub fn log(text: &str) {
    let text = std::ffi::CString::new(text.replace('\0', "")).unwrap();
    unsafe { __android_log_write(4, c"Dashhands".as_ptr(), text.as_ptr()) };
}
