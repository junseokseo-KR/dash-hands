//! Explicit widget action. Quick reads only the launcher's source bounds.
use crate::widget_presence::Presence;
use crate::{
    java::{self, Java},
    setup,
};
use jni::{
    JNIEnv,
    errors::Result,
    objects::{JObject, JValue},
};
use serde_json::Value;
use std::{
    sync::{LazyLock, Mutex},
    thread,
};

static PRESENCE: LazyLock<Mutex<Presence>> = LazyLock::new(Mutex::default);

pub fn panel(env: &mut JNIEnv, ctx: &JObject, open: bool) -> Result<()> {
    let mut state = PRESENCE.lock().unwrap();
    if open {
        state.open()
    } else {
        state.close()
    }
    update(env, ctx, state.away())
}

pub fn handoff() -> u64 {
    let id = rand::random::<u64>().max(1);
    PRESENCE.lock().unwrap().handoff(id);
    id
}

pub fn returned(env: &mut JNIEnv, ctx: &JObject, id: u64) -> Result<()> {
    let mut state = PRESENCE.lock().unwrap();
    state.returned(id);
    if !state.away() {
        update(env, ctx, false)?
    }
    Ok(())
}

fn manager<'a>(env: &mut JNIEnv<'a>, ctx: &JObject) -> Result<(JObject<'a>, JObject<'a>)> {
    let mgr = env
        .call_static_method(
            "android/appwidget/AppWidgetManager",
            "getInstance",
            "(Landroid/content/Context;)Landroid/appwidget/AppWidgetManager;",
            &[ctx.into()],
        )?
        .l()?;
    let name = env.text("dev.dashhands.Widget")?;
    let provider = env.new_object(
        "android/content/ComponentName",
        "(Landroid/content/Context;Ljava/lang/String;)V",
        &[ctx.into(), (&name).into()],
    )?;
    Ok((mgr, provider))
}

pub fn toast(env: &mut JNIEnv, ctx: &JObject, message: &str) -> Result<()> {
    let text = env.text(message)?;
    let toast = env
        .call_static_method(
            "android/widget/Toast",
            "makeText",
            "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;",
            &[ctx.into(), (&text).into(), 0.into()],
        )?
        .l()?;
    env.run(&toast, "show", "()V", &[])
}

pub fn pin(env: &mut JNIEnv, ctx: &JObject) -> Result<()> {
    let (mgr, provider) = manager(env, ctx)?;
    let ok = env
        .call_method(
            &mgr,
            "requestPinAppWidget",
            "(Landroid/content/ComponentName;Landroid/os/Bundle;Landroid/app/PendingIntent;)Z",
            &[
                (&provider).into(),
                (&JObject::null()).into(),
                (&JObject::null()).into(),
            ],
        )?
        .z()?;
    if !ok {
        toast(env, ctx, "홈 화면을 길게 눌러 위젯에서 Hands를 추가하세요.")?
    }
    Ok(())
}

fn update(env: &mut JNIEnv, ctx: &JObject, away: bool) -> Result<()> {
    let (mgr, provider) = manager(env, ctx)?;
    let pkg = env.text("dev.dashhands")?;
    let res = env.call(
        ctx,
        "getResources",
        "()Landroid/content/res/Resources;",
        &[],
    )?;
    let id = |env: &mut JNIEnv, name: &str, kind: &str| -> Result<i32> {
        let name = env.text(name)?;
        let kind = env.text(kind)?;
        env.int(
            &res,
            "getIdentifier",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
            &[(&name).into(), (&kind).into(), (&pkg).into()],
        )
    };
    let layout = id(env, "hands_widget", "layout")?;
    let views = env.new_object(
        "android/widget/RemoteViews",
        "(Ljava/lang/String;I)V",
        &[(&pkg).into(), layout.into()],
    )?;
    let view = id(env, "widget_open", "id")?;
    let pet = id(env, "widget_pet", "id")?;
    env.run(
        &views,
        "setViewVisibility",
        "(II)V",
        &[pet.into(), JValue::Int(if away { 4 } else { 0 })],
    )?;
    let target = env.text("dev.dashhands.Quick")?;
    let intent = env.new_object("android/content/Intent", "()V", &[])?;
    env.run(
        &intent,
        "setPackage",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &[(&pkg).into()],
    )?;
    env.run(
        &intent,
        "setClassName",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
        &[(&pkg).into(), (&target).into()],
    )?;
    env.run(
        &intent,
        "addFlags",
        "(I)Landroid/content/Intent;",
        &[JValue::Int(0x10008000)],
    )?;
    let pi = env
        .call_static_method(
            "android/app/PendingIntent",
            "getActivity",
            "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;",
            &[
                ctx.into(),
                0.into(),
                (&intent).into(),
                // UPDATE_CURRENT | MUTABLE lets RemoteViews supply the tapped bounds.
                // The package and private activity are fixed above.
                JValue::Int(0x0a000000),
            ],
        )?
        .l()?;
    env.run(
        &views,
        "setOnClickPendingIntent",
        "(ILandroid/app/PendingIntent;)V",
        &[view.into(), (&pi).into()],
    )?;
    env.run(
        &mgr,
        "updateAppWidget",
        "(Landroid/content/ComponentName;Landroid/widget/RemoteViews;)V",
        &[(&provider).into(), (&views).into()],
    )
}

pub fn send(env: &mut JNIEnv, ctx: &JObject, request: Value) -> Result<()> {
    setup::recall(env, ctx)?;
    let context = setup::global(env, ctx)?;
    thread::spawn(move || {
        let reply = setup::ask(request);
        let error = match &reply {
            None => Some("Hands 앱에서 권한 프로세스를 연결하세요."),
            Some(v) => v["rejected"].as_str(),
        };
        if let Some(msg) = error {
            java::attached("widget feedback", |env| {
                env.call_static_method("android/os/Looper", "prepare", "()V", &[])?;
                toast(env, context.as_obj(), msg)
            });
        }
    });
    Ok(())
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Widget_onReceive(
    mut env: JNIEnv,
    _this: JObject,
    ctx: JObject,
    intent: JObject,
) {
    java::check(&mut env, "widget", |env| {
        let a = env.call(&intent, "getAction", "()Ljava/lang/String;", &[])?;
        match env.string(a)?.as_deref() {
            Some(
                "android.appwidget.action.APPWIDGET_UPDATE"
                | "android.appwidget.action.APPWIDGET_OPTIONS_CHANGED",
            ) => update(env, &ctx, PRESENCE.lock().unwrap().away()),
            _ => Ok(()),
        }
    });
}
