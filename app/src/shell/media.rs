//! The phone's own video and speech encoders, and its microphone, straight from the NDK.

use std::{ffi::{CStr, c_char, c_void}, ptr::null_mut, time::Duration};

#[repr(C)] pub struct Info { pub offset: i32, pub size: i32, pub pts: i64, pub flags: u32 }
type P = *mut c_void;
#[link(name = "mediandk")]
unsafe extern "C" {
    fn AMediaFormat_new() -> P;
    fn AMediaFormat_delete(f: P) -> i32;
    fn AMediaFormat_setInt32(f: P, name: *const c_char, v: i32);
    fn AMediaFormat_setInt64(f: P, name: *const c_char, v: i64);
    fn AMediaFormat_setFloat(f: P, name: *const c_char, v: f32);
    fn AMediaFormat_setString(f: P, name: *const c_char, v: *const c_char);
    fn AMediaCodec_createEncoderByType(mime: *const c_char) -> P;
    fn AMediaCodec_configure(c: P, f: P, surface: P, crypto: P, flags: u32) -> i32;
    fn AMediaCodec_createInputSurface(c: P, surface: *mut P) -> i32;
    fn AMediaCodec_setParameters(c: P, f: P) -> i32;
    fn AMediaCodec_start(c: P) -> i32;
    fn AMediaCodec_stop(c: P) -> i32;
    fn AMediaCodec_delete(c: P) -> i32;
    fn AMediaCodec_dequeueOutputBuffer(c: P, info: *mut Info, us: i64) -> isize;
    fn AMediaCodec_getOutputBuffer(c: P, i: usize, size: *mut usize) -> *mut u8;
    fn AMediaCodec_releaseOutputBuffer(c: P, i: usize, render: bool) -> i32;
    fn AMediaCodec_dequeueInputBuffer(c: P, us: i64) -> isize;
    fn AMediaCodec_getInputBuffer(c: P, i: usize, size: *mut usize) -> *mut u8;
    fn AMediaCodec_queueInputBuffer(c: P, i: usize, offset: i64, size: usize, us: u64, flags: u32) -> i32;
}
#[link(name = "android")]
unsafe extern "C" { pub fn ANativeWindow_release(w: P); }
#[link(name = "aaudio")]
unsafe extern "C" {
    fn AAudio_createStreamBuilder(b: *mut P) -> i32;
    fn AAudioStreamBuilder_setDirection(b: P, v: i32);
    fn AAudioStreamBuilder_setFormat(b: P, v: i32);
    fn AAudioStreamBuilder_setSampleRate(b: P, v: i32);
    fn AAudioStreamBuilder_setChannelCount(b: P, v: i32);
    fn AAudioStreamBuilder_setInputPreset(b: P, v: i32);
    fn AAudioStreamBuilder_setPackageName(b: P, name: *const c_char);
    fn AAudioStreamBuilder_openStream(b: P, s: *mut P) -> i32;
    fn AAudioStreamBuilder_delete(b: P) -> i32;
    fn AAudioStream_requestStart(s: P) -> i32;
    fn AAudioStream_requestStop(s: P) -> i32;
    fn AAudioStream_read(s: P, data: *mut i16, frames: i32, ns: i64) -> i32;
    fn AAudioStream_close(s: P) -> i32;
}

const HEADER: u32 = 2;
const KEY: u32 = 1;

struct Codec(P);
impl Drop for Codec { fn drop(&mut self) { unsafe { AMediaCodec_stop(self.0); AMediaCodec_delete(self.0); } } }
impl Codec {
    fn new(mime: &CStr, set: impl FnOnce(P)) -> Option<Codec> {
        unsafe {
            let raw = AMediaCodec_createEncoderByType(mime.as_ptr());
            if raw.is_null() { return None }
            let (codec, format) = (Codec(raw), AMediaFormat_new());
            AMediaFormat_setString(format, c"mime".as_ptr(), mime.as_ptr());
            set(format);
            let ok = AMediaCodec_configure(raw, format, null_mut(), null_mut(), 1);
            AMediaFormat_delete(format);
            (ok == 0).then_some(codec)
        }
    }
    fn take(&self, spare: usize) -> Option<(Vec<u8>, Info)> {
        let mut info = Info { offset: 0, size: 0, pts: 0, flags: 0 };
        unsafe {
            let i = AMediaCodec_dequeueOutputBuffer(self.0, &mut info, 0);
            if i < 0 { return None }
            let mut size = 0;
            let data = AMediaCodec_getOutputBuffer(self.0, i as usize, &mut size);
            let mut bytes = Vec::new();
            if !data.is_null() && info.size > 0 && info.offset >= 0 && info.offset as usize + info.size as usize <= size {
                bytes.reserve_exact(info.size as usize + spare);
                bytes.extend_from_slice(std::slice::from_raw_parts(data.add(info.offset as usize), info.size as usize));
            }
            AMediaCodec_releaseOutputBuffer(self.0, i as usize, false);
            Some((bytes, info))
        }
    }
}

/// Compresses whatever is drawn on `window`.
pub struct Video { codec: Codec, pub window: P, header: Vec<u8>, awaiting_sync: Option<i64> }
impl Video {
    pub fn new(w: i32, h: i32, fps: i32, local_speech: bool) -> Option<Video> {
        let bitrate = match fps { 10 => 1_250_000, 15 => 1_875_000, _ => 2_500_000 };
        let codec = Codec::new(c"video/avc", |f| unsafe {
            for (name, v) in [(c"width", w), (c"height", h), (c"color-format", 0x7f00_0789), (c"bitrate", bitrate), (c"bitrate-mode", 1), (c"frame-rate", fps),
                (c"i-frame-interval", if local_speech { 1 } else { 10 }), (c"profile", 1), (c"level", 0x800), (c"max-bframes", 0), (c"latency", 1), (c"priority", 0)] { AMediaFormat_setInt32(f, name.as_ptr(), v) }
            AMediaFormat_setFloat(f, c"max-fps-to-encoder".as_ptr(), fps as f32);
            // Skydive needs a new picture of a still screen after every action.
            AMediaFormat_setInt64(f, c"repeat-previous-frame-after".as_ptr(), 150_000);
        })?;
        let mut window = null_mut();
        unsafe { (AMediaCodec_createInputSurface(codec.0, &mut window) == 0 && AMediaCodec_start(codec.0) == 0).then_some(Video { codec, window, header: Vec::new(), awaiting_sync: None }) }
    }
    // Frames accumulated during signalling must not be stamped as new pictures.
    // Resume only at a full picture, never halfway through a chain of P frames.
    pub fn begin_stream(&mut self) {
        self.awaiting_sync = Some(now());
        self.refresh();
    }
    /// The next picture, and when it was taken on the system clock in microseconds.
    pub fn next(&mut self) -> Option<(Vec<u8>, i64)> {
        if self.awaiting_sync.is_some_and(|at| now() - at >= 400_000) { self.begin_stream() }
        loop {
            let (mut data, info) = self.codec.take(72 + self.header.len())?;
            if info.flags & HEADER != 0 { self.header = data; continue }
            if data.is_empty() { continue }
            if self.awaiting_sync.is_some() {
                if info.flags & KEY == 0 || now().saturating_sub(info.pts) >= 500_000 { continue }
                self.awaiting_sync = None;
            }
            if info.flags & KEY != 0 && data.get(4).or(data.get(3)).is_none_or(|b| b & 31 != 7) {
                let end = data.len();
                data.resize(end + self.header.len(), 0);
                data.copy_within(..end, self.header.len());
                data[..self.header.len()].copy_from_slice(&self.header);
            }
            return Some((data, info.pts))
        }
    }
    pub fn refresh(&self) {
        unsafe {
            let f = AMediaFormat_new();
            AMediaFormat_setInt32(f, c"request-sync".as_ptr(), 0);
            AMediaCodec_setParameters(self.codec.0, f);
            AMediaFormat_delete(f);
        }
    }
}
impl Drop for Video { fn drop(&mut self) { unsafe { ANativeWindow_release(self.window) } } }

pub const BLOCK: usize = 960;
/// Opus, 20 ms at a time.
pub struct Speech { codec: Codec, at: u64 }
impl Speech {
    pub fn new() -> Option<Speech> {
        let codec = Codec::new(c"audio/opus", |f| unsafe {
            for (name, v) in [(c"sample-rate", 48_000), (c"channel-count", 1), (c"bitrate", 32_000), (c"max-input-size", BLOCK as i32 * 2)] { AMediaFormat_setInt32(f, name.as_ptr(), v) }
        })?;
        unsafe { (AMediaCodec_start(codec.0) == 0).then_some(Speech { codec, at: 0 }) }
    }
    pub fn encode(&mut self, block: &[i16; BLOCK]) -> impl Iterator<Item = Vec<u8>> + '_ {
        unsafe {
            let i = AMediaCodec_dequeueInputBuffer(self.codec.0, 20_000);
            if i >= 0 {
                let mut size = 0;
                let to = AMediaCodec_getInputBuffer(self.codec.0, i as usize, &mut size);
                let len = if !to.is_null() && size >= BLOCK * 2 {
                    std::ptr::copy_nonoverlapping(block.as_ptr().cast::<u8>(), to, BLOCK * 2);
                    BLOCK * 2
                } else { 0 };
                AMediaCodec_queueInputBuffer(self.codec.0, i as usize, 0, len, self.at, 0);
                self.at += 20_000;
            }
        }
        std::iter::from_fn(|| self.codec.take(0)).filter(|(data, info)| info.flags & HEADER == 0 && !data.is_empty()).map(|o| o.0)
    }
}
// SAFETY: a codec may be used from any thread, one at a time.
unsafe impl Send for Speech {}

pub struct Mic(P);
unsafe impl Send for Mic {}
impl Mic {
    pub fn open() -> Result<Mic, i32> {
        unsafe {
            let (mut builder, mut stream) = (null_mut(), null_mut());
            let made = AAudio_createStreamBuilder(&mut builder);
            if made != 0 { return Err(made) }
            AAudioStreamBuilder_setDirection(builder, 1);
            AAudioStreamBuilder_setFormat(builder, 1);
            AAudioStreamBuilder_setSampleRate(builder, 48_000);
            AAudioStreamBuilder_setChannelCount(builder, 1);
            AAudioStreamBuilder_setInputPreset(builder, 6); // Speech recognition
            AAudioStreamBuilder_setPackageName(builder, c"com.android.shell".as_ptr());
            let opened = AAudioStreamBuilder_openStream(builder, &mut stream);
            AAudioStreamBuilder_delete(builder);
            if opened != 0 { return Err(opened) }
            let mic = Mic(stream);
            match AAudioStream_requestStart(stream) { 0 => Ok(mic), e => Err(e) }
        }
    }
    pub fn read(&self, block: &mut [i16; BLOCK]) -> Result<(), i32> {
        let mut done = 0;
        while done < BLOCK {
            let n = unsafe { AAudioStream_read(self.0, block[done..].as_mut_ptr(), (BLOCK - done) as i32, Duration::from_millis(200).as_nanos() as i64) };
            if n <= 0 { return Err(n) }
            done += n as usize;
        }
        Ok(())
    }
}
impl Drop for Mic { fn drop(&mut self) { unsafe { AAudioStream_requestStop(self.0); AAudioStream_close(self.0); } } }

/// Microseconds on the clock that the encoder stamps pictures with.
pub fn now() -> i64 {
    #[repr(C)] struct Time { s: i64, ns: i64 }
    unsafe extern "C" { fn clock_gettime(id: i32, t: *mut Time) -> i32; }
    let mut t = Time { s: 0, ns: 0 };
    unsafe { clock_gettime(1, &mut t) };
    t.s * 1_000_000 + t.ns / 1000
}
