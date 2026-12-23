//! Runs as the shell user, started over wireless debugging. It sees, hears and touches for Skydive, and keeps
//! running until the phone restarts, so the steering wheel button works while the app is closed.

mod car;
mod media;
mod power;
mod spotter;
mod listener;
mod dictation;
mod phone_context;
mod text;

use crate::{java::{self, Java}, link::{self, Secret}, press::{self, Presses}};
use car::{Car, Mood, run};
use jni::{JNIEnv, errors::Result, objects::{JClass, JObject, JObjectArray, JString}};
use media::{BLOCK, Mic, Speech, Video};
use crate::target::Target;
use serde_json::{Value, json};
use skydive::{login::Login, pointer::{Device, Pointer}, session::{self, Outcome, Screen}};
use std::{io::{BufRead, BufReader}, net::TcpListener, process::{Command, Stdio}, sync::{Arc, Mutex, atomic::{AtomicBool, AtomicI64, Ordering::Relaxed}, mpsc}, thread, time::{Duration, Instant}};

/// The shell's own context. Everything done with it counts as done by the shell.
pub fn context<'a>(env: &mut JNIEnv<'a>) -> Result<JObject<'a>> {
    const THREAD: &str = "android/app/ActivityThread";
    let thread = env.call_static_method(THREAD, "currentActivityThread", format!("()L{THREAD};"), &[])?.l()?;
    let system = env.call(&thread, "getSystemContext", "()Landroid/app/ContextImpl;", &[])?;
    let name = env.text("com.android.shell")?;
    env.call(&system, "createPackageContext", "(Ljava/lang/String;I)Landroid/content/Context;", &[(&name).into(), 0.into()])
}

const GUIDE: &str = "이 화면은 자동차의 안드로이드 오토 화면이다. 앱 목록을 열 때는 현재 화면의 하단 또는 측면 막대에서 점 네 개 모양의 앱 목록 버튼을 찾아 직접 누른다. 분할 화면 아이콘만 보이면 먼저 그 버튼으로 대시보드로 이동하고 새 화면을 확인한다. 고정 위치나 단축키는 사용하지 않는다. 목록이 길면 위아래로 끌어서 찾는다.
글자는 화면에 뜨는 키보드를 하나씩 눌러 입력한다.
메시지는 내용을 입력하는 데까지만 하고 전송 버튼은 누르지 않는다. 결제, 송금, 주문 버튼도 누르지 말고 사용자에게 맡긴다.";
const LISTEN: &str = "이것은 안내일 뿐이다. 지금은 아무것도 누르지 말고 사용자가 말할 때까지 기다린다.";
const LIMIT_IDLE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Hub {
    dictation: dictation::Slot,
    phone_reply: Option<Arc<AtomicBool>>,
    phone_context: phone_context::Memory,
    pending: crate::requests::Pending,
    current: String,
    wake: listener::State, audio_frames: u64, level: i32, settings: Value, login: Option<Login>, secret: Secret, state: String, session: Option<Arc<AtomicBool>>, press: Option<(i64, bool, Instant)>, down: Option<i64>, chosen: Option<Presses>, extra: press::Extra, learning: Option<Instant>, timing: Timing }

/// Cumulative time from the trigger. Parallel stages must not be added together.
#[derive(Default)]
struct Timing {
    transcript: Option<u64>,
    start: Option<Instant>,
    screen: Option<u64>,
    live: Option<u64>,
    audio: Option<u64>,
    input: Option<u64>,
    retries: u32,
    peak_db: Option<i32>,
    packets: Option<u64>,
    first_frame: Option<u64>,
    skipped: u32,
    end: Option<u64>,
    action: Option<u64>,
    dropped: Option<u64>,
}

impl Timing {
    fn ms(&self) -> Option<u64> { self.start.map(|t| t.elapsed().as_millis() as u64) }
    fn status(&self) -> Value {
        json!({"screen": self.screen, "live": self.live, "audio": self.audio, "action": self.action, "dropped": self.dropped,
            "first_frame": self.first_frame, "skipped": self.skipped, "end": self.end,
            "input": self.input, "transcript": self.transcript, "retries": self.retries, "peak_db": self.peak_db, "packets": self.packets})
    }
}
static HUB: Mutex<Option<Hub>> = Mutex::new(None);
fn hub<T>(work: impl FnOnce(&mut Hub) -> T) -> T { work(HUB.lock().unwrap().get_or_insert_default()) }

// ---- one request

struct Stage {
    phone_action: bool,
    recovering: bool,
    car: Arc<Car>, video: Video, pointer: Pointer, scale: (f32, f32), acted: i64, fresh: bool, stop: Arc<AtomicBool>, audio_error: Option<&'static str>, audio_frames: u64, sound: Option<crate::audio_queue::Receiver>, loud: Arc<AtomicI64>, last: Instant, start: Instant, live: bool, did: bool, voice: bool }

/// The same device, in the measure of the picture.
struct Scaled<'a>(&'a Car, (f32, f32));
impl Device for Scaled<'_> {
    fn touch(&mut self, kind: skydive::pointer::Touch, x: f32, y: f32) -> bool { self.0.touch(kind, x * self.1.0, y * self.1.1) }
    fn key(&mut self, key: skydive::pointer::Key) -> bool { self.0.key(key) }
    fn home(&mut self) -> bool { self.0.home() }
    fn aim(&mut self, x: f32, y: f32) { self.0.aim(x * self.1.0, y * self.1.1) }
    fn travel(&self) -> Duration { self.0.travel() }
}

impl Stage {
    fn open(stop: Arc<AtomicBool>, voice: bool) -> Option<Stage> {
        Self::open_sized(stop, voice, car::probe()?, false)
    }

    fn open_sized(stop: Arc<AtomicBool>, voice: bool, probe: car::Probe, local_speech: bool) -> Option<Stage> {
        let (width, height) = probe.size;
        let phone = probe.phone;
        let snapshot = thread::spawn(move || if phone { String::new() } else { car::displays() });
        // Larger car screens are sent smaller. Text stays readable.
        let longest = if phone { width.max(height) } else { width };
        let shrink = (1280. / longest as f32).min(1.);
        let even = |v: i32| (v as f32 * shrink / 2.).round() as i32 * 2;
        let (w, h) = (even(width), even(height));
        let fps = hub(|h| crate::look::video_fps(&h.settings));
        let video = Video::new(w, h, fps, local_speech)?;
        let car = Car::open(&video, w, h, probe, snapshot)?;
        car.changed();
        Some(Stage { phone_action: false, recovering: false, car, video, pointer: Pointer::new(w as i64, h as i64), scale: (width as f32 / w as f32, height as f32 / h as f32), acted: 0, fresh: false, stop, audio_error: None, audio_frames: 0, sound: None,
            loud: Arc::default(), last: Instant::now(), start: Instant::now(), live: false, did: false, voice })
    }
    fn audio_dropped(&self) -> u64 { self.sound.as_ref().map_or(0, |q| q.dropped()) }

    // Recognize one local utterance. No raw audio or partial text enters the AI session.
    fn command(&mut self, following: bool) -> std::result::Result<String,String> {
        self.car.mood(Mood::Listen);
        self.car.say("마이크 준비 중…");
        let mut decoder = spotter::Recognizer::new(following).ok_or("한국어 음성 인식 초기화 실패")?;
        let _capture = listener::CAPTURE.lock().unwrap();
        if self.stop.load(Relaxed) { return Err("중단됨".into()) }
        let mic = Mic::open().map_err(|_| "마이크 연결 실패")?;
        let mut pcm = [0i16; BLOCK];
        let mut empty = 0;
        let started = Instant::now();
        let mut announced = false;
        hub(|h| h.state = if following { "following" } else { "listening" }.into());
        while !self.stop.load(Relaxed) && started.elapsed() < Duration::from_secs(25) {
            match mic.read(&mut pcm) {
                Ok(()) => (),
                Err(0) if empty < 3 => { empty += 1; continue }
                Err(_) => return Err("마이크 읽기 실패".into()),
            }
            empty = 0;
            if !announced && pcm.iter().any(|v| *v != 0) {
                hub(|h| h.timing.input = h.timing.ms());
                self.car.say(if following { "다음 명령을 말씀하세요 · 그만" } else { "말씀하세요" });
                announced = true;
            }
            // Drain the encoder while waiting so the AI starts on a recent keyframe.
            let _ = self.video.next();
            if let Some(command) = decoder.feed(&pcm).map_err(|_| "명령을 인식하지 못했습니다")? {
                if started.elapsed() >= Duration::from_secs(25) { break }
                if command.is_empty() && !following { return Err("명령을 인식하지 못했습니다".into()) }
                if command.is_empty() || crate::wake::stop_phrase(&command) {
                    self.stop.store(true,Relaxed);
                    return Err("중단됨".into())
                }
                hub(|h| { h.timing.transcript = h.timing.ms(); h.state = "connecting".into() });
                self.car.say(&command);
                crate::log("local speech command ready");
                return Ok(command)
            }
        }
        Err("명령을 인식하지 못했습니다".into())
    }

    /// Listens on its own thread until the session is over.
    fn listen(&mut self) {
        let (to, from) = crate::audio_queue::channel();
        let (stop, loud) = (self.stop.clone(), self.loud.clone());
        self.sound = Some(from);
        thread::spawn(move || {
            let _capture = listener::CAPTURE.lock().unwrap();
            let mut block = [0i16; BLOCK];
            let mut failures = 0;
            while !stop.load(Relaxed) && failures < 4 {
                if failures > 0 {
                    to.restarting();
                    hub(|h| if !stop.load(Relaxed) { h.timing.retries += 1; h.level = -96; });
                    thread::sleep(Duration::from_millis(250));
                }
                if stop.load(Relaxed) { return }
                // Restart the encoder with capture so a stalled codec cannot carry
                // stale audio or a persistent error into the recovered stream.
                let Some(mut speech) = Speech::new() else {
                    failures += 1;
                    crate::log("no speech encoder");
                    continue
                };
                if stop.load(Relaxed) { return }
                let mic = match Mic::open() {
                    Ok(mic) => mic,
                    Err(e) => { failures += 1; crate::log(&format!("mic open failed: {e}")); continue }
                };
                let mut timeouts = 0;
                let mut silent = 0;
                let mut without_packet = 0;
                let mut encoded = 0;
                let mut healthy = 0;
                let (mut peak, mut blocks) = (0i64, 0);
                while !stop.load(Relaxed) {
                    match mic.read(&mut block) {
                        Ok(()) => timeouts = 0,
                        Err(0) if timeouts < 3 => { timeouts += 1; continue }
                        Err(e) => { failures += 1; crate::log(&format!("mic read failed: {e}")); break }
                    }
                    if stop.load(Relaxed) { return }
                    let energy: i64 = block.iter().map(|&v| i64::from(v).pow(2)).sum();
                    peak = peak.max(energy);
                    blocks += 1;
                    if blocks == 10 || (energy != 0 && healthy == 0) {
                        let db = (10. * (peak as f64 / (BLOCK as f64 * 32768.0 * 32768.0)).log10()).max(-96.).round() as i32;
                        hub(|h| if !stop.load(Relaxed) {
                            h.level = db;
                            if peak > 0 && h.timing.input.is_none() { h.timing.input = h.timing.ms() }
                            h.timing.peak_db = Some(h.timing.peak_db.unwrap_or(-96).max(db));
                        });
                        (peak, blocks) = (0, 0);
                    }
                    if energy == 0 {
                        silent += 1;
                        if silent >= 150 {
                            crate::log("mic returned only zeros for 3 seconds");
                            failures += 1;
                            break;
                        }
                    } else {
                        silent = 0;
                        healthy += 1;
                        if healthy == 50 { crate::log("mic input present"); }
                    }
                    if healthy == 0 { continue } // Wait for actual input before announcing readiness.
                    if energy > 900 * 900 * BLOCK as i64 { loud.store(media::now(), Relaxed) }
                    without_packet += 1;
                    for packet in speech.encode(&block) {
                        without_packet = 0;
                        if !to.push(packet) { return }
                        encoded += 1;
                    }
                    if encoded >= 50 && healthy >= 50 { failures = 0 }
                    if without_packet >= 100 {
                        crate::log("no Opus output for 2 seconds");
                        failures += 1;
                        break
                    }
                }
            }
        });
    }
}

impl Screen for Stage {
    fn has_followup(&self) -> bool { hub(|h| h.pending.len() > 0) }
    fn confirmed(&self) -> bool {
        let reached = self.car.confirmation.lock().unwrap().reached();
        if reached { crate::log("destination confirmed") }
        reached
    }
    fn picture(&mut self) -> Option<Vec<u8>> {
        if self.stop.load(Relaxed) { return None }
        self.pointer.tick(&mut Scaled(&self.car, self.scale));
        if self.car.changed() { self.pointer.interrupt(&mut Scaled(&self.car, self.scale)); self.acted = media::now() }
        let (data, taken) = self.video.next()?;
        if self.car.phone && !self.car.phone_unlocked() {
            self.stop.store(true, Relaxed);
            return None
        }
        if self.stop.load(Relaxed) { return None }
        self.fresh = taken > self.acted && media::now().saturating_sub(taken) < 500_000;
        Some(data)
    }
    fn sent(&mut self, stamp: u64) {
        if self.fresh {
            if self.pointer.blind() {
                hub(|h| { if h.timing.first_frame.is_none() { h.timing.first_frame = h.timing.ms() } });
            }
            self.pointer.seen(stamp)
        }
    }
    fn refresh(&mut self) { self.video.refresh() }
    fn sound(&mut self) -> Option<Vec<u8>> {
        match self.sound.as_ref()?.try_recv() {
            Ok(packet) => Some(packet),
            Err(mpsc::TryRecvError::Empty) => {
                if !self.recovering && self.sound.as_ref()?.recovering() {
                    self.recovering = true;
                    hub(|h| h.state = "mic_retry".into());
                    self.car.say("마이크 다시 연결 중…");
                }
                None
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                if !self.stop.load(Relaxed) {
                    self.audio_error = Some("마이크 입력이 끊겼어요. 다시 시작해 주세요");
                    self.stop.store(true, Relaxed);
                }
                None
            }
        }
    }
    fn audio_sent(&mut self) {
        self.audio_frames += 1;
        if self.audio_frames == 1 || self.recovering {
            self.recovering = false;
            self.car.say("말씀하세요");
            hub(|h| {
                h.state = "live".into();
                if h.timing.audio.is_none() { h.timing.audio = h.timing.ms() }
            });
        }
        if self.audio_frames == 1 || self.audio_frames % 50 == 0 {
            hub(|h| h.audio_frames = self.audio_frames);
        }
    }
    fn live(&mut self) {
        hub(|h| h.timing.live = h.timing.ms());
        crate::log(&format!("connected after {} ms", self.start.elapsed().as_millis()));
        (self.live, self.last) = (true, Instant::now());
        self.video.begin_stream();
        self.car.mood(Mood::Listen);
        if self.voice {
            self.car.say("마이크 준비 중…");
            self.listen();
        } else {
            self.car.say("");
            hub(|h| h.state = "live".into());
        }
    }
    fn interrupt(&mut self) {
        self.pointer.interrupt(&mut Scaled(&self.car, self.scale));
        self.acted = media::now();
    }
    fn act(&mut self, command: &Value, stamp: Option<u64>) -> Outcome {
        if self.stop.load(Relaxed) { return Outcome::Skipped }
        let outcome = self.pointer.act(command, stamp, &mut Scaled(&self.car, self.scale));
        self.last = Instant::now();
        if self.pointer.blind() { self.acted = media::now() }
        if let Outcome::Later(_) = outcome { return outcome }
        if self.car.phone && !matches!(outcome, Outcome::Wait(_)) && command["type"] != "computer.move" {
            self.phone_action = outcome == Outcome::Done && match command["type"].as_str() {
                Some("computer.click" | "computer.release" | "computer.press" | "computer.hotkey") => true,
                Some("computer.scroll") => command["dx"] != 0 || command["dy"] != 0,
                _ => false,
            };
        }
        if outcome == Outcome::Skipped {
            hub(|h| h.timing.skipped += 1);
            self.video.refresh();
        }
        if outcome == Outcome::Done && command["type"] != "computer.move" {
            if command["type"] == "computer.click" { self.car.confirmation.lock().unwrap().clicked() }
            self.did = true;
            hub(|h| { if h.timing.action.is_none() { h.timing.action = h.timing.ms() } });
        }
        // Never what was typed, only what kind of thing was done.
        crate::log(&format!("{}: {outcome:?}", command["type"].as_str().unwrap_or("?")));
        outcome
    }
    fn say(&mut self, text: &str) { self.last = Instant::now(); if car::look().shown { self.car.say(text) } if self.did { self.did = false; self.car.mood(Mood::Listen) } }
    fn done(&mut self) -> bool {
        let quiet = self.last.elapsed().min(Duration::from_micros((media::now() - self.loud.load(Relaxed)).max(0) as u64));
        self.stop.load(Relaxed) || (self.live && quiet > LIMIT_IDLE)
    }
}

fn begin(task: String) {
    if task.is_empty() { start_session(task, None, Instant::now(), None) }
    else { let _ = submit(&task,false); }
}

fn submit(text: &str, lines: bool) -> std::result::Result<(), &'static str> {
    let next = hub(|h| {
        if h.login.is_none() && crate::panel::parse(text).is_none() { return Err("먼저 로그인해 주세요.") }
        let task = h.pending.submit(text, lines, h.session.is_some())?;
        if h.wake.following && matches!(h.state.as_str(), "connecting_followup" | "following") {
            if let Some(stop) = &h.session { stop.store(true,Relaxed) }
        }
        Ok(task.map(|task| {
            h.current = crate::requests::preview(&task);
            (task, reserve(h, Instant::now()))
        }))
    })?;
    if let Some((task,stop)) = next {
        launch(task,None,false,stop,None);
    } else { crate::log("queued typed request") }
    Ok(())
}

fn reserve(h: &mut Hub, started: Instant) -> Arc<AtomicBool> {
    h.phone_reply = None;
    h.phone_context.clear();
    h.dictation.clear();
    let stop = Arc::new(AtomicBool::new(false));
    h.session = Some(stop.clone());
    h.timing = Timing { start: Some(started), ..Timing::default() };
    h.audio_frames = 0;
    h.level = -96;
    h.state = "connecting".into();
    stop
}

fn will_follow(h: &Hub, completed: bool) -> bool {
    h.wake.auto && h.login.is_some() && h.timing.action.is_some()
        && crate::wake::follow(h.wake.mode, &h.settings, completed, h.pending.len())
}

// Reserve the next slot under the same lock that releases the previous one.
fn finish(state: String, mut awake: Option<power::Awake>, completed: bool) {
    // Restore the phone before exposing an idle slot. Keep it awake across a
    // batch so the next task does not race the previous guard's sleep command.
    let follow = |h:&Hub| will_follow(h, completed);
    if hub(|h| h.pending.len() == 0 && !follow(h)) { drop(awake.take()); }
    let next = hub(|h| {
        let more = follow(h);
        h.wake.auto = more;
        h.wake.following = more;
        h.session = None;
        h.current.clear();
        h.state = state;
        if more {
            let stop = reserve(h,Instant::now());
            h.state = "connecting_followup".into();
            return Some((String::new(),stop))
        }
        h.pending.next().map(|task| {
            h.current = crate::requests::preview(&task);
            (task, reserve(h, Instant::now()))
        })
    });
    if let Some((task,stop)) = next {
        let more = task.is_empty();
        crate::log(if more { "listening for followup" } else { "starting queued request" });
        launch(task,None,more,stop,awake);
    }
}

fn start_session(task: String, known_screen: Option<car::Probe>, started: Instant, wake_epoch: Option<u64>) {
    let stop = hub(|h| {
        if let Some(epoch) = wake_epoch {
            if h.dictation.active() || h.wake.epoch != epoch || !h.wake.mode.trigger(crate::wake::Mode::Live,
                known_screen.is_some(), h.login.is_some(), h.session.is_some()) { return None }
            crate::log("called by wake word");
        }
        if h.session.is_some() { return None }
        h.wake.auto = wake_epoch.is_some();
        h.wake.following = false;
        Some(reserve(h,started))
    });
    if let Some(stop) = stop { launch(task,known_screen,wake_epoch.is_some(),stop,None) }
}

fn launch(task: String, known_screen: Option<car::Probe>, auto: bool, stop: Arc<AtomicBool>, mut awake: Option<power::Awake>) {
    thread::spawn(move || {
        let voice = task.is_empty() && !auto;
        let following = auto && hub(|h| h.wake.following);
        let mut completed = false;
        let local = crate::panel::parse(&task);
        if local.is_none() && !auto { car::projection::close() }
        let result = if let Some(command) = local {
            car::projection::execute(command, &stop)
        } else { known_screen.or_else(car::probe).filter(|p| p.can_listen()).ok_or_else(|| {
            hub(|h| h.pending.cancel());
            "차 화면 연결이 없거나 전화 화면이 열려 있어 대기 요청을 취소했어요".to_string()
        }).and_then(|probe| {
            if stop.load(Relaxed) { return Ok(()) }
            let effort = hub(|h| h.settings["effort"].as_str().unwrap_or("low").to_string());
            let cancel = stop.clone();
            let (send, connection) = mpsc::sync_channel(1);
            let prepare = move || {
                let result = login().and_then(|login| {
                    if cancel.load(Relaxed) { return Err("cancelled".to_string()) }
                    session::prepare(&login, &effort, voice).map_err(|e| e.to_string())
                });
                let _ = send.send(result);
            };
            let mut prepare = Some(prepare);
            if !auto { thread::spawn(prepare.take().unwrap()); }
            // The private display can start while the phone wakes. Join before any input.
            let stage = thread::scope(|scope| {
                let wake = awake.is_none().then(|| scope.spawn(power::Awake::new));
                let stage = Stage::open_sized(stop.clone(), voice, probe, auto);
                if let Some(wake) = wake { awake = Some(wake.join().unwrap()); }
                stage
            });
            let Some(mut stage) = stage else {
                stop.store(true, Relaxed);
                return Err("차 화면을 열지 못했어요".into())
            };
            hub(|h| h.timing.screen = h.timing.ms());
            let task = if auto {
                match stage.command(following) {
                    Ok(command) if !stop.load(Relaxed) => {
                        if let Some(action) = crate::panel::parse(&command) {
                            stage.car.close();
                            let result = car::projection::execute(action, &stop);
                            stop.store(true, Relaxed);
                            return result
                        }
                        car::projection::close();
                        thread::spawn(prepare.take().unwrap());
                        command
                    }
                    result => {
                        let cancelled = stop.load(Relaxed);
                        if !cancelled && !following {
                            stage.car.say("명령을 못 들었어요. 다시 불러 주세요");
                            thread::sleep(Duration::from_millis(1500));
                        }
                        stage.car.close();
                        return if cancelled { Ok(()) } else { result.map(drop) }
                    }
                }
            } else { task };
            stage.car.confirmation.lock().unwrap().watch(crate::layout::Destination::requested(&task));
            if !auto { stage.car.mood(Mood::Listen); stage.car.say("연결 중…"); }
            let result = loop {
                if stop.load(Relaxed) { break Ok(()) }
                let ready = match connection.recv_timeout(Duration::from_millis(100)) {
                    Ok(Ok(ready)) => ready,
                    Ok(Err(error)) => break Err(error),
                    Err(mpsc::RecvTimeoutError::Timeout) => continue,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break Err("AI 연결 실패".into()),
                };
                if stop.load(Relaxed) { break Ok(()) }
                let guide = if voice { format!("{GUIDE}\n{LISTEN}") }
                    else if auto { format!("{GUIDE}\n다음은 한국어 음성 인식 결과다. 화면에 보이는 앱 이름과 버튼을 참고해 발음이나 띄어쓰기 오류를 해석한다. 의도가 불명확하면 누르지 말고 종료한다.\n사용자의 요청:") }
                    else { format!("{GUIDE}\n사용자의 요청:") };
                break session::run_prepared(ready, &task, &guide, &mut stage).map_err(|e| e.to_string())
            };
            let cancelled = stop.load(Relaxed);
            completed = auto && !cancelled && result.is_ok();
            stop.store(true, Relaxed);
            if voice { hub(|h| {
                h.timing.dropped = Some(stage.audio_dropped());
                h.timing.packets = Some(stage.audio_frames);
            }); }
            stage.pointer.interrupt(&mut Scaled(&stage.car, stage.scale));
            let result = if let Some(error) = stage.audio_error { Err(error.to_string()) } else { result };
            let text = match &result {
                Err(_) if stage.has_followup() => "다음 요청을 시작합니다",
                Err(_) if hub(|h| h.timing.action.is_some()) => "조작 후 완료를 확인하지 못했어요",
                Err(_) => stage.audio_error.unwrap_or("연결이 끊겼어요"),
                Ok(()) if stage.did => "다 했어요",
                Ok(()) => "종료했어요"
            };
            // Skip the remaining animation as soon as another command arrives.
            let hold = |duration: Duration| {
                let start = Instant::now();
                while !stage.has_followup() {
                    let left = duration.saturating_sub(start.elapsed());
                    if left.is_zero() { return true }
                    thread::sleep(left.min(Duration::from_millis(25)));
                }
                false
            };
            if !cancelled && !stage.has_followup() && !hub(|h| will_follow(h, completed)) {
                if result.is_err() || voice { stage.car.say(text) }
                if result.is_err() {
                    stage.car.mood(Mood::Listen);
                    hold(Duration::from_millis(1800));
                } else {
                    if stage.did || hub(|h| h.timing.action.is_some()) { stage.car.mood(Mood::Cheer) }
                    if hold(stage.car.cheer_left()) {
                        stage.car.mood(Mood::Leave);
                        hold(Duration::from_millis(hands::greeting::Clip::Leave.duration() - hands::greeting::Clip::wave_start_ms()));
                    }
                }
            }
            stage.car.close();
            result
        }) };
        crate::log(&format!("session timing (ms): {}", hub(|h| { h.timing.end = h.timing.ms(); h.timing.status() })));
        if let Err(e) = &result { crate::log(&format!("session: {e}")) }
        finish(result.err().map_or("idle".into(), |e| format!("failed: {e}")),awake,completed);
    });
}

/// Shows the chosen caption size in the car for a moment.
fn sample() {
    let stop = Arc::new(AtomicBool::new(false));
    if !hub(|h| { let free = h.session.is_none(); if free { h.phone_reply = None; h.phone_context.clear(); h.dictation.clear(); h.session = Some(stop.clone()) } free }) { return }
    thread::spawn(move || {
        if let Some(stage) = Stage::open(stop.clone(), false) {
            let (mut size, mut since) = (None, Instant::now());
            while since.elapsed() < Duration::from_millis(3500) && !stop.load(Relaxed) {
                let now = car::look();
                if size != Some(now) { size = Some(now); since = Instant::now(); stage.car.say(if !now.shown { "이제 말을 글로 보여 주지 않아요" } else { "제가 하는 말은 이렇게 보여요. 길어지면 줄을 바꿔서 세 줄까지 나와요." }) }
                thread::sleep(Duration::from_millis(50));
            }
            stage.car.close();
        }
        finish("idle".into(),None,false);
    });
}

fn end() { hub(|h| {
    h.phone_reply = None;
    h.phone_context.clear();
    h.dictation.clear();
    h.wake.auto = false;
    h.pending.cancel();
    if let Some(stop) = &h.session { stop.store(true, Relaxed) }
}); car::projection::close() }

fn login() -> std::result::Result<Login, String> {
    // A cancelled attempt can still be finishing an account refresh in the background.
    static REFRESH: Mutex<()> = Mutex::new(());
    let _guard = REFRESH.lock().unwrap();
    let login = hub(|h| h.login.clone()).ok_or("로그인이 필요해요")?;
    if login.fresh() { return Ok(login) }
    let login = login.refreshed().map_err(|e| e.to_string())?;
    hub(|h| h.login = Some(login.clone()));
    // The old one no longer works, so the app has to learn the new one now.
    let sealed = link::text(&link::seal(&hub(|h| h.secret), b"login", &login.save()));
    if !call("save", &sealed).contains("ok=") { crate::log("the app did not take the new sign-in") }
    Ok(login)
}

/// Asks the app something. Android tells it that the question comes from the shell user.
fn call(method: &str, arg: &str) -> String { run(&["content", "call", "--uri", "content://dev.dashhands", "--method", method, "--arg", arg]) }

// ---- steering wheel button

mod keys;

fn button_event(event: press::Event, media: bool) {
    let hit = hub(|h| {
        let learning = h.learning.is_some_and(|l| l.elapsed() <= Duration::from_secs(15));
        if media { return !learning && h.extra.add(event) }
        if event.down { h.down.get_or_insert(event.at); }
        else {
            let held = h.down.take().is_some_and(|d| event.at - d >= 600);
            h.press = Some((event.code, held, Instant::now()));
        }
        !learning && h.chosen.as_mut().is_some_and(|p| p.add(event))
    });
    if !hit { return }
    let started = Instant::now();
    if !hub(|h| h.extra.allow(media, started)) { return }
    if hub(|h| h.session.is_some()) { return end() }
    let mode=hub(|h|Target::from(&h.settings));
    let screen=car::probe();
    if !mode.car(screen.is_some()) {
        // A paired accessory must not gain phone-screen access merely because
        // Android Auto disconnected. Phone hardware control is explicit.
        if mode==Target::Phone { phone_request(String::new(),None,None); }
        return
    }
    if !screen.as_ref().is_some_and(|s|s.can_listen()) {return}
    crate::log("called by the button");
    start_session(String::new(), screen, started, None)
}

/// Android Auto writes every button it receives to the log. Buttons cannot be taken from it, only noticed.
fn buttons() {
    loop {
        // Only lines written by Android Auto itself count.
        let list = run(&["cmd", "package", "list", "packages", "-U", "com.google.android.projection.gearhead"]);
        let uid = list.lines().find_map(|l| l.split_once("gearhead uid:").map(|l| l.1.trim().to_string()));
        let from = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        if let Some(mut log) = uid.and_then(|uid| Command::new("logcat").args(["-v", "epoch", "-T", "1", &format!("--uid={uid}"), "-s", "CAR.CAM:I"]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()) {
            for line in BufReader::new(log.stdout.take().unwrap()).lines() {
                let Ok(line) = line else { break };
                let Some(event) = press::read(&line).filter(|e| e.at >= from) else { continue };
                button_event(event, false);
            }
            let _ = log.kill();
            let _ = log.wait();
        }
        thread::sleep(Duration::from_secs(3));
    }
}

fn apply(settings: Value) {
    let (code, way) = (settings["button"].as_i64().unwrap_or(0), settings["way"].as_i64().unwrap_or(press::TWICE));
    let extra = settings["media_button"].as_i64().filter(|c| matches!(c, 87 | 88));
    let mut keys = keys::KEYS.lock().unwrap();
    hub(|h| {
        h.extra.configure(extra);
        if Target::from(&settings)!=Target::from(&h.settings) {
            h.wake.retarget();
        }
        h.wake.configure(crate::wake::Mode::from(&settings));
        let phone = settings["phone_wake"] == true;
        if h.wake.phone != phone {
            h.wake.phone = phone;
            h.wake.epoch = h.wake.epoch.wrapping_add(1);
        }
        if h.wake.auto && (h.wake.mode != crate::wake::Mode::Live || (h.wake.following && settings["wake_follow"] != true)) {
            if let Some(stop) = &h.session { stop.store(true, Relaxed) }
        }
        if h.chosen.as_ref().is_none_or(|p| (p.code, p.way) != (code, way)) || h.learning.is_some() {
            h.chosen = (code != 0).then(|| Presses::new(code, way));
            h.down = None;
            h.press = None;
        }
        *car::LOOK.lock().unwrap() = Some(crate::look::Look::from(&settings));
        h.settings = settings;
        h.learning = None;
    });
    if let Some(keys) = keys.as_mut() { keys.enable(extra.is_some()) }
}

#[derive(Clone, Copy)]
struct WidgetRequest {
    origin: Option<(f32,f32)>, handoff: Option<(f32,f32)>, followup: bool, context_id: i32,
    diameter: i32, pose_epoch: u64, bridge: bool, bridge_test: bool, widget_id:u64,
}

const BRIDGE_WAIT: Duration = Duration::from_millis(3800);
const BRIDGE_FAILED: &str = "핸즈 표시를 확인하지 못해 요청을 중단했어요.";
struct BridgeAck {
    deadline: Instant,
    ready: mpsc::SyncSender<()>,
}

fn phone_request(text: String, epoch: Option<u64>, widget: Option<WidgetRequest>) -> Option<&'static str> {
    let deadline = Instant::now() + BRIDGE_WAIT;
    let bridge = widget.is_some_and(|w| w.bridge);
    let testing = widget.is_some_and(|w| w.bridge_test);
    if testing && !bridge || bridge && widget.is_none_or(|w| w.handoff.is_none() || w.diameter <= 0) {
        return Some("핸즈 위치를 확인해 주세요.")
    }
    let origin = widget.as_ref().and_then(|w| w.origin);
    let followup = !testing && epoch.is_none() && widget.is_some_and(|w| w.followup);
    let request = match crate::panel::PhoneRequest::parse(&text) {
        Ok(request) => request,
        Err(reason) => return Some(reason),
    };
    if !car::phone::unlocked() {
        hub(|h| h.phone_context.clear());
        return Some("폰 잠금을 먼저 풀어 주세요.")
    }
    let context_id = widget.map_or(0, |w| w.context_id);
    let user = if followup { phone_session::current_user() } else { None };
    let stop = hub(|h| {
        if !testing && h.login.is_none() { return Err("먼저 로그인해 주세요.") }
        if h.session.is_some() { return Err("이미 핸즈가 실행 중입니다.") }
        if epoch.is_some_and(|e| !h.wake.phone || h.wake.epoch != e || h.dictation.active()) { return Err("음성 호출이 꺼졌어요.") }
        let previous = h.phone_context.take(context_id, user, Instant::now());
        let stop = reserve(h, Instant::now());
        h.state = "phone".into();
        Ok((stop, previous))
    });
    let (stop, previous) = match stop { Ok(pair) => pair, Err(reason) => return Some(reason) };
    // The zero-capacity rendezvous prevents a late frame from starting AI after
    // this request has timed out. No hub lock is held while waiting for it.
    let (ack, waiting) = if bridge {
        let (ready, rx) = mpsc::sync_channel(0);
        (Some(BridgeAck { deadline, ready }), Some((rx, stop.clone())))
    } else { (None, None) };
    thread::spawn(move || {
        let result = phone_session(request, stop.clone(), epoch, widget, user.is_some(), previous, ack);
        if let Err(e) = &result { crate::log(&format!("phone session failed: {e}")) }
        let reply = user.filter(|_| matches!(result, Ok(true)) && !stop.load(Relaxed));
        if reply.is_some() { hub(|h| h.phone_reply = Some(stop.clone())); }
        finish(result.err().map_or("idle".into(), |e| format!("failed: {e}")), None, false);
        if let Some(user) = reply { phone_session::show_followup(user, origin, &stop, &text); }
        // The cursor is closed and am start -W has given Follow a chance to
        // acquire its own panel before releasing this widget session.
        if let Some(id)=widget.map(|w|w.widget_id).filter(|id|*id!=0) {
            if !call("widget_return",&id.to_string()).contains("ok=") {
                crate::log("widget return notification failed");
            }
        }
    });
    if let Some((rx, cancel)) = waiting {
        if rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_err() {
            cancel.store(true, Relaxed);
            return Some(BRIDGE_FAILED)
        }
    }
    None
}

mod phone_session;
use phone_session::phone_session;

fn answer(mut question: Value) -> Value {
    let mut rejected = None;
    if question["do"]=="routed" {
        let mode=Target::from(&question);
        let Some(wants_car)=question["car"].as_bool() else {return json!({"rejected":"대상을 확인해 주세요."})};
        let screen=if mode==Target::Phone {None} else {car::probe()};
        if let Err(message)=mode.check(screen.is_some(),wants_car) {
            return json!({"rejected":message,"connected":screen.is_some()});
        }
        if wants_car {
            if !screen.as_ref().is_some_and(|s|s.can_listen()) {
                return json!({"rejected":"지금은 차량 화면을 조작할 수 없어요."})
            }
            if question["bridgeTest"]==true {return json!({"rejected":"전환 테스트는 폰에서만 가능해요."})}
            let text=question["task"].as_str().unwrap_or("");
            if text.is_empty() {
                if hub(|h|h.session.is_some() || h.login.is_none()) {return json!({"rejected":"로그인과 진행 중인 명령을 확인해 주세요."})}
                start_session(String::new(),screen,Instant::now(),None);
            } else {
                rejected=submit(text,question["lines"]==true).err();
            }
            return json!({"carAccepted":rejected.is_none(),"rejected":rejected})
        }
        if question["lines"]==true {return json!({"rejected":"줄별 실행은 차량에서만 사용할 수 있어요."})}
        question["do"]="phone".into();
    }
    let context_id = question["contextId"].as_u64().and_then(|v| i32::try_from(v).ok()).unwrap_or(0);
    match question["do"].as_str().unwrap_or("") {
        "dismiss_context" => {
            hub(|h| h.phone_context.dismiss(context_id));
            return json!({});
        }
        op @ ("dictate" | "dictation" | "cancel_dictation") => {
            let response = dictation::answer(op, question["id"].as_str().unwrap_or(""));
            if op == "dictate" && response["phase"] == "preparing" { hub(|h| {
                h.phone_reply = None;
                if context_id == 0 { h.phone_context.clear(); }
            }); }
            return response
        }
        "display" => return json!({"size": car::probe().map(|p| p.size)}),
        "settings" => apply(question["settings"].clone()),
        "login" => hub(|h| {
            h.phone_context.clear();
            h.phone_reply = None;
            h.login = question["login"].as_str().and_then(link::bytes).and_then(|b| Login::load(&b));
            if h.login.is_none() {
                h.pending.cancel();
                if let Some(stop) = &h.session { stop.store(true,Relaxed) }
            }
        }),
        "submit" => rejected = submit(question["task"].as_str().unwrap_or(""),question["lines"] == true).err(),
        "clear_pending" => hub(|h| h.pending.cancel()),
        "start" => begin(question["task"].as_str().unwrap_or("").into()),
        "stop" => end(),
        "phone" => {
            let bridge = question["bridge"] == true;
            let bridge_test = question["bridgeTest"] == true;
            rejected = match question["task"].as_str().or_else(|| bridge_test.then_some("")) {
            Some(task) => {
                let point = |field: &str| question[field].as_array().and_then(|xy| {
                    let [x, y] = xy.as_slice() else { return None };
                    let (x,y) = (x.as_f64()? as f32, y.as_f64()? as f32);
                    (x.is_finite() && y.is_finite() && x >= 0. && y >= 0.).then_some((x,y))
                });
                let diameter = question["diameter"].as_i64().and_then(|d|i32::try_from(d).ok()).unwrap_or(0);
                let pose_epoch=question["poseEpoch"].as_u64().unwrap_or(0);
                let widget_id=question["widgetId"].as_u64().unwrap_or_default();
                phone_request(task.into(), None, Some(WidgetRequest { origin:point("origin"), handoff:point("handoff"), followup: question["followup"] == true, context_id, diameter, pose_epoch, bridge, bridge_test, widget_id }))
            }
            None => Some("명령 형식을 확인해 주세요."),
            };
            if bridge || bridge_test { return json!({"bridgeReady":rejected.is_none(), "rejected":rejected}) }
        }
        "phone_demo" => {
            let stop = hub(|h| if h.session.is_some() { None } else { Some(reserve(h, Instant::now())) });
            if let Some(stop) = stop {
                thread::spawn(move || {
                    car::projection::close();
                    let ok = car::phone::demo(&stop);
                    let state = if ok || stop.load(Relaxed) { "idle" } else { "failed: 폰 잠금을 풀고 삼성 계산기를 세로 화면에서 열어 주세요." };
                    finish(state.into(), None, false);
                });
            }
        }
        "sample" => sample(),
        "learn" => hub(|h| { h.press = None; h.learning = Some(Instant::now()) }),
        "replace" => {
            end();
            let command = question["command"].as_str().unwrap_or("").to_string();
            thread::spawn(move || { thread::sleep(Duration::from_millis(200)); run(&["sh", "-c", &command]); std::process::exit(0) });
        }
        "quit" => { end(); thread::spawn(|| { thread::sleep(Duration::from_millis(200)); std::process::exit(0) }); }
        _ => {}
    }
    hub(|h| json!({"audio_frames": h.audio_frames, "level": h.level, "pid": std::process::id(), "version": env!("CARGO_PKG_VERSION"), "build": build(), "state": h.state, "signed_in": h.login.is_some(), "busy": h.session.is_some(),
        "timing": h.timing.status(), "queued": h.pending.len(), "panel": car::projection::current(),
        "current": h.current, "pending": h.pending.preview(), "rejected": rejected,
        "wake_note": h.wake.note, "wake_hits": h.wake.hits,
        "media_input": h.extra.recent().map(|(code, interval)| json!({"code": code, "interval": interval})),
        "media_error": h.extra.enabled() && !keys::ACTIVE.load(Relaxed),
        "press": h.press.map(|(code, held, _)| json!({"code": code, "held": held}))}))
}

/// Tells an updated app from the process that still runs the old one.
pub fn build() -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    include_str!(concat!(env!("OUT_DIR"), "/build.txt")).hash(&mut h);
    h.finish()
}

fn serve(nonce: &str) -> std::result::Result<(), String> {
    let server = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = server.local_addr().map_err(|e| e.to_string())?.port();
    let reply = call("hello", &format!("{nonce}.{port}"));
    let field = |name: &str| reply.split([',', '{', '}', '[', ']']).find_map(|f| f.trim().strip_prefix(name)?.strip_prefix('=').map(str::to_string)).and_then(|f| link::bytes(&f));
    let secret: Secret = field("secret").and_then(|s| s.try_into().ok()).ok_or("the app did not answer")?;
    hub(|h| { h.secret = secret; h.login = field("login").and_then(|l| Login::load(&l)); h.state = "idle".into() });
    apply(field("settings").and_then(|s| serde_json::from_slice(&s).ok()).unwrap_or(json!({})));
    crate::log("shell process is ready");
    if let Some(task) = option_env!("DASHHANDS_TRIAL").filter(|t| t.len() > 1) { begin(task.into()) }
    thread::spawn(buttons);
    listener::start();
    // Each worker accepts directly from the same kernel queue. A live
    // dictation occupies one worker, leaving others for controls and status.
    let server = Arc::new(server);
    let serve_rpc = move || {
        for stream in server.incoming().flatten() {
            if let Err(e) = link::answer(stream, &secret, answer) {
                crate::log(&format!("link: {e}"));
            }
        }
    };
    for _ in 0..3 { thread::spawn(serve_rpc.clone()); }
    serve_rpc();
    Ok(())
}

/// Shows what works without an account: finds the car screen, moves Hands, presses, records, and listens.
fn attempt(args: &[String], visual_only: bool) {
    if let Some(look) = std::env::var("LOOK").ok().and_then(|l| serde_json::from_str(&l).ok()) { apply(look) }
    let stop = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let _awake = power::Awake::new();
    println!("awake after {} ms", start.elapsed().as_millis());
    let Some(mut stage) = Stage::open(stop.clone(), !visual_only) else { return println!("no car screen") };
    println!("car {}x{}, opened in {} ms", stage.car.width, stage.car.height, start.elapsed().as_millis());
    let greeting = visual_only && args.first().is_some_and(|a| a == "greeting");
    if greeting { stage.car.mood(Mood::Listen) }
    if !visual_only {
        stage.listen();
        stage.car.mood(Mood::Listen);
        stage.car.say(&std::env::var("SAY").unwrap_or("말씀하세요".into()));
    }
    let points: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let (mut out, mut frames, mut sounds, mut step, begin) = (Vec::new(), 0, 0, 0, Instant::now());
    let duration = if greeting { 4 } else if visual_only { 2 + points.len() as u64 } else { 9 };
    while begin.elapsed() < Duration::from_secs(duration) {
        while let Some((data, taken)) = stage.video.next() { if frames == 0 { println!("first picture after {} ms, {} ms old", stage.start.elapsed().as_millis(), (media::now() - taken) / 1000) } frames += 1; out.extend(data) }
        while stage.sound().is_some() { sounds += 1 }
        if greeting {
            if step == 0 && begin.elapsed().as_millis() >= 1950 { stage.car.mood(Mood::Cheer); step = 1 }
            if step == 1 && begin.elapsed().as_millis() >= 1950 + hands::greeting::Clip::CatchBreath.duration() as u128 { stage.car.mood(Mood::Leave); step = 2 }
        }
        if step * 2 + 1 < points.len() && begin.elapsed() > Duration::from_millis(1500 + 2000 * step as u64) {
            let (x, y) = (points[step * 2], points[step * 2 + 1]);
            (&mut &*stage.car).aim(x, y);
            thread::sleep((&&*stage.car).travel());
            let down = (&mut &*stage.car).touch(skydive::pointer::Touch::Down, x, y);
            thread::sleep(Duration::from_millis(45));
            println!("press {x},{y}: {}", (&mut &*stage.car).touch(skydive::pointer::Touch::Up, x, y) && down);
            step += 1;
            if step * 2 + 1 >= points.len() { stage.car.say("다 했어요"); stage.car.mood(Mood::Cheer) }
        }
        thread::sleep(Duration::from_millis(5));
    }
    stop.store(true, Relaxed);
    stage.car.close();
    println!("{frames} pictures, {} KB, {sounds} pieces of sound", out.len() / 1024);
    // A local display check needs neither a recording on the phone nor a Skydive session.
    if visual_only {
        println!("video={}", link::text(&out));
    } else {
        let _ = std::fs::write("/data/local/tmp/dashhands.h264", out);
    }
    let status = std::fs::read_to_string("/proc/self/smaps_rollup").unwrap_or_default();
    println!("{}", status.lines().find(|l| l.starts_with("Pss:")).unwrap_or(""));
}

/// Local 10 s signal check. Only report levels and packet counts, never store audio.
fn check_mic() {
    let mut block = [0i16; BLOCK];
    let mic = match Mic::open() { Ok(m) => m, Err(e) => return println!("mic open error {e}") };
    let Some(mut encoder) = Speech::new() else { return println!("Opus unavailable") };
    let start = Instant::now();
    for second in 1..=10 {
        let (mut peak, mut frames, mut packets, mut bytes) = (0i64, 0, 0, 0);
        while start.elapsed() < Duration::from_secs(second) {
            match mic.read(&mut block) {
                Ok(()) => {},
                Err(0) => continue,
                Err(e) => return println!("mic read error {e}"),
            }
            frames += 1;
            peak = peak.max(block.iter().map(|&v| i64::from(v).pow(2)).sum());
            for packet in encoder.encode(&block) {
                packets += 1;
                bytes += packet.len();
            }
        }
        let db = 10. * (peak as f64 / (BLOCK as f64 * 32768.0 * 32768.0)).log10();
        println!("t={second}s peak_rms={db:.1}dBFS frames={frames} opus={packets} bytes={bytes}");
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Shell_main(mut env: JNIEnv, _: JClass, args: JObjectArray) {
    let args: Vec<String> = (0..env.get_array_length(&args).unwrap_or(0)).filter_map(|i| { let s = env.get_object_array_element(&args, i).ok()?; env.get_string(&JString::from(s)).ok().map(Into::into) }).collect();
    let ready = java::check(&mut env, "shell start", |env| {
        env.call_static_method("android/os/Looper", "prepareMainLooper", "()V", &[])?;
        env.call_static_method("android/app/ActivityThread", "systemMain", "()Landroid/app/ActivityThread;", &[]).map(drop)
    });
    if ready.is_none() { std::process::exit(1) }
    if args.first().is_some_and(|a| a == "mic-check") { check_mic() }
    else if args.first().is_some_and(|a| a == "caption-check") { spotter::caption_check() }
    else if args.first().is_some_and(|a| a == "pocket-check") { dictation::check() }
    else if args.first().is_some_and(|a| a == "wake-check") {
        println!("car connected={}", car::probe().is_some());
        spotter::check()
    }
    else if args.first().is_some_and(|a| a == "dhu-calculator") { car::projection::trial(crate::panel::App::Calculator) }
    else if args.first().is_some_and(|a| a == "dhu-clock") { car::projection::trial(crate::panel::App::Clock) }
    else if args.first().is_some_and(|a| a == "visual") { attempt(&args[1..], true) }
    else if args.first().is_some_and(|a| a == "try") { attempt(&args[1..], false) }
    else {
        *keys::KEYS.lock().unwrap() = java::check(&mut env, "media keys", keys::Keys::new);
        if args.first().is_some_and(|a| a == "keys-check") {
            if let Some(keys) = keys::KEYS.lock().unwrap().as_mut() {
                keys.enable(true);
                println!("listener active: {}", keys::ACTIVE.load(Relaxed));
                thread::sleep(Duration::from_secs(2));
                keys.enable(false);
                println!("listener removed: {}", !keys::ACTIVE.load(Relaxed));
            }
        } else if let Err(error) = serve(args.first().map_or("", |a| a)) { crate::log(&format!("shell process: {error}")) }
    }
    std::process::exit(0)
}
