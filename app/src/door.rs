//! Where the shell process calls the app, and where Android announces that the phone has started.

use crate::{java::{self, Java}, service, setup};
use jni::{JNIEnv, objects::{JObject, JString}, sys::{jboolean, jint, jobject}};
use std::ptr::null_mut;

const SHELL: i32 = 2000;

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Door_call(mut env: JNIEnv, this: JObject, method: JString, arg: JString, _: JObject) -> jobject {
    java::check(&mut env, "door", |env| {
        // Android itself vouches for who is calling.
        if env.call_static_method("android/os/Binder", "getCallingUid", "()I", &[])?.i()? != SHELL || arg.is_null() { return Ok(null_mut()) }
        let (method, arg): (String, String) = (env.get_string(&method)?.into(), env.get_string(&arg)?.into());
        let context = env.call(&this, "getContext", "()Landroid/content/Context;", &[])?;
        let reply = match method.as_str() {
            "hello" => setup::hello(env, &context, &arg)?.map(Vec::from),
            "save" => setup::save(env, &context, &arg)?.then(|| vec![("ok", "1".to_string())]),
            "widget_return" => {
                let Ok(id) = arg.parse::<u64>() else { return Ok(null_mut()) };
                // AppWidgetManager checks the provider's own UID.
                let token=env.call_static_method("android/os/Binder","clearCallingIdentity","()J",&[])?.j()?;
                let result=crate::widget::returned(env,&context,id);
                env.call_static_method("android/os/Binder","restoreCallingIdentity","(J)V",&[token.into()])?;
                result?;
                Some(vec![("ok","1".to_string())])
            }
            _ => None,
        };
        let Some(reply) = reply else { return Ok(null_mut()) };
        let bundle = env.new_object("android/os/Bundle", "()V", &[])?;
        for (name, value) in reply {
            let (name, value) = (env.text(name)?, env.text(&value)?);
            env.run(&bundle, "putString", "(Ljava/lang/String;Ljava/lang/String;)V", &[(&name).into(), (&value).into()])?;
        }
        Ok(bundle.into_raw())
    }).unwrap_or(null_mut())
}
#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Door_onCreate(_: JNIEnv, _: JObject) -> jboolean { 1 }
#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Door_query(_: JNIEnv, _: JObject, _: JObject, _: JObject, _: JObject, _: JObject, _: JObject) -> jobject { null_mut() }
#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Door_getType(_: JNIEnv, _: JObject, _: JObject) -> jobject { null_mut() }
#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Door_insert(_: JNIEnv, _: JObject, _: JObject, _: JObject) -> jobject { null_mut() }
#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Door_delete(_: JNIEnv, _: JObject, _: JObject, _: JObject, _: JObject) -> jint { 0 }
#[unsafe(no_mangle)] extern "system" fn Java_dev_dashhands_Door_update(_: JNIEnv, _: JObject, _: JObject, _: JObject, _: JObject, _: JObject) -> jint { 0 }

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Boot_onReceive(mut env: JNIEnv, _: JObject, context: JObject, intent: JObject) {
    java::check(&mut env, "boot", |env| {
        let action = env.call(&intent, "getAction", "()Ljava/lang/String;", &[])?;
        if env.string(action)?.as_deref() == Some("android.intent.action.BOOT_COMPLETED") { service::start(env, &context, "wake")? }
        Ok(())
    });
}
