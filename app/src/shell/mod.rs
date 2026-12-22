//! Runs as the shell user, started over wireless debugging. It sees, hears and touches for Skydive, and keeps
//! running until the phone restarts, so the steering wheel button works while the app is closed.

mod car;
mod media;
mod power;
mod text;

use crate::{java::{self, Java}, link::{self, Secret}, press::{self, Presses}};
use car::{Car, Mood, run};
use jni::{JNIEnv, errors::Result, objects::{JClass, JObject, JObjectArray, JString}};
use media::{BLOCK, Mic, Speech, Video};
use serde_json::{Value, json};
use skydive::{login::Login, pointer::{Device, Pointer}, session::{self, Options, Outcome, Screen}};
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
struct Hub { settings: Value, login: Option<Login>, secret: Secret, state: String, session: Option<Arc<AtomicBool>>, press: Option<(i64, bool, Instant)>, down: Option<i64>, chosen: Option<Presses>, learning: Option<Instant> }
static HUB: Mutex<Option<Hub>> = Mutex::new(None);
fn hub<T>(work: impl FnOnce(&mut Hub) -> T) -> T { work(HUB.lock().unwrap().get_or_insert_default()) }

// ---- one request

struct Stage { car: Arc<Car>, video: Video, pointer: Pointer, scale: (f32, f32), acted: i64, fresh: bool, stop: Arc<AtomicBool>, sound: Option<mpsc::Receiver<Vec<u8>>>, loud: Arc<AtomicI64>, last: Instant, start: Instant, live: bool, did: bool, voice: bool }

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
        let (width, height) = car::size()?;
        // Larger car screens are sent smaller. Text stays readable.
        let shrink = (1280. / width as f32).min(1.);
        let even = |v: i32| (v as f32 * shrink / 2.).round() as i32 * 2;
        let (w, h) = (even(width), even(height));
        let video = Video::new(w, h)?;
        let car = Car::open(&video, w, h, (width, height))?;
        car.changed();
        Some(Stage { car, video, pointer: Pointer::new(w as i64, h as i64), scale: (width as f32 / w as f32, height as f32 / h as f32), acted: 0, fresh: false, stop, sound: None,
            loud: Arc::default(), last: Instant::now(), start: Instant::now(), live: false, did: false, voice })
    }
    /// Listens on its own thread until the session is over.
    fn listen(&mut self) {
        let (to, from) = mpsc::sync_channel(50);
        let (stop, loud) = (self.stop.clone(), self.loud.clone());
        self.sound = Some(from);
        thread::spawn(move || {
            let mic = match Mic::open() { Ok(mic) => mic, Err(e) => return crate::log(&format!("no microphone: {e}")) };
            let Some(mut speech) = Speech::new() else { return crate::log("no speech encoder") };
            let (mut block, mut heard) = ([0i16; BLOCK], false);
            while !stop.load(Relaxed) && mic.read(&mut block) {
                let level = (block.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / BLOCK as f64).sqrt();
                // Android hands out pure silence when it does not allow the microphone.
                if level > 0. && !std::mem::replace(&mut heard, true) { crate::log("the microphone hears something") }
                if level > 900. { loud.store(media::now(), Relaxed) }
                for packet in speech.encode(&block) { if let Err(mpsc::TrySendError::Disconnected(_)) = to.try_send(packet) { return } }
            }
        });
    }
}

impl Screen for Stage {
    fn picture(&mut self) -> Option<Vec<u8>> {
        self.pointer.tick(&mut Scaled(&self.car, self.scale));
        if self.car.changed() { self.pointer.interrupt(&mut Scaled(&self.car, self.scale)); self.acted = media::now() }
        let (data, taken) = self.video.next()?;
        self.fresh = taken > self.acted;
        Some(data)
    }
    fn sent(&mut self, stamp: u64) { if self.fresh { self.pointer.seen(stamp) } }
    fn refresh(&mut self) { self.video.refresh() }
    fn sound(&mut self) -> Option<Vec<u8>> { self.sound.as_ref()?.try_recv().ok() }
    fn live(&mut self) {
        crate::log(&format!("connected after {} ms", self.start.elapsed().as_millis()));
        (self.live, self.last) = (true, Instant::now());
        self.video.refresh();
        self.car.mood(Mood::Listen);
        self.car.say(if self.voice { "말씀하세요" } else { "" });
        hub(|h| h.state = "live".into());
    }
    fn act(&mut self, command: &Value, stamp: Option<u64>) -> Outcome {
        let outcome = self.pointer.act(command, stamp, &mut Scaled(&self.car, self.scale));
        self.last = Instant::now();
        if self.pointer.blind() { self.acted = media::now() }
        if let Outcome::Later(_) = outcome { return outcome }
        self.did |= outcome == Outcome::Done && command["type"] != "computer.move";
        // Never what was typed, only what kind of thing was done.
        crate::log(&format!("{}: {outcome:?}", command["type"].as_str().unwrap_or("?")));
        outcome
    }
    fn say(&mut self, text: &str) { self.last = Instant::now(); if car::look().shown { self.car.say(text) } if self.did { self.did = false; self.car.mood(Mood::Cheer) } }
    fn done(&mut self) -> bool {
        let quiet = self.last.elapsed().min(Duration::from_micros((media::now() - self.loud.load(Relaxed)).max(0) as u64));
        self.stop.load(Relaxed) || (self.live && quiet > LIMIT_IDLE)
    }
}

fn begin(task: String) {
    let stop = Arc::new(AtomicBool::new(false));
    let ready = hub(|h| {
        if h.session.is_some() { return false }
        h.session = Some(stop.clone());
        h.state = "connecting".into();
        true
    });
    if !ready { return }
    thread::spawn(move || {
        let awake = power::Awake::new();
        let voice = task.is_empty();
        let result = Stage::open(stop.clone(), voice).ok_or("차 화면을 찾지 못했어요".to_string()).and_then(|mut stage| {
            if voice { stage.listen() }
            stage.car.say("연결 중…");
            let result = login().and_then(|login| {
                let effort = hub(|h| h.settings["effort"].as_str().unwrap_or("low").to_string());
                let guide = if voice { format!("{GUIDE}\n{LISTEN}") } else { format!("{GUIDE}\n사용자의 요청:") };
                session::run(Options { login: &login, effort: &effort, task: &task, guide: &guide }, &mut stage).map_err(|e| e.to_string())
            });
            stop.store(true, Relaxed);
            stage.pointer.interrupt(&mut Scaled(&stage.car, stage.scale));
            let text = match &result { Err(_) => "연결이 끊겼어요", Ok(()) if stage.did => "다 했어요", Ok(()) => "종료했어요" };
            stage.car.mood(if result.is_ok() && stage.did { Mood::Cheer } else { Mood::Listen });
            if result.is_err() || voice { stage.car.say(text) }
            thread::sleep(Duration::from_millis(1800));
            stage.car.close();
            result
        });
        drop(awake);
        if let Err(e) = &result { crate::log(&format!("session: {e}")) }
        hub(|h| { h.session = None; h.state = result.err().map_or("idle".into(), |e| format!("failed: {e}")) });
    });
}

/// Shows the chosen caption size in the car for a moment.
fn sample() {
    let stop = Arc::new(AtomicBool::new(false));
    if !hub(|h| { let free = h.session.is_none(); if free { h.session = Some(stop.clone()) } free }) { return }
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
        hub(|h| h.session = None);
    });
}

fn end() { hub(|h| if let Some(stop) = &h.session { stop.store(true, Relaxed) }) }
fn toggle() { if hub(|h| h.session.is_some()) { end() } else { begin(String::new()) } }

fn login() -> std::result::Result<Login, String> {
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
                let hit = hub(|h| {
                    if event.down { h.down.get_or_insert(event.at); }
                    else { let held = h.down.take().is_some_and(|d| event.at - d >= 600); h.press = Some((event.code, held, Instant::now())) }
                    // A button that is being chosen must not call yet.
                    let hit = h.chosen.as_mut().is_some_and(|p| p.add(event));
                    hit && h.learning.is_none_or(|l| l.elapsed() > Duration::from_secs(15))
                });
                if hit { crate::log("called by the button"); toggle() }
            }
            let _ = log.kill();
            let _ = log.wait();
        }
        thread::sleep(Duration::from_secs(3));
    }
}

fn apply(settings: Value) {
    hub(|h| {
        let (code, way) = (settings["button"].as_i64().unwrap_or(0), settings["way"].as_i64().unwrap_or(press::TWICE));
        if h.chosen.as_ref().is_none_or(|p| (p.code, p.way) != (code, way)) { h.chosen = (code != 0).then(|| Presses::new(code, way)) }
        *car::LOOK.lock().unwrap() = Some(crate::look::Look::from(&settings));
        h.settings = settings;
        h.learning = None;
    })
}

fn answer(question: Value) -> Value {
    match question["do"].as_str().unwrap_or("") {
        "display" => return json!({"size": car::size()}),
        "settings" => apply(question["settings"].clone()),
        "login" => hub(|h| h.login = question["login"].as_str().and_then(link::bytes).and_then(|b| Login::load(&b))),
        "start" => begin(question["task"].as_str().unwrap_or("").into()),
        "stop" => end(),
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
    hub(|h| json!({"pid": std::process::id(), "version": env!("CARGO_PKG_VERSION"), "build": build(), "state": h.state, "signed_in": h.login.is_some(), "busy": h.session.is_some(),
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
    for stream in server.incoming().flatten() { thread::spawn(move || if let Err(e) = link::answer(stream, &secret, answer) { crate::log(&format!("link: {e}")) }); }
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
    println!("car {}x{}, opened in {} ms", stage.car.width, stage.car.height, stage.start.elapsed().as_millis());
    if !visual_only {
        stage.listen();
        stage.car.mood(Mood::Listen);
        stage.car.say(&std::env::var("SAY").unwrap_or("말씀하세요".into()));
    }
    let points: Vec<f32> = args.iter().filter_map(|a| a.parse().ok()).collect();
    let (mut out, mut frames, mut sounds, mut step, begin) = (Vec::new(), 0, 0, 0, Instant::now());
    let duration = if visual_only { 2 + points.len() as u64 } else { 9 };
    while begin.elapsed() < Duration::from_secs(duration) {
        while let Some((data, taken)) = stage.video.next() { if frames == 0 { println!("first picture after {} ms, {} ms old", stage.start.elapsed().as_millis(), (media::now() - taken) / 1000) } frames += 1; out.extend(data) }
        while stage.sound().is_some() { sounds += 1 }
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

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Shell_main(mut env: JNIEnv, _: JClass, args: JObjectArray) {
    let args: Vec<String> = (0..env.get_array_length(&args).unwrap_or(0)).filter_map(|i| { let s = env.get_object_array_element(&args, i).ok()?; env.get_string(&JString::from(s)).ok().map(Into::into) }).collect();
    let ready = java::check(&mut env, "shell start", |env| {
        env.call_static_method("android/os/Looper", "prepareMainLooper", "()V", &[])?;
        env.call_static_method("android/app/ActivityThread", "systemMain", "()Landroid/app/ActivityThread;", &[]).map(drop)
    });
    if ready.is_none() { std::process::exit(1) }
    if args.first().is_some_and(|a| a == "visual") { attempt(&args[1..], true) }
    else if args.first().is_some_and(|a| a == "try") { attempt(&args[1..], false) }
    else if let Err(error) = serve(args.first().map_or("", |a| a)) { crate::log(&format!("shell process: {error}")) }
    std::process::exit(0)
}
