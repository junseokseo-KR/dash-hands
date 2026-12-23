//! Pocket voice / keyboard surface. Final speech runs directly. Typed drafts require Send.
use super::*;
use crate::widget;
use std::sync::Arc;
#[path = "pocket_drag.rs"]
mod drag;
const HINT: i32 = 211;
const HINT_VOICE: i32 = 212;
const HINT_TYPE: i32 = 213;
const HEAD: i32 = 214;

const PILL: i32 = 210;
const CLOSE: i32 = 201;
const KEYS: i32 = 202;
const MIC: i32 = 203;
const SEND: i32 = 204;
const WAVE: i32 = 205;
const NOTE: i32 = 206;
const STOP: i32 = 207;
const BARS: i32 = 15;
const NOTICE: &str = "조작 대상 확인 중…";
const MIC_PREPARING: &str = "마이크 준비 중…";

#[derive(Default)]
struct Capture {
    cancelled: AtomicBool,
    reply: Mutex<Value>,
    caption: Mutex<Option<String>>,
}
struct Pocket {
    target: Target,
    connected: Arc<AtomicI32>,
    bridge: Option<Arc<Mutex<Option<Value>>>>,
    bridge_test: bool,
    voice_submission: bool,
    submitted_at: Option<std::time::Instant>,
    drag: drag::Drag,
    context_id: i32,
    activity: GlobalRef,
    capture: Option<Arc<Capture>>,
    origin: Option<[i32; 2]>,
    tick: u32,
    jump: Option<Jump>,
    idle: Option<GlobalRef>,
    leaving: bool,
    waiting: bool,
    show_ime: bool,
}
static CURRENT: Mutex<Option<Pocket>> = Mutex::new(None);

impl Pocket {
    fn destination(&self, env: &mut JNIEnv, this: &JObject) -> Result<()> {
        let note = get(env, this, NOTE)?;
        let state = self.connected.load(Relaxed);
        let label = match state {
            -1 if self.target != Target::Phone => "연결 확인 중",
            -2 if self.target != Target::Phone => "연결 확인 실패",
            _ => self.target.label(state == 1),
        };
        write(
            env,
            &note,
            &format!("{label} ⇄  ·  명령과 화면을 AI에 전송"),
        )?;
        env.run(&note, "setClickable", "(Z)V", &[JValue::Bool(1)])
    }
    fn dismiss(&mut self) {
        self.cancel();
        let id = std::mem::take(&mut self.context_id);
        if id > 0 {
            thread::spawn(move || {
                setup::ask(json!({"do":"dismiss_context","contextId":id}));
            });
        }
    }
    fn cancel(&mut self) {
        if let Some(c) = self.capture.take() {
            c.cancelled.store(true, Relaxed)
        }
    }
    fn listen(&mut self) {
        self.cancel();
        let c = Arc::new(Capture::default());
        self.capture = Some(c.clone());
        // Render-only Follow test, restricted to the shell. Exercise the same
        // final-result path with no open microphone or AI session.
        if self.bridge_test {
            *c.reply.lock().unwrap() = json!({"phase":"done","text":"음성 전환 테스트"});
            return;
        }
        let context_id = self.context_id;
        thread::spawn(move || {
            let id = format!(
                "{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            );
            let mut op = "dictate";
            let mut link = setup::dictation_link();
            while !c.cancelled.load(Relaxed) {
                let query = json!({"do":op,"id":id,"contextId":context_id,"reuse":link.is_some()});
                let reply = match &mut link {
                    Some(socket) => socket.request(&query).ok(),
                    None => setup::ask(query),
                };
                // Older helpers close after one response. Only a read-only
                // poll is safe to retry. Never replay a start or a command.
                let mut v = reply.or_else(|| {
                    link = None;
                    (op == "dictation").then(|| setup::ask(json!({"do":op,"id":id}))).flatten()
                }).unwrap_or_else(||json!({"phase":"error","error":"Hands 앱에서 권한 프로세스를 연결해 주세요."}));
                if v["phase"] == "error"
                    && setup::ask(json!({"do":"status"})).is_some_and(|s| s["busy"] == true)
                {
                    v = json!({"phase":"busy"});
                }
                let active = matches!(v["phase"].as_str(), Some("preparing" | "listening"));
                let preparing = v["phase"] == "preparing";
                *c.reply.lock().unwrap() = v;
                if !active {
                    link = None;
                    break;
                }
                op = "dictation";
                thread::sleep(Duration::from_millis(if preparing { 30 } else { 75 }));
            }
            let cancel = json!({"do":"cancel_dictation","id":id});
            if link
                .as_mut()
                .and_then(|socket| socket.request(&cancel).ok())
                .is_none()
            {
                setup::ask(cancel);
            }
        });
    }
}
fn get<'a>(env: &mut JNIEnv<'a>, this: &JObject, id: i32) -> Result<JObject<'a>> {
    env.call(this, "findViewById", "(I)Landroid/view/View;", &[id.into()])
}
fn show(env: &mut JNIEnv, this: &JObject, id: i32, on: bool) -> Result<()> {
    let v = get(env, this, id)?;
    env.run(
        &v,
        "setVisibility",
        "(I)V",
        &[JValue::Int(if on { 0 } else { 8 })],
    )
}
fn mode(env: &mut JNIEnv, this: &JObject, typing: bool, note: &str) -> Result<()> {
    for id in [MIC, TRY_FIELD, SEND] {
        show(env, this, id, typing)?
    }
    for id in [CLOSE, WAVE, KEYS] {
        show(env, this, id, !typing)?
    }
    let msg = get(env, this, NOTE)?;
    env.run(&msg, "setClickable", "(Z)V", &[JValue::Bool(typing as u8)])?;
    show(env, this, NOTE, !note.is_empty())?;
    write(env, &msg, note)?;
    let field = get(env, this, TRY_FIELD)?;
    let service = env.text("input_method")?;
    let ime = env.call(
        this,
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &[(&service).into()],
    )?;
    if typing {
        env.run(&field, "requestFocus", "()Z", &[])?;
        let len = env.int(&field, "length", "()I", &[])?;
        env.run(&field, "setSelection", "(I)V", &[len.into()])?;
        env.run(
            &ime,
            "showSoftInput",
            "(Landroid/view/View;I)Z",
            &[(&field).into(), 0.into()],
        )
    } else {
        let token = env.call(&field, "getWindowToken", "()Landroid/os/IBinder;", &[])?;
        env.run(
            &ime,
            "hideSoftInputFromWindow",
            "(Landroid/os/IBinder;I)Z",
            &[(&token).into(), 0.into()],
        )
    }
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Quick_onCreate(
    mut env: JNIEnv,
    this: JObject,
    saved: JObject,
) {
    java::check(&mut env, "quick text", |env| {
        parent(
            env,
            &this,
            "onCreate",
            "(Landroid/os/Bundle;)V",
            &[(&saved).into()],
        )?;
        let dp = density(env, &this)?;
        let outer = stack(env, &this, true)?;
        let res = env.call(
            &this,
            "getResources",
            "()Landroid/content/res/Resources;",
            &[],
        )?;
        let metrics = env.call(
            &res,
            "getDisplayMetrics",
            "()Landroid/util/DisplayMetrics;",
            &[],
        )?;
        let width =
            (274. * dp).min(env.get_field(&metrics, "widthPixels", "I")?.i()? as f32 - 16. * dp);
        env.run(&outer, "setGravity", "(I)V", &[49.into()])?;
        let follow = env.is_instance_of(&this, "dev/dashhands/Follow")?;
        let logo = env.new_object(
            "android/widget/ImageView",
            "(Landroid/content/Context;)V",
            &[(&this).into()],
        )?;
        let (name, kind, pkg) = (
            env.text(if follow { "pocket_shy" } else { "pocket_jump" })?,
            env.text("drawable")?,
            env.text("dev.dashhands")?,
        );
        let icon = env.int(
            &res,
            "getIdentifier",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
            &[(&name).into(), (&kind).into(), (&pkg).into()],
        )?;
        let idle = if follow {
            None
        } else {
            let key = env.text("pocket_pet")?;
            let id = env.int(
                &res,
                "getIdentifier",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                &[(&key).into(), (&kind).into(), (&pkg).into()],
            )?;
            let drawable = env.call(
                &this,
                "getDrawable",
                "(I)Landroid/graphics/drawable/Drawable;",
                &[id.into()],
            )?;
            Some(env.new_global_ref(&drawable)?)
        };
        env.run(&logo, "setImageResource", "(I)V", &[icon.into()])?;
        env.run(&logo, "setId", "(I)V", &[READY.into()])?;
        env.run(&logo, "setAlpha", "(F)V", &[0f32.into()])?;

        setup::recall(env, &this)?;
        let head = stack(env, &this, false)?;
        env.run(&head, "setId", "(I)V", &[HEAD.into()])?;
        env.run(&head, "setGravity", "(I)V", &[17.into()])?;
        if follow {
            let hint = stack(env, &this, false)?;
            env.run(&hint, "setId", "(I)V", &[HINT.into()])?;
            round(env, &hint, 0xfa1c1929u32 as i32, 24. * dp)?;
            let ask = button(env, &this, HINT_VOICE, "더 할까요?", false, dp)?;
            style(env, &ask, 12., WHITE, true)?;
            pad(env, &ask, 3. * dp, 0.)?;
            let mic = env.text("pocket_mic")?;
            let mic = env.int(
                &res,
                "getIdentifier",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                &[(&mic).into(), (&kind).into(), (&pkg).into()],
            )?;
            env.run(
                &ask,
                "setCompoundDrawablesWithIntrinsicBounds",
                "(IIII)V",
                &[mic.into(), 0.into(), 0.into(), 0.into()],
            )?;
            env.run(&ask, "setBackgroundColor", "(I)V", &[0.into()])?;
            let desc = env.text("뭘 더 할까요? 음성 입력")?;
            env.run(
                &ask,
                "setContentDescription",
                "(Ljava/lang/CharSequence;)V",
                &[(&desc).into()],
            )?;
            add(env, &hint, &ask, (86. * dp, 40. * dp), 0., 0., 0.)?;
            let key = env.text("pocket_keys")?;
            let icon = env.int(
                &res,
                "getIdentifier",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                &[(&key).into(), (&kind).into(), (&pkg).into()],
            )?;
            let keys = env.new_object(
                "android/widget/ImageButton",
                "(Landroid/content/Context;)V",
                &[(&this).into()],
            )?;
            env.run(&keys, "setImageResource", "(I)V", &[icon.into()])?;
            env.run(&keys, "setId", "(I)V", &[HINT_TYPE.into()])?;
            let desc = env.text("키보드 입력")?;
            env.run(
                &keys,
                "setContentDescription",
                "(Ljava/lang/CharSequence;)V",
                &[(&desc).into()],
            )?;
            env.run(
                &keys,
                "setOnClickListener",
                "(Landroid/view/View$OnClickListener;)V",
                &[(&this).into()],
            )?;
            round(env, &keys, LILAC, 22. * dp)?;
            add(env, &hint, &keys, (36. * dp, 36. * dp), 2. * dp, 0., 0.)?;
            pad(env, &hint, 2. * dp, 2. * dp)?;
            add(env, &head, &hint, (0., 0.), 0., 0., 0.)?;
        }
        let size = if follow { 74. } else { 96. } * dp;
        add(
            env,
            &head,
            &logo,
            (size, size),
            0.,
            if follow { -10. * dp } else { 0. },
            0.,
        )?;
        add(
            env,
            &outer,
            &head,
            (0., 0.),
            if follow { 0. } else { 36. * dp },
            0.,
            0.,
        )?;
        let page = stack(env, &this, false)?;
        env.run(&page, "setId", "(I)V", &[PILL.into()])?;
        if !follow {
            env.run(&page, "setAlpha", "(F)V", &[0f32.into()])?
        }
        round(env, &page, 0xfa1c1929u32 as i32, 34. * dp)?;
        let middle = (width - 96. * dp).max(1.);
        env.run(&page, "setGravity", "(I)V", &[17.into()])?;
        let icon_button =
            |env: &mut JNIEnv, id: i32, key: &str, title: &str, accent: bool| -> Result<()> {
                let b = env.new_object(
                    "android/widget/ImageButton",
                    "(Landroid/content/Context;)V",
                    &[(&this).into()],
                )?;
                let key = env.text(key)?;
                let icon = env.int(
                    &res,
                    "getIdentifier",
                    "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                    &[(&key).into(), (&kind).into(), (&pkg).into()],
                )?;
                let title = env.text(title)?;
                env.run(
                    &b,
                    "setContentDescription",
                    "(Ljava/lang/CharSequence;)V",
                    &[(&title).into()],
                )?;
                env.run(&b, "setImageResource", "(I)V", &[icon.into()])?;
                let fit = env
                    .get_static_field(
                        "android/widget/ImageView$ScaleType",
                        "FIT_CENTER",
                        "Landroid/widget/ImageView$ScaleType;",
                    )?
                    .l()?;
                env.run(
                    &b,
                    "setScaleType",
                    "(Landroid/widget/ImageView$ScaleType;)V",
                    &[(&fit).into()],
                )?;
                env.run(&b, "setId", "(I)V", &[id.into()])?;
                env.run(
                    &b,
                    "setOnClickListener",
                    "(Landroid/view/View$OnClickListener;)V",
                    &[(&this).into()],
                )?;
                round(env, &b, if accent { LILAC } else { 0x1affffff }, 24. * dp)?;
                // Inset the visible disc without shrinking the 48 dp touch target.
                let disc = env.call(
                    &b,
                    "getBackground",
                    "()Landroid/graphics/drawable/Drawable;",
                    &[],
                )?;
                let inset = env.new_object(
                    "android/graphics/drawable/InsetDrawable",
                    "(Landroid/graphics/drawable/Drawable;I)V",
                    &[(&disc).into(), ((7. * dp) as i32).into()],
                )?;
                env.run(
                    &b,
                    "setBackground",
                    "(Landroid/graphics/drawable/Drawable;)V",
                    &[(&inset).into()],
                )?;
                pad(env, &b, 15. * dp, 15. * dp)?;
                add(env, &page, &b, (48. * dp, 48. * dp), 0., 0., 0.)
            };
        icon_button(env, CLOSE, "pocket_close", "닫기", false)?;
        icon_button(env, MIC, "pocket_mic", "음성 입력", false)?;
        let wave = stack(env, &this, false)?;
        env.run(&wave, "setGravity", "(I)V", &[17.into()])?;
        env.run(&wave, "setId", "(I)V", &[WAVE.into()])?;
        for i in 0..BARS {
            let bar = stack(env, &this, false)?;
            round(env, &bar, LILAC, 2. * dp)?;
            env.run(&bar, "setScaleY", "(F)V", &[0.1f32.into()])?;
            add(
                env,
                &wave,
                &bar,
                (2.5 * dp, 23. * dp),
                0.,
                if i == 0 { 0. } else { 3.5 * dp },
                0.,
            )?;
        }
        add(
            env,
            &page,
            &wave,
            (middle.min(108. * dp), 48. * dp),
            0.,
            0.,
            0.,
        )?;
        let field = env.new_object(
            "android/widget/EditText",
            "(Landroid/content/Context;)V",
            &[(&this).into()],
        )?;
        env.run(&field, "setId", "(I)V", &[TRY_FIELD.into()])?;
        env.run(&field, "setSingleLine", "(Z)V", &[JValue::Bool(1)])?;
        let hint = env.text("명령 입력")?;
        env.run(
            &field,
            "setHint",
            "(Ljava/lang/CharSequence;)V",
            &[(&hint).into()],
        )?;
        env.run(&field, "setHintTextColor", "(I)V", &[FAINT.into()])?;
        style(env, &field, 15., WHITE, false)?;

        env.run(&field, "setBackgroundColor", "(I)V", &[0.into()])?;
        pad(env, &field, 12. * dp, 0.)?;
        add(env, &page, &field, (middle, 48. * dp), 0., 0., 0.)?;
        icon_button(env, KEYS, "pocket_keys", "키보드 입력", true)?;
        icon_button(env, SEND, "pocket_send", "실행", true)?;
        env.run(
            &logo,
            "setOnClickListener",
            "(Landroid/view/View$OnClickListener;)V",
            &[(&this).into()],
        )?;
        let close = env.text("핸즈 돌려보내기")?;
        drag::attach(env, &this, &logo)?;
        env.run(
            &logo,
            "setContentDescription",
            "(Ljava/lang/CharSequence;)V",
            &[(&close).into()],
        )?;
        add(env, &outer, &page, (0., 0.), -18. * dp, 0., 0.)?;
        let note = label(env, &this, NOTE, MIC_PREPARING, 13., LIGHT, false)?;
        env.run(
            &note,
            "setOnClickListener",
            "(Landroid/view/View$OnClickListener;)V",
            &[(&this).into()],
        )?;
        env.run(&note, "setClickable", "(Z)V", &[JValue::Bool(0)])?;
        env.run(&note, "setGravity", "(I)V", &[17.into()])?;
        round(env, &note, 0xe61c1929u32 as i32, 15. * dp)?;
        pad(env, &note, 10. * dp, 5. * dp)?;
        env.run(&note, "setMaxLines", "(I)V", &[2.into()])?;
        env.run(&note, "setMaxWidth", "(I)V", &[(width as i32).into()])?;
        add(env, &outer, &note, (0., 0.), 6. * dp, 0., 0.)?;
        if !follow {
            env.run(&note, "setAlpha", "(F)V", &[0f32.into()])?
        }
        let stop = button(env, &this, STOP, "실행 중단", false, dp)?;
        add(env, &outer, &stop, (width, 48. * dp), 10. * dp, 0., 0.)?;
        env.run(
            &this,
            "setContentView",
            "(Landroid/view/View;)V",
            &[(&outer).into()],
        )?;
        let window = env.call(&this, "getWindow", "()Landroid/view/Window;", &[])?;
        // Keep focus for the keyboard, but allow touches outside the panel.
        env.run(&window, "clearFlags", "(I)V", &[2.into()])?;
        env.run(&window, "addFlags", "(I)V", &[32.into()])?;
        env.run(&window, "setGravity", "(I)V", &[49.into()])?;
        window_size(env, &this, !follow)?;

        show(env, &this, NOTE, !follow)?;
        for id in [MIC, TRY_FIELD, SEND, STOP] {
            show(env, &this, id, false)?
        }
        let connected = Arc::new(AtomicI32::new(-1));
        let probe = connected.clone();
        thread::spawn(move || {
            let status = setup::ask(json!({"do":"display"}));
            probe.store(
                status.map_or(-2, |v| i32::from(v["size"].is_array())),
                Relaxed,
            );
        });
        let mut p = Pocket {
            target: if follow {
                Target::Phone
            } else {
                Target::from(&setup::settings(env, &this))
            },
            connected,
            bridge: None,
            bridge_test: false,
            voice_submission: false,
            submitted_at: None,
            drag: drag::Drag::default(),
            context_id: 0,
            activity: env.new_global_ref(&this)?,
            capture: None,
            origin: None,
            tick: 0,
            jump: None,
            idle,
            leaving: false,
            waiting: follow,
            show_ime: false,
        };
        if follow {
            let intent = env.call(&this, "getIntent", "()Landroid/content/Intent;", &[])?;
            let coord = |env: &mut JNIEnv, key: &str| -> Result<i32> {
                let key = env.text(key)?;
                env.int(
                    &intent,
                    "getIntExtra",
                    "(Ljava/lang/String;I)I",
                    &[(&key).into(), JValue::Int(-1)],
                )
            };
            let (x, y) = (coord(env, "widgetX")?, coord(env, "widgetY")?);
            p.context_id = coord(env, "contextId")?.max(0);
            // Only the DUMP-protected Follow entry point accepts a local render test.
            p.bridge_test = coord(env, "bridgeTest")? == 1;
            if p.bridge_test {
                let marker = env.text("로컬 전환 테스트")?;
                let send = get(env, &this, SEND)?;
                env.run(
                    &send,
                    "setContentDescription",
                    "(Ljava/lang/CharSequence;)V",
                    &[(&marker).into()],
                )?;
                write(env, &field, "전환 테스트")?;
            }
            if x >= 0 && y >= 0 {
                p.origin = Some([x, y])
            }
            show(env, &this, PILL, false)?;
            drag::place(env, &this, &mut p.drag, 190., true)?;
        } else {
            p.listen();
        }
        let mut current = CURRENT.lock().unwrap();
        if let Some(mut old) = current.replace(p) {
            old.dismiss()
        }
        drop(current);
        widget::panel(env, &this, true)?;
        env.run(&logo, "post", "(Ljava/lang/Runnable;)Z", &[(&this).into()])
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Quick_onPause(mut env: JNIEnv, this: JObject) {
    java::check(&mut env, "quick pause", |env| {
        parent(env, &this, "onPause", "()V", &[])?;
        let mut current = CURRENT.lock().unwrap();
        if let Some(p) = current.as_mut()
            && env.is_same_object(p.activity.as_obj(), &this)?
        {
            p.dismiss();
            *current = None;
        }
        drop(current);
        env.run(&this, "finish", "()V", &[])
    });
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Quick_onStop(mut env: JNIEnv, this: JObject) {
    java::check(&mut env, "pocket stop", |env| {
        parent(env, &this, "onStop", "()V", &[])?;
        widget::panel(env, &this, false)
    });
}

fn submit_command(
    env: &mut JNIEnv,
    this: &JObject,
    logo: &JObject,
    p: &mut Pocket,
    input: &str,
    voice: bool,
) -> Result<()> {
    let connected = p.connected.load(Relaxed);
    if connected < 0 && p.target != Target::Phone {
        return widget::toast(
            env,
            this,
            "연결을 확인하거나 아래 문구를 눌러 폰을 선택해 주세요.",
        );
    }
    let car = p.target.car(connected == 1);
    let field = get(env, this, TRY_FIELD)?;

    if input.trim().is_empty() {
        return widget::toast(env, this, "명령을 입력해 주세요.");
    }
    // Keep the visible pose separate from the widget's return address.
    let pos = env.new_int_array(2)?;
    env.run(logo, "getLocationOnScreen", "([I)V", &[(&pos).into()])?;
    let mut center = [0; 2];
    env.get_int_array_region(&pos, 0, &mut center)?;
    center[0] += env.int(logo, "getWidth", "()I", &[])? / 2;
    center[1] += env.int(logo, "getHeight", "()I", &[])? / 2;
    let diameter = env.int(logo, "getHeight", "()I", &[])?;
    let sprite = env.call(
        logo,
        "getDrawable",
        "()Landroid/graphics/drawable/Drawable;",
        &[],
    )?;
    let current_frame = env.call(
        &sprite,
        "getCurrent",
        "()Landroid/graphics/drawable/Drawable;",
        &[],
    )?;
    let mut frame = 0;
    for i in 0..env.int(&sprite, "getNumberOfFrames", "()I", &[])? {
        let pic = env.call(
            &sprite,
            "getFrame",
            "(I)Landroid/graphics/drawable/Drawable;",
            &[i.into()],
        )?;
        if env.is_same_object(&pic, &current_frame)? {
            frame = i;
            break;
        }
    }
    // Android uptimeMillis and CLOCK_MONOTONIC share the same origin.
    let epoch = env
        .call_static_method("android/os/SystemClock", "uptimeMillis", "()J", &[])?
        .j()?
        - i64::from(frame) * 98;
    let context = setup::global(env, this)?;
    let mut request = json!({"do":"routed","control_target":p.target as i32,"car":car,"task":input,"origin":p.origin,"handoff":center,"diameter":diameter,"poseEpoch":epoch,"bridge":!car,"bridgeTest":p.bridge_test,"followup":true,"contextId":p.context_id});
    // Keep the animated view at its exact screen position until the
    // replacement layer has posted its first visible buffer.
    let reply = Arc::new(Mutex::new(None));
    p.bridge = Some(reply.clone());
    p.voice_submission = voice;
    p.submitted_at = Some(std::time::Instant::now());
    env.run(logo, "setEnabled", "(Z)V", &[JValue::Bool(0)])?;
    if !voice {
        let svc = env.text("input_method")?;
        let ime = env.call(
            this,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[(&svc).into()],
        )?;
        let token = env.call(&field, "getWindowToken", "()Landroid/os/IBinder;", &[])?;
        env.run(
            &ime,
            "hideSoftInputFromWindow",
            "(Landroid/os/IBinder;I)Z",
            &[(&token).into(), 0.into()],
        )?;
    }
    for id in [PILL, NOTE] {
        let control = get(env, this, id)?;
        env.run(&control, "setVisibility", "(I)V", &[4.into()])?;
    }
    let id = widget::handoff();
    request["widgetId"] = json!(id);
    thread::spawn(move || {
        let result =
            setup::ask(request).unwrap_or_else(|| json!({"rejected":"핸즈 연결을 확인해 주세요."}));
        let accepted = result["bridgeReady"] == true;
        *reply.lock().unwrap() = Some(result);
        if !accepted {
            java::attached("widget rejected", |env| {
                widget::returned(env, context.as_obj(), id)
            });
        }
    });
    return env.run(
        logo,
        "postOnAnimation",
        "(Ljava/lang/Runnable;)V",
        &[(this).into()],
    );
}

fn retry_voice(env: &mut JNIEnv, this: &JObject, message: &str) -> Result<()> {
    mode(env, this, false, "")?;
    show(env, this, CLOSE, false)?;
    show(env, this, MIC, true)?;
    show(env, this, NOTE, true)?;
    let note = get(env, this, NOTE)?;
    write(env, &note, message)
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Quick_onClick(mut env: JNIEnv, this: JObject, view: JObject) {
    java::check(&mut env, "quick click", |env| {
        let mut current = CURRENT.lock().unwrap();
        let Some(p) = current.as_mut() else {
            return Ok(());
        };
        if !env.is_same_object(p.activity.as_obj(), &this)? || p.leaving || p.bridge.is_some() {
            return Ok(());
        }
        let mut id = env.int(&view, "getId", "()I", &[])?;
        if id == NOTE {
            if !p.bridge_test {
                p.target = p.target.next();
            }
            return p.destination(env, &this);
        }
        p.cancel();
        let logo = get(env, &this, READY)?;
        if p.idle.is_some() {
            settle(env, &this, &logo, p)?;
            p.tick = 1;
        }
        if matches!(id, HINT_TYPE | HINT_VOICE) {
            show(env, &this, HINT, false)?;
            show(env, &this, PILL, true)?;
            let dp = density(env, &this)?;
            let head = get(env, &this, HEAD)?;
            pad(env, &head, 0., 0.)?;
            for (v, top) in [(&logo, false), (&head, true)] {
                let params = env.call(
                    v,
                    "getLayoutParams",
                    "()Landroid/view/ViewGroup$LayoutParams;",
                    &[],
                )?;
                if top {
                    env.set_field(&params, "topMargin", "I", ((36. * dp) as i32).into())?
                } else {
                    env.set_field(&params, "leftMargin", "I", 0.into())?;
                    for prop in ["height", "width"] {
                        env.set_field(&params, prop, "I", ((96. * dp) as i32).into())?
                    }
                }
                env.run(
                    v,
                    "setLayoutParams",
                    "(Landroid/view/ViewGroup$LayoutParams;)V",
                    &[(&params).into()],
                )?;
            }
            let res = env.call(
                &this,
                "getResources",
                "()Landroid/content/res/Resources;",
                &[],
            )?;
            let (name, kind, pkg) = (
                env.text("pocket_pet")?,
                env.text("drawable")?,
                env.text("dev.dashhands")?,
            );
            let icon = env.int(
                &res,
                "getIdentifier",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I",
                &[(&name).into(), (&kind).into(), (&pkg).into()],
            )?;
            env.run(&logo, "setImageResource", "(I)V", &[icon.into()])?;
            let sprite = env.call(
                &logo,
                "getDrawable",
                "()Landroid/graphics/drawable/Drawable;",
                &[],
            )?;
            env.run(&sprite, "start", "()V", &[])?;
            id = if id == HINT_TYPE { KEYS } else { MIC };
        }
        p.waiting = false;
        p.show_ime = false;
        env.run(
            &logo,
            "removeCallbacks",
            "(Ljava/lang/Runnable;)Z",
            &[(&this).into()],
        )?;
        match id {
            KEYS => {
                mode(env, &this, true, NOTICE)?;
                p.destination(env, &this)?;
                drag::place(env, &this, &mut p.drag, 274., false)?;
                p.show_ime = true;
                return env.run(
                    &logo,
                    "postDelayed",
                    "(Ljava/lang/Runnable;J)Z",
                    &[(&this).into(), JValue::Long(110)],
                );
            }
            MIC => {
                mode(env, &this, false, MIC_PREPARING)?;
                drag::place(env, &this, &mut p.drag, 204., false)?;
                p.listen();
                let logo = get(env, &this, READY)?;
                env.run(
                    &logo,
                    "removeCallbacks",
                    "(Ljava/lang/Runnable;)Z",
                    &[(&this).into()],
                )?;
                return env.run(&logo, "post", "(Ljava/lang/Runnable;)Z", &[(&this).into()]);
            }
            SEND => {
                let field = get(env, &this, TRY_FIELD)?;
                let input = draft(env, &field)?;
                return submit_command(env, &this, &logo, p, &input, false);
            }
            STOP => widget::send(env, &this, json!({"do":"stop"}))?,
            CLOSE | READY => {
                let logo = get(env, &this, READY)?;
                env.run(
                    &logo,
                    "removeCallbacks",
                    "(Ljava/lang/Runnable;)Z",
                    &[(&this).into()],
                )?;
                retreat(env, &logo, p)?;
                window_size(env, &this, true)?;
                drag::reset(env, &this)?;
                p.leaving = true;
                return env.run(
                    &logo,
                    "postDelayed",
                    "(Ljava/lang/Runnable;J)Z",
                    &[(&this).into(), JValue::Long(270)],
                );
            }
            _ => return Ok(()),
        }
        p.leaving = true;
        drop(current);
        env.run(&this, "finish", "()V", &[])
    });
}

// Only the jump and return need space beyond the bounds of the controls.
fn window_size(env: &mut JNIEnv, this: &JObject, flight: bool) -> Result<()> {
    let window = env.call(this, "getWindow", "()Landroid/view/Window;", &[])?;
    let size = if flight { -1 } else { -2 };
    env.run(
        &window,
        "setLayout",
        "(II)V",
        &[JValue::Int(size), JValue::Int(size)],
    )
}

struct Jump {
    start: Instant,
    dx: f32,
    dy: f32,
    height: f32,
    scale: f32,
}

fn animate_jump(env: &mut JNIEnv, this: &JObject, logo: &JObject, p: &mut Pocket) -> Result<bool> {
    if p.jump.is_none() {
        let h = env.int(logo, "getHeight", "()I", &[])? as f32;
        if h <= 0. {
            return Ok(true);
        }
        let intent = env.call(this, "getIntent", "()Landroid/content/Intent;", &[])?;
        let rect = env.call(&intent, "getSourceBounds", "()Landroid/graphics/Rect;", &[])?;
        let (dx, dy, scale) = if rect.is_null() {
            (0., h * 156. / 181., 130. / 181.)
        } else {
            let factor = env.int(&rect, "height", "()I", &[])? as f32 / 76.;
            let x = env.int(&rect, "centerX", "()I", &[])?;
            let y = env.int(&rect, "centerY", "()I", &[])? - (12. * factor) as i32;
            p.origin = Some([x, y]);
            let pos = env.new_int_array(2)?;
            env.run(logo, "getLocationOnScreen", "([I)V", &[(&pos).into()])?;
            let mut xy = [0; 2];
            env.get_int_array_region(&pos, 0, &mut xy)?;
            (
                (x - xy[0] - env.int(logo, "getWidth", "()I", &[])? / 2) as f32,
                (y - xy[1]) as f32 - h / 2.,
                (92. * factor / h).clamp(0.25, 0.9),
            )
        };
        p.jump = Some(Jump {
            start: Instant::now(),
            dx,
            dy,
            height: h,
            scale,
        });
    }
    let j = p.jump.as_ref().unwrap();
    let ms = j.start.elapsed().as_secs_f32() * 1000.;
    if ms >= 570. {
        return Ok(false);
    }
    let a = crate::pocket_motion::entrance(ms, j.scale);
    let sprite = env.call(
        logo,
        "getDrawable",
        "()Landroid/graphics/drawable/Drawable;",
        &[],
    )?;
    env.run(&sprite, "selectDrawable", "(I)Z", &[a.frame.into()])?;
    for (prop, v) in [
        ("setAlpha", 1.),
        ("setTranslationX", j.dx * a.remaining),
        ("setTranslationY", j.dy * a.remaining - j.height * a.lift),
        ("setScaleX", a.width),
        ("setScaleY", a.height),
        ("setRotation", a.angle),
    ] {
        env.run(logo, prop, "(F)V", &[v.into()])?;
    }
    reveal(env, this, a.fade, j.height)?;
    Ok(true)
}

fn reveal(env: &mut JNIEnv, this: &JObject, fade: f32, h: f32) -> Result<()> {
    for id in [PILL, NOTE] {
        let v = get(env, this, id)?;
        env.run(&v, "setAlpha", "(F)V", &[fade.into()])?;
        env.run(
            &v,
            "setTranslationY",
            "(F)V",
            &[((1. - fade) * h * 15. / 181.).into()],
        )?;
    }
    Ok(())
}

fn settle(env: &mut JNIEnv, this: &JObject, logo: &JObject, p: &mut Pocket) -> Result<()> {
    p.jump = None;
    if let Some(idle) = p.idle.take() {
        env.run(
            logo,
            "setImageDrawable",
            "(Landroid/graphics/drawable/Drawable;)V",
            &[idle.as_obj().into()],
        )?;
        env.run(idle.as_obj(), "start", "()V", &[])?;
    }
    for (prop, v) in [
        ("setAlpha", 1f32),
        ("setTranslationX", 0.),
        ("setTranslationY", 0.),
        ("setScaleX", 1.),
        ("setScaleY", 1.),
        ("setRotation", 0.),
    ] {
        env.run(logo, prop, "(F)V", &[v.into()])?;
    }
    reveal(env, this, 1., 0.)?;
    window_size(env, this, false)
}

fn retreat(env: &mut JNIEnv, logo: &JObject, p: &Pocket) -> Result<()> {
    let dp = density(env, p.activity.as_obj())?;
    // Expanding the window re-centres its children. Preserve the actual
    // on-screen start point even after a drag, and hide the controls in place.
    let activity = p.activity.as_obj();
    let head = get(env, activity, HEAD)?;
    let pos = env.new_int_array(2)?;
    env.run(&head, "getLocationOnScreen", "([I)V", &[(&pos).into()])?;
    let mut xy = [0; 2];
    env.get_int_array_region(&pos, 0, &mut xy)?;
    let res = env.call(
        activity,
        "getResources",
        "()Landroid/content/res/Resources;",
        &[],
    )?;
    let metrics = env.call(
        &res,
        "getDisplayMetrics",
        "()Landroid/util/DisplayMetrics;",
        &[],
    )?;
    let width = env.get_field(&metrics, "widthPixels", "I")?.i()?;
    let shift_x = (xy[0] - (width - env.int(&head, "getWidth", "()I", &[])?) / 2) as f32;
    let shift_y = (xy[1] - env.int(&head, "getTop", "()I", &[])?) as f32;
    for id in [PILL, NOTE, STOP, HINT] {
        let control = get(env, activity, id)?;
        if !control.is_null() {
            env.run(&control, "setAlpha", "(F)V", &[0f32.into()])?
        }
    }
    let (dx, dy) = if p.origin.is_none() {
        (0., 154. * dp)
    } else {
        let [x, y] = p.origin.unwrap();
        let pos = env.new_int_array(2)?;
        env.run(logo, "getLocationOnScreen", "([I)V", &[(&pos).into()])?;
        let mut xy = [0; 2];
        env.get_int_array_region(&pos, 0, &mut xy)?;
        (
            (x - xy[0] - env.int(logo, "getWidth", "()I", &[])? / 2) as f32,
            (y - xy[1] - env.int(logo, "getHeight", "()I", &[])? / 2) as f32,
        )
    };
    env.run(logo, "setTranslationX", "(F)V", &[shift_x.into()])?;
    env.run(logo, "setTranslationY", "(F)V", &[shift_y.into()])?;
    let anim = env.call(
        logo,
        "animate",
        "()Landroid/view/ViewPropertyAnimator;",
        &[],
    )?;
    let bounce = env.new_object(
        "android/view/animation/OvershootInterpolator",
        "(F)V",
        &[0f32.into()],
    )?;
    env.run(
        &anim,
        "setInterpolator",
        "(Landroid/animation/TimeInterpolator;)Landroid/view/ViewPropertyAnimator;",
        &[(&bounce).into()],
    )?;
    env.run(
        &anim,
        "setDuration",
        "(J)Landroid/view/ViewPropertyAnimator;",
        &[JValue::Long(260)],
    )?;
    for (prop, small) in [
        ("translationX", dx + shift_x),
        ("translationY", dy + shift_y),
        ("scaleX", 0.5),
        ("scaleY", 0.5),
        ("alpha", 0.),
    ] {
        env.run(
            &anim,
            prop,
            "(F)Landroid/view/ViewPropertyAnimator;",
            &[small.into()],
        )?;
    }
    env.run(&anim, "start", "()V", &[])
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Quick_run(mut env: JNIEnv, this: JObject) {
    java::check(&mut env, "pocket", |env| {
        let mut current = CURRENT.lock().unwrap();
        let Some(p) = current.as_mut() else {
            return Ok(());
        };
        if !env.is_same_object(p.activity.as_obj(), &this)? {
            return Ok(());
        }
        if p.leaving {
            drop(current);
            return env.run(&this, "finish", "()V", &[]);
        }
        let logo = get(env, &this, READY)?;
        if let Some(reply) = &p.bridge {
            let result = reply.lock().unwrap().take();
            let Some(result) = result else {
                if let Some(start) = p.submitted_at {
                    let t = (start.elapsed().as_secs_f32() / 0.20).min(1.);
                    let nod = (std::f32::consts::PI * t).sin().powi(2);
                    env.run(&logo, "setScaleY", "(F)V", &[(1. - 0.12 * nod).into()])?;
                    if t >= 1. {
                        p.submitted_at = None;
                    }
                }
                return env.run(
                    &logo,
                    "postOnAnimation",
                    "(Ljava/lang/Runnable;)V",
                    &[(&this).into()],
                );
            };
            p.bridge = None;
            p.submitted_at = None;
            env.run(&logo, "setScaleY", "(F)V", &[1f32.into()])?;
            if result["bridgeReady"] == true || result["carAccepted"] == true {
                if result["bridgeReady"] == true {
                    p.context_id = 0
                }
                p.leaving = true;
                drop(current);
                env.run(&logo, "setAlpha", "(F)V", &[0f32.into()])?;
                env.run(&this, "finish", "()V", &[])?;
                return env.run(
                    &this,
                    "overridePendingTransition",
                    "(II)V",
                    &[0.into(), 0.into()],
                );
            }
            env.run(&logo, "setEnabled", "(Z)V", &[JValue::Bool(1)])?;
            show(env, &this, PILL, true)?;
            if let Some(connected) = result["connected"].as_bool() {
                p.connected.store(i32::from(connected), Relaxed)
            }
            if p.voice_submission {
                return retry_voice(
                    env,
                    &this,
                    result["rejected"].as_str().unwrap_or("다시 말씀해 주세요."),
                );
            }
            mode(env, &this, true, NOTICE)?;
            p.destination(env, &this)?;
            return widget::toast(
                env,
                &this,
                result["rejected"]
                    .as_str()
                    .unwrap_or("화면 조작을 시작하지 못했어요."),
            );
        }
        if p.show_ime {
            p.destination(env, &this)?;
            p.show_ime = p.connected.load(Relaxed) == -1;
            let field = get(env, &this, TRY_FIELD)?;
            let ctl = env.call(
                &field,
                "getWindowInsetsController",
                "()Landroid/view/WindowInsetsController;",
                &[],
            )?;
            if !ctl.is_null() {
                env.run(&ctl, "show", "(I)V", &[8.into()])?
            }
            if p.show_ime {
                return env.run(
                    &logo,
                    "postDelayed",
                    "(Ljava/lang/Runnable;J)Z",
                    &[(&this).into(), JValue::Long(120)],
                );
            }
            return Ok(());
        }
        // Keep readiness accurate even while the character is jumping in.
        if let Some(c) = &p.capture {
            let reply = c.reply.lock().unwrap();
            if reply["phase"] == "listening" {
                let text = reply["text"].as_str().unwrap_or_default();
                let mut last = c.caption.lock().unwrap();
                if last.as_deref() != Some(text) {
                    let start = text.char_indices().rev().nth(28).map_or(0, |(i, _)| i);
                    let caption = if text.is_empty() {
                        "듣고 있어요"
                    } else {
                        &text[start..]
                    };
                    let caption = caption.to_owned();
                    *last = Some(text.to_owned());
                    drop(reply);
                    let note = get(env, &this, NOTE)?;
                    write(env, &note, &caption)?;
                }
            }
        }
        if p.tick == 0 && p.idle.is_some() {
            if animate_jump(env, &this, &logo, p)? {
                return env.run(
                    &logo,
                    "postOnAnimation",
                    "(Ljava/lang/Runnable;)V",
                    &[(&this).into()],
                );
            }
            settle(env, &this, &logo, p)?;
        } else if p.tick == 0 {
            let sprite = env.call(
                &logo,
                "getDrawable",
                "()Landroid/graphics/drawable/Drawable;",
                &[],
            )?;
            env.run(&sprite, "start", "()V", &[])?;
            // This is a continuation of an existing session.
            env.run(&logo, "setAlpha", "(F)V", &[1f32.into()])?
        }
        p.tick += 1;
        if p.waiting {
            if p.tick == 1 || p.drag.touching() {
                return env.run(
                    &logo,
                    "postDelayed",
                    "(Ljava/lang/Runnable;J)Z",
                    &[(&this).into(), JValue::Long(6500)],
                );
            }
            drop(current);
            return env.run(&logo, "performClick", "()Z", &[]);
        }
        let Some(c) = &p.capture else { return Ok(()) };
        let v = c.reply.lock().unwrap().clone();
        match v["phase"].as_str() {
            Some("listening") | Some("preparing") | None => {
                let wave = get(env, &this, WAVE)?;
                let amp = v["level"].as_f64().unwrap_or(0.) as f32;
                for i in 0..BARS {
                    let bar =
                        env.call(&wave, "getChildAt", "(I)Landroid/view/View;", &[i.into()])?;
                    let envelope =
                        (1. - (i - BARS / 2).abs() as f32 / (BARS / 2 + 2) as f32).sqrt();
                    let y = 0.10
                        + 0.9
                            * amp.sqrt()
                            * envelope
                            * (0.65 + 0.35 * (i as f32 * 1.7 + p.tick as f32 * 0.55).sin());
                    env.run(&bar, "setScaleY", "(F)V", &[y.into()])?;
                }
                env.run(
                    &logo,
                    "postDelayed",
                    "(Ljava/lang/Runnable;J)Z",
                    &[(&this).into(), JValue::Long(60)],
                )
            }
            Some("busy") => {
                p.cancel();
                show(env, &this, NOTE, true)?;
                for id in [WAVE, KEYS] {
                    show(env, &this, id, false)?
                }
                show(env, &this, STOP, true)?;
                let note = get(env, &this, NOTE)?;
                write(env, &note, "핸즈가 실행 중이에요.")
            }
            _ => {
                use crate::voice_input::{Decision, final_command};
                let state = p.connected.load(Relaxed);
                let decision = final_command(&v, state, p.target == Target::Phone);
                if decision == Decision::Wait {
                    let note = get(env, &this, NOTE)?;
                    write(env, &note, NOTICE)?;
                    return env.run(
                        &logo,
                        "postDelayed",
                        "(Ljava/lang/Runnable;J)Z",
                        &[(&this).into(), JValue::Long(60)],
                    );
                }
                // Consume once, before dispatch. A keyboard switch or pause
                // removes this capture and invalidates its pending callbacks.
                p.cancel();
                if let Decision::Submit(text) = decision {
                    return submit_command(env, &this, &logo, p, text, true);
                }
                let message =
                    v["error"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(if state == -2 {
                            "연결을 확인해 주세요."
                        } else {
                            "마이크를 눌러 다시 말해 주세요."
                        });
                retry_voice(env, &this, message)
            }
        }
    });
}
