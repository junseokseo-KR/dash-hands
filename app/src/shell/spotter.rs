//! Load the native recognizer lazily, only in the privileged process.
//! No runtime downloads or shared-storage files.
use std::{
    ffi::{CString, c_char, c_void},
    fs,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::OnceLock,
};

type Ptr = *mut c_void;
type Preview = unsafe extern "C" fn(Ptr, *mut u8, i32) -> i32;
type Open =
    unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char, f32) -> Ptr;
type Feed = unsafe extern "C" fn(Ptr, *const i16) -> i32;
type Close = unsafe extern "C" fn(Ptr);
type SpeechOpen =
    unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char, f32) -> Ptr;
type SpeechFeed = unsafe extern "C" fn(Ptr, *const i16, *mut u8, i32) -> i32;
type SpeechStream = unsafe extern "C" fn(Ptr, i32) -> i32;
struct Api {
    speech_stream: SpeechStream,
    preview: Preview,
    speech_open: SpeechOpen,
    speech_feed: SpeechFeed,
    speech_close: Close,
    open: Open,
    feed: Feed,
    close: Close,
}

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> Ptr;
    fn dlsym(handle: Ptr, name: *const c_char) -> Ptr;
    fn dlerror() -> *const c_char;
}

// Android may deny reopening a memfd through /proc. Only public model weights
// go here, in an exclusive shell-only directory. Never write microphone data.
const NAMES: [&str; 4] = ["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"];
struct Models(PathBuf);
impl Drop for Models {
    fn drop(&mut self) {
        for name in NAMES {
            let _ = fs::remove_file(self.0.join(name));
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn load() -> Option<Api> {
    let apk = std::env::var("CLASSPATH").ok()?;
    let mut handle = std::ptr::null_mut();
    // Keep all handles for the process lifetime. Function pointers remain valid.
    for name in [
        "libc++_shared.so",
        "libonnxruntime.so",
        "libsherpa-onnx-c-api.so",
        "libhands-wake.so",
    ] {
        let path = CString::new(format!("{apk}!/lib/arm64-v8a/{name}")).ok()?;
        handle = unsafe { dlopen(path.as_ptr(), 2) };
        if handle.is_null() {
            unsafe {
                let error = dlerror();
                if !error.is_null() {
                    crate::log(&format!("wake load: {:?}", std::ffi::CStr::from_ptr(error)))
                }
            }
            return None;
        }
    }
    // These symbols and signatures are defined by app/kws/wake.c.
    unsafe {
        let open = dlsym(handle, c"wake_open".as_ptr());
        let feed = dlsym(handle, c"wake_feed".as_ptr());
        let close = dlsym(handle, c"wake_close".as_ptr());
        let so = dlsym(handle, c"speech_open".as_ptr());
        let sf = dlsym(handle, c"speech_feed".as_ptr());
        let sc = dlsym(handle, c"speech_close".as_ptr());
        let preview = dlsym(handle, c"speech_preview".as_ptr());
        let stream = dlsym(handle, c"speech_stream".as_ptr());
        if [open, feed, close, so, sf, sc, preview, stream]
            .iter()
            .any(|p| p.is_null())
        {
            return None;
        }
        Some(Api {
            speech_stream: std::mem::transmute::<Ptr, SpeechStream>(stream),
            preview: std::mem::transmute::<Ptr, Preview>(preview),
            speech_open: std::mem::transmute::<Ptr, SpeechOpen>(so),
            speech_feed: std::mem::transmute::<Ptr, SpeechFeed>(sf),
            speech_close: std::mem::transmute::<Ptr, Close>(sc),
            open: std::mem::transmute::<Ptr, Open>(open),
            feed: std::mem::transmute::<Ptr, Feed>(feed),
            close: std::mem::transmute::<Ptr, Close>(close),
        })
    }
}

pub struct Spotter {
    api: &'static Api,
    handle: Ptr,
}
fn with_models<T>(create: impl FnOnce(&'static Api, [*const c_char; 4]) -> Option<T>) -> Option<T> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    let api = API.get_or_init(load).as_ref()?;
    let assets: [&[u8]; 4] = [
        include_bytes!("../../kws/kws-encoder.int8.onnx"),
        include_bytes!("../../kws/kws-decoder.int8.onnx"),
        include_bytes!("../../kws/kws-joiner.int8.onnx"),
        include_bytes!("../../kws/kws-tokens.txt"),
    ];
    // sherpa reads paths synchronously during model creation.
    let dir = PathBuf::from(format!(
        "/data/local/tmp/hands-model-{:016x}",
        rand::random::<u64>()
    ));
    fs::DirBuilder::new().mode(0o700).create(&dir).ok()?;
    let files = Models(dir);
    let mut paths = Vec::new();
    for (name, bytes) in NAMES.into_iter().zip(assets) {
        let path = files.0.join(name);
        fs::write(&path, bytes).ok()?;
        paths.push(CString::new(path.to_str()?).ok()?);
    }
    create(api, std::array::from_fn(|i| paths[i].as_ptr()))
}

pub struct Recognizer {
    api: &'static Api,
    handle: Ptr,
}
impl Recognizer {
    pub fn resume(cache: &mut Option<Self>) -> Option<Self> {
        if let Some(model) = cache.take()
            && unsafe { (model.api.speech_stream)(model.handle, 1) } != 0
        {
            return Some(model);
        }
        Self::new(false)
    }

    pub fn park(self) -> Self {
        unsafe {
            (self.api.speech_stream)(self.handle, 0);
        }
        self
    }

    pub fn preview(&self) -> String {
        let mut buf = [0u8; 1024];
        let n = unsafe { (self.api.preview)(self.handle, buf.as_mut_ptr(), buf.len() as i32) };
        buf.get(..n as usize)
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or_default()
            .trim()
            .to_owned()
    }
    pub fn new(following: bool) -> Option<Self> {
        with_models(|api, [e, d, j, t]| {
            let handle =
                unsafe { (api.speech_open)(e, d, j, t, if following { 8.0 } else { 12.0 }) };
            (!handle.is_null()).then(|| Self { api, handle })
        })
    }
    pub fn feed(&mut self, pcm: &[i16; 960]) -> Result<Option<String>, ()> {
        let mut out = [0u8; 1024];
        let n = unsafe {
            (self.api.speech_feed)(
                self.handle,
                pcm.as_ptr(),
                out.as_mut_ptr(),
                out.len() as i32,
            )
        };
        if n == 0 {
            return Ok(None);
        }
        if n == -2 {
            return Ok(Some(String::new()));
        }
        let bytes = out.get(..n as usize).ok_or(())?;
        let text = std::str::from_utf8(bytes).map_err(|_| ())?.trim();
        if text.is_empty() {
            return Err(());
        }
        Ok(Some(text.to_owned()))
    }
}
impl Drop for Recognizer {
    fn drop(&mut self) {
        unsafe { (self.api.speech_close)(self.handle) }
    }
}

impl Spotter {
    pub fn new() -> Option<Self> {
        with_models(|api, [e, d, j, t]| {
            let handle = unsafe { (api.open)(e, d, j, t, 0.10) };
            (!handle.is_null()).then(|| Self { api, handle })
        })
    }
    pub fn feed(&mut self, pcm: &[i16; 960]) -> Option<bool> {
        match unsafe { (self.api.feed)(self.handle, pcm.as_ptr()) } {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
impl Drop for Spotter {
    fn drop(&mut self) {
        unsafe { (self.api.close)(self.handle) }
    }
}

/// The diagnostic reads only PCM from stdin. It cannot activate the microphone or AI.
pub fn check() {
    use std::io::Read;
    let Some(mut model) = Spotter::new() else {
        return println!("wake model failed");
    };
    let mut raw = [0u8; 1920];
    let mut blocks = 0;
    let mut hits = 0;
    let mut input = std::io::stdin().lock();
    while input.read_exact(&mut raw).is_ok() {
        let pcm = std::array::from_fn(|i| i16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]));
        blocks += 1;
        match model.feed(&pcm) {
            Some(true) => {
                hits += 1;
                println!("hit {}ms", blocks * 20)
            }
            Some(false) => (),
            None => return println!("decode failed"),
        }
    }
    println!("wake-check frames={blocks} hits={hits}");
}

/// Reads 48 kHz mono PCM from stdin only. Does not open the mic or start a session.
pub fn caption_check() {
    use std::io::Read;
    let Some(mut decoder) = Recognizer::new(false) else {
        return println!("load failed");
    };
    let mut input = std::io::stdin().lock();
    let mut last = String::new();
    for i in 1..=1250 {
        let mut raw = [0u8; 1920];
        if input.read_exact(&mut raw).is_err() {
            break;
        }
        let pcm = std::array::from_fn(|i| i16::from_le_bytes([raw[i * 2], raw[i * 2 + 1]]));
        match decoder.feed(&pcm) {
            Ok(Some(final_text)) => return println!("final {}ms {}", i * 20, final_text),
            Err(()) => return println!("decode failed"),
            _ => {}
        }
        if i % 6 == 0 {
            let preview = decoder.preview();
            if last != preview {
                println!("preview {}ms {}", i * 20, preview);
                last = preview
            }
        }
    }
}
