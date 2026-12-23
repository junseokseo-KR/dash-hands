//! Gets the shell process running through the phone's own wireless debugging, and finds it again later.

use crate::{account, java::{self, Java}, link::{self, Secret}, main_screen};
use jni::{JNIEnv, errors::Result, objects::{GlobalRef, JObject}};
use serde_json::{Value, json};
use std::{sync::{Mutex, atomic::{AtomicBool, Ordering::Relaxed}}, thread, time::{Duration, Instant}};

#[derive(Clone, PartialEq, Default, Debug)]
pub enum Access { #[default] Unknown, Unpaired, Pairing, Starting, On, Failed(String) }

pub static ACCESS: Mutex<Access> = Mutex::new(Access::Unknown);
static LINK: Mutex<Option<(u16, Secret)>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn set(access: Access) { *ACCESS.lock().unwrap() = access; main_screen::redraw() }

pub fn settings(env: &mut JNIEnv, context: &JObject) -> Value {
    account::path(env, context, "settings").ok().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(json!({"button": 0, "way": 1, "effort": "low"}))
}
pub fn change(env: &mut JNIEnv, context: &JObject, name: &str, value: Value) -> Result<()> {
    let mut settings = settings(env, context);
    settings[name] = value;
    let _ = std::fs::write(account::path(env, context, "settings")?, settings.to_string());
    thread::spawn(move || ask(json!({"do": "settings", "settings": settings})));
    Ok(())
}

/// Asks the shell process. None when it is not running.
pub fn ask(question: Value) -> Option<Value> {
    let (port, secret) = (*LINK.lock().unwrap())?;
    link::ask(port, &secret, &question).ok()
}

pub fn dictation_link() -> Option<link::Connection> {
    let (port, secret) = (*LINK.lock().unwrap())?;
    link::Connection::connect(port, secret).ok()
}

/// A new command line for the shell process. It answers once that process stands on its own: hanging up
/// earlier would take it down too. Its number works once, and only for the shell user.
fn command(env: &mut JNIEnv, context: &JObject) -> Result<String> {
    let nonce = link::text(&rand::random::<[u8; 24]>());
    let _ = std::fs::write(account::path(env, context, "nonce")?, &nonce);
    let info = env.call(context, "getApplicationInfo", "()Landroid/content/pm/ApplicationInfo;", &[])?;
    let apk = env.get_field(&info, "sourceDir", "Ljava/lang/String;")?.l()?;
    let apk = env.string(apk)?.unwrap_or_default();
    Ok(format!("pm grant dev.dashhands android.permission.WRITE_SECURE_SETTINGS; (CLASSPATH='{apk}' setsid app_process -Djava.library.path='{apk}!/lib/arm64-v8a' /system/bin --nice-name=dashhands dev.dashhands.Shell {nonce} </dev/null >/dev/null 2>&1 &); for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do pidof dashhands >/dev/null && break; sleep 0.2; done; echo started"))
}

/// The shell process reports here. Returns what it needs.
pub fn hello(env: &mut JNIEnv, context: &JObject, arg: &str) -> Result<Option<[(&'static str, String); 3]>> {
    let file = account::path(env, context, "nonce")?;
    let known = std::fs::read_to_string(&file).unwrap_or_default();
    let Some((nonce, port)) = arg.split_once('.').and_then(|(n, p)| Some((n, p.parse::<u16>().ok()?))) else { return Ok(None) };
    if known.is_empty() || nonce != known { return Ok(None) }
    let _ = std::fs::remove_file(file);
    let secret: Secret = rand::random();
    account::store(env, context, "link", &[&port.to_le_bytes()[..], &secret].concat())?;
    *LINK.lock().unwrap() = Some((port, secret));
    let login = account::fetch(env, context, "sign-in")?.unwrap_or_default();
    let settings = settings(env, context).to_string();
    set(Access::On);
    Ok(Some([("secret", link::text(&secret)), ("login", link::text(&login)), ("settings", link::text(settings.as_bytes()))]))
}

/// The shell process has renewed the sign-in.
pub fn save(env: &mut JNIEnv, context: &JObject, arg: &str) -> Result<bool> {
    recall(env, context)?;
    let Some((_, secret)) = *LINK.lock().unwrap() else { return Ok(false) };
    let Some(login) = link::bytes(arg).and_then(|b| link::open(&secret, b"login", &b)) else { return Ok(false) };
    account::store(env, context, "sign-in", &login)
}

pub(crate) fn recall(env: &mut JNIEnv, context: &JObject) -> Result<()> {
    if LINK.lock().unwrap().is_some() { return Ok(()) }
    if let Some(data) = account::fetch(env, context, "link")? && let Some((port, secret)) = data.split_at_checked(2) && let Ok(secret) = secret.try_into() {
        *LINK.lock().unwrap() = Some((u16::from_le_bytes([port[0], port[1]]), secret));
    }
    Ok(())
}

/// Allowed once the shell process has run for the first time.
fn wireless(env: &mut JNIEnv, context: &JObject, on: bool) -> Result<bool> {
    let resolver = env.call(context, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?;
    let name = env.text("adb_wifi_enabled")?;
    let now = env.call_static_method("android/provider/Settings$Global", "getInt", "(Landroid/content/ContentResolver;Ljava/lang/String;I)I", &[(&resolver).into(), (&name).into(), 0.into()])?.i()?;
    if now == on as i32 { return Ok(true) }
    env.call_static_method("android/provider/Settings$Global", "putInt", "(Landroid/content/ContentResolver;Ljava/lang/String;I)Z", &[(&resolver).into(), (&name).into(), (on as i32).into()])?.z()
}

fn connect(context: &GlobalRef) -> std::result::Result<(), Access> {
    let failed = |text: &str| Access::Failed(text.into());
    java::attached("link", |env| recall(env, context.as_obj()));
    if let Some(status) = ask(json!({"do": "status"})) {
        if status["build"].as_u64() == Some(crate::shell::build()) { return Ok(()) }
        // An update: the old process starts the new one, so this works without wireless debugging.
        set(Access::Starting);
        let command = java::attached("command", |env| command(env, context.as_obj())).ok_or(failed("앱 정보를 읽지 못했습니다"))?;
        *LINK.lock().unwrap() = None;
        let (port, secret) = java::attached("link", |env| account::fetch(env, context.as_obj(), "link")).flatten()
            .and_then(|d| Some((u16::from_le_bytes([d[0], d[1]]), d[2..].try_into().ok()?))).ok_or(failed("다시 시작하지 못했습니다"))?;
        let _ = link::ask(port, &secret, &json!({"do": "replace", "command": command}));
        return arrive().ok_or(failed("다시 시작하지 못했습니다"));
    }
    // For development without pairing: a computer that is already connected runs the command.
    if option_env!("DASHHANDS_TRIAL").is_some() {
        *LINK.lock().unwrap() = None;
        crate::log(&format!("trial: {}", java::attached("command", |env| command(env, context.as_obj())).unwrap_or_default()));
        return arrive().ok_or(Access::Unpaired);
    }
    let key = java::attached("key", |env| account::fetch(env, context.as_obj(), "adb")).flatten().and_then(|k| adb::Key::load(&k)).ok_or(Access::Unpaired)?;
    set(Access::Starting);
    java::attached("wireless debugging", |env| wireless(env, context.as_obj(), true));
    let address = (0..4).find_map(|i| {
        if i > 0 { thread::sleep(Duration::from_millis(1200)) }
        adb::find()
    }).ok_or(failed("무선 디버깅이 꺼져 있습니다. Wi-Fi에 연결하고 켜 주세요"))?;
    let mut adb = adb::Adb::connect(address, &key).map_err(|e| { crate::log(&format!("adb: {e}")); Access::Unpaired })?;
    // Closing the only debugging transport can stop adbd and the shell with it.
    // Leave the choice to enable USB debugging to the device owner.
    let disconnect = java::attached("settings", |env| Ok(settings(env, context.as_obj())["wireless_off"] == true)).unwrap_or(false);
    if disconnect && !adb.run("settings get global adb_enabled", |out| out.contains('\n')).is_ok_and(|out| out.trim() == "1") {
        return Err(failed("USB 디버깅이 꺼져 있습니다. ‘무선 디버깅 켜 두기’를 선택하고 다시 연결하세요"));
    }
    *LINK.lock().unwrap() = None;
    let command = java::attached("command", |env| command(env, context.as_obj())).ok_or(failed("앱 정보를 읽지 못했습니다"))?;
    adb.run(&command, |out| out.contains("started")).map_err(|e| { crate::log(&format!("adb: {e}")); failed("권한 프로세스를 켜지 못했습니다") })?;
    arrive().ok_or(failed("권한 프로세스가 응답하지 않습니다"))?;
    java::attached("wireless debugging", |env| if disconnect { wireless(env, context.as_obj(), false) } else { Ok(true) });
    Ok(())
}

fn arrive() -> Option<()> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12) {
        if LINK.lock().unwrap().is_some() { return Some(()) }
        thread::sleep(Duration::from_millis(100));
    }
    None
}

/// Finds or starts the shell process. Blocks for a few seconds.
pub fn ensure(context: &GlobalRef) -> bool {
    if BUSY.swap(true, Relaxed) { return false }
    let result = connect(context);
    BUSY.store(false, Relaxed);
    let on = result.is_ok();
    let access = result.err().unwrap_or(Access::On);
    if access != Access::On { crate::log(&format!("access: {access:?}")) }
    if !(access == Access::Unpaired && *ACCESS.lock().unwrap() == Access::Pairing) { set(access) }
    on
}

/// Pairs with the dialog that is open in the settings right now.
pub fn pair(context: &GlobalRef, code: &str) {
    let code: String = code.chars().filter(char::is_ascii_digit).collect();
    set(Access::Starting);
    let stored = java::attached("key", |env| account::fetch(env, context.as_obj(), "adb")).flatten().and_then(|k| adb::Key::load(&k));
    let Some(key) = stored.or_else(|| adb::Key::new().ok()) else { return set(Access::Failed("키를 만들지 못했습니다".into())) };
    let mut problem = "페어링 창을 찾지 못했습니다. 창을 열어 둔 채로 입력해 주세요".to_string();
    for address in adb::open() {
        match adb::pair(address, &code, &key, "dashhands@phone") {
            Ok(()) => {
                java::attached("key", |env| account::store(env, context.as_obj(), "adb", key.save()));
                crate::log("paired");
                thread::sleep(Duration::from_millis(500));
                ensure(context);
                return;
            }
            Err(error) => if error.to_string().contains("wrong pairing code") { problem = "코드가 맞지 않습니다. 새 코드로 다시 해 주세요".into(); break }
        }
    }
    set(Access::Failed(problem));
}

pub fn global(env: &mut JNIEnv, context: &JObject) -> Result<GlobalRef> {
    let app = env.call(context, "getApplicationContext", "()Landroid/content/Context;", &[])?;
    env.new_global_ref(app)
}
