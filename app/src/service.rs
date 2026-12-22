//! Keeps the app awake while something is going on: signing in, pairing, or reconnecting after a restart.

use crate::{java::{self, Java}, setup};
use jni::{JNIEnv, errors::Result, objects::{JObject, JValue}, sys::{jint, jobject}};
use std::{thread, time::Duration};

const SPECIAL_USE: i32 = 1 << 30;

fn intent<'a>(env: &mut JNIEnv<'a>, action: &str) -> Result<JObject<'a>> {
    // By name, because threads started in Rust cannot look up our own classes.
    let (package, class, action) = (env.text("dev.dashhands")?, env.text("dev.dashhands.Keep")?, env.text(action)?);
    let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])?;
    env.run(&intent, "setClassName", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[(&package).into(), (&class).into()])?;
    Ok(intent)
}
pub fn start(env: &mut JNIEnv, context: &JObject, action: &str) -> Result<()> {
    let intent = intent(env, action)?;
    env.run(context, "startForegroundService", "(Landroid/content/Intent;)Landroid/content/ComponentName;", &[(&intent).into()])
}
pub fn stop(env: &mut JNIEnv, context: &JObject) -> Result<()> {
    let intent = intent(env, "")?;
    env.run(context, "stopService", "(Landroid/content/Intent;)Z", &[(&intent).into()])
}

#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Keep_onBind(_: JNIEnv, _: JObject, _: JObject) -> jobject { std::ptr::null_mut() }
#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Keep_onDestroy(_: JNIEnv, _: JObject) {}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Keep_onStartCommand(mut env: JNIEnv, this: JObject, given: JObject, _: jint, _: jint) -> jint {
    java::check(&mut env, "service", |env| {
        let action = if given.is_null() { None } else { let action = env.call(&given, "getAction", "()Ljava/lang/String;", &[])?; env.string(action)? }.unwrap_or_default();
        foreground(env, &this, match action.as_str() { "pair" => "페어링 코드 6자리를 여기에 입력하세요", "code" => "연결하는 중입니다", "wake" => "다시 연결하는 중입니다", _ => "로그인을 기다리는 중입니다" }, action == "pair")?;
        let context = setup::global(env, &this)?;
        match action.as_str() {
            "code" => {
                let results = env.call_static_method("android/app/RemoteInput", "getResultsFromIntent", "(Landroid/content/Intent;)Landroid/os/Bundle;", &[(&given).into()])?.l()?;
                let mut code = None;
                if !results.is_null() {
                    let name = env.text("code")?;
                    let text = env.call(&results, "getCharSequence", "(Ljava/lang/String;)Ljava/lang/CharSequence;", &[(&name).into()])?;
                    if !text.is_null() { let text = env.call(&text, "toString", "()Ljava/lang/String;", &[])?; code = env.string(text)? }
                }
                // Only the shell user may start this service from outside, so a connected computer can pass the code too.
                if code.is_none() { let name = env.text("code")?; let text = env.call(&given, "getStringExtra", "(Ljava/lang/String;)Ljava/lang/String;", &[(&name).into()])?; code = env.string(text)? }
                thread::spawn(move || {
                    setup::pair(&context, &code.unwrap_or_default());
                    java::attached("stop", |env| stop(env, context.as_obj()));
                });
            }
            "wake" => drop(thread::spawn(move || {
                // Wi-Fi can take a while after a restart.
                for _ in 0..20 { if setup::ensure(&context) { break } thread::sleep(Duration::from_secs(10)) }
                java::attached("stop", |env| stop(env, context.as_obj()));
            })),
            _ => {}
        }
        Ok(())
    });
    2 // START_NOT_STICKY
}

fn foreground(env: &mut JNIEnv, service: &JObject, text: &str, ask: bool) -> Result<()> {
    const B: &str = "android/app/Notification$Builder";
    let (id, title, text) = (env.text("setup")?, env.text("Hands")?, env.text(text)?);
    let channel = env.new_object("android/app/NotificationChannel", "(Ljava/lang/String;Ljava/lang/CharSequence;I)V", &[(&id).into(), (&title).into(), JValue::Int(if ask { 4 } else { 2 })])?;
    let name = env.text("notification")?;
    let manager = env.call(service, "getSystemService", "(Ljava/lang/String;)Ljava/lang/Object;", &[(&name).into()])?;
    env.run(&manager, "createNotificationChannel", "(Landroid/app/NotificationChannel;)V", &[(&channel).into()])?;
    let builder = env.new_object(B, "(Landroid/content/Context;Ljava/lang/String;)V", &[service.into(), (&id).into()])?;
    env.run(&builder, "setSmallIcon", &format!("(I)L{B};"), &[JValue::Int(0x0108_009b)])?;
    env.run(&builder, "setContentTitle", &format!("(Ljava/lang/CharSequence;)L{B};"), &[(&title).into()])?;
    env.run(&builder, "setContentText", &format!("(Ljava/lang/CharSequence;)L{B};"), &[(&text).into()])?;
    if ask {
        // The pairing dialog closes when its page is left, so the digits are typed into the notification.
        let (key, label) = (env.text("code")?, env.text("코드 입력")?);
        let input = env.new_object("android/app/RemoteInput$Builder", "(Ljava/lang/String;)V", &[(&key).into()])?;
        env.run(&input, "setLabel", "(Ljava/lang/CharSequence;)Landroid/app/RemoteInput$Builder;", &[(&label).into()])?;
        let input = env.call(&input, "build", "()Landroid/app/RemoteInput;", &[])?;
        let intent = intent(env, "code")?;
        // Update current, mutable: the system adds the typed text.
        let pending = env.call_static_method("android/app/PendingIntent", "getForegroundService", "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
            &[service.into(), 1.into(), (&intent).into(), JValue::Int(0x0800_0000 | 0x0200_0000)])?.l()?;
        const A: &str = "android/app/Notification$Action$Builder";
        let action = env.new_object(A, "(Landroid/graphics/drawable/Icon;Ljava/lang/CharSequence;Landroid/app/PendingIntent;)V", &[(&JObject::null()).into(), (&label).into(), (&pending).into()])?;
        env.run(&action, "addRemoteInput", &format!("(Landroid/app/RemoteInput;)L{A};"), &[(&input).into()])?;
        let action = env.call(&action, "build", "()Landroid/app/Notification$Action;", &[])?;
        env.run(&builder, "addAction", &format!("(Landroid/app/Notification$Action;)L{B};"), &[(&action).into()])?;
    }
    let notice = env.call(&builder, "build", "()Landroid/app/Notification;", &[])?;
    env.run(service, "startForeground", "(ILandroid/app/Notification;I)V", &[JValue::Int(1), (&notice).into(), JValue::Int(SPECIAL_USE)])
}
