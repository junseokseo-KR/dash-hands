//! The settings screen, made of Android's own views.

use crate::{account::{self, STATE, State}, java::{self, Java}, look::{self, Look}, press, service, setup::{self, ACCESS, Access}};
use jni::{JNIEnv, errors::Result, objects::{GlobalRef, JObject, JValue}};
use serde_json::{Value, json};
use skydive::login::Login;
use crate::target::Target;
const CONTROL:i32=140;
use std::{sync::{Mutex, atomic::{AtomicBool, AtomicI32, Ordering::Relaxed}}, thread, time::{Duration, Instant}};

/// The screen that exists now, and since when it is in front.
static SCREEN: Mutex<Option<GlobalRef>> = Mutex::new(None);
static FRONT: Mutex<Option<Instant>> = Mutex::new(None);
/// What the shell process said last.
static STATUS: Mutex<Value> = Mutex::new(Value::Null);
static RECEIPT: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);
static SUBMIT_ERROR: Mutex<Option<String>> = Mutex::new(None);
/// A finger is on one of the sliders.
static SLIDING: AtomicBool = AtomicBool::new(false);
/// Seconds left to press the steering wheel button.
static LEARN: AtomicI32 = AtomicI32::new(0);

const ACCESS_TEXT: i32 = 1; const ACCESS_BUTTON: i32 = 2;
const AFTER: i32 = 40;
const READY: i32 = 80;
const TALK: i32 = 81;
const PHONE_DEMO: i32 = 82;
const TEST_MODE: i32 = 83;
const TEST_PANEL: i32 = 84;
const PIN_WIDGET: i32 = 85;
const PHONE_WAKE: i32 = 86;
#[path="quick.rs"] mod quick;
const MEDIA: i32 = 90;
const MEDIA_NOTE: i32 = 93;
const TIMING: i32 = 94;
const VIDEO: i32 = 100;
const WAKE: i32 = 110;
const WAKE_NOTE: i32 = 113;
const FOLLOW: i32 = 120;
const TEXT: i32 = 50;
const COLOR: i32 = 60;
const POINTS_TEXT: i32 = 70; const POINTS_BAR: i32 = 71;
const OPACITY_TEXT: i32 = 72; const OPACITY_BAR: i32 = 73; const SAMPLE: i32 = 74;
const LOGIN_TEXT: i32 = 3; const LOGIN_BUTTON: i32 = 4;
const WHEEL_TEXT: i32 = 5; const WHEEL_BUTTON: i32 = 6; const WAY: i32 = 10;
const EFFORT: i32 = 20; const EFFORTS: [&str; 3] = ["low", "medium", "high"];
const TRY_TEXT: i32 = 30; const TRY_FIELD: i32 = 31; const TRY_TYPED: i32 = 32; const TRY_SPOKEN: i32 = 33;
const TRY_LINES: i32 = 34;
const CLEAR_PENDING: i32 = 35;
const PANEL_NOTE: i32 = 36;
const PANEL: i32 = 37;
const PANEL_TASKS: [&str; 3] = ["계산기 띄워줘", "시계 열어줘", "앱 창 닫아줘"];

const BACKGROUND: i32 = 0xff101012u32 as i32;
const CARD: i32 = 0xff1b1b1eu32 as i32;
const CHIP: i32 = 0xff2c2c31u32 as i32;
const LILAC: i32 = 0xffdccdffu32 as i32;
const FAINT: i32 = 0xff9c9ca3u32 as i32;
const LIGHT: i32 = 0xffededf0u32 as i32;
const WHITE: i32 = -1;

fn density(env: &mut JNIEnv, screen: &JObject) -> Result<f32> {
    let res = env.call(screen, "getResources", "()Landroid/content/res/Resources;", &[])?;
    let metrics = env.call(&res, "getDisplayMetrics", "()Landroid/util/DisplayMetrics;", &[])?;
    env.get_field(&metrics, "density", "F")?.f()
}
fn stack<'a>(env: &mut JNIEnv<'a>, screen: &JObject, down: bool) -> Result<JObject<'a>> {
    let view = env.new_object("android/widget/LinearLayout", "(Landroid/content/Context;)V", &[screen.into()])?;
    env.run(&view, "setOrientation", "(I)V", &[JValue::Int(down as i32)])?;
    Ok(view)
}
fn round(env: &mut JNIEnv, view: &JObject, color: i32, radius: f32) -> Result<()> {
    let shape = env.new_object("android/graphics/drawable/GradientDrawable", "()V", &[])?;
    env.run(&shape, "setColor", "(I)V", &[JValue::Int(color)])?;
    env.run(&shape, "setCornerRadius", "(F)V", &[JValue::Float(radius)])?;
    env.run(view, "setBackground", "(Landroid/graphics/drawable/Drawable;)V", &[(&shape).into()])
}
fn pad(env: &mut JNIEnv, view: &JObject, x: f32, y: f32) -> Result<()> {
    env.run(view, "setPadding", "(IIII)V", &[JValue::Int(x as i32), JValue::Int(y as i32), JValue::Int(x as i32), JValue::Int(y as i32)])
}
fn style(env: &mut JNIEnv, view: &JObject, size: f32, color: i32, bold: bool) -> Result<()> {
    env.run(view, "setTextSize", "(F)V", &[JValue::Float(size)])?;
    env.run(view, "setTextColor", "(I)V", &[JValue::Int(color)])?;
    env.run(view, "setTypeface", "(Landroid/graphics/Typeface;I)V", &[(&JObject::null()).into(), JValue::Int(bold as i32)])
}
fn label<'a>(env: &mut JNIEnv<'a>, screen: &JObject, id: i32, text: &str, size: f32, color: i32, bold: bool) -> Result<JObject<'a>> {
    let view = env.new_object("android/widget/TextView", "(Landroid/content/Context;)V", &[screen.into()])?;
    write(env, &view, text)?;
    style(env, &view, size, color, bold)?;
    if id > 0 { env.run(&view, "setId", "(I)V", &[JValue::Int(id)])? }
    Ok(view)
}
fn write(env: &mut JNIEnv, view: &JObject, text: &str) -> Result<()> {
    let text = env.text(text)?;
    env.run(view, "setText", "(Ljava/lang/CharSequence;)V", &[(&text).into()])
}
/// Adds `view` after the others. Zero means as large as its content, -1 as large as possible.
fn add(env: &mut JNIEnv, to: &JObject, view: &JObject, (w, h): (f32, f32), top: f32, left: f32, weight: f32) -> Result<()> {
    let size = |v: f32| JValue::Int(if v == 0. { -2 } else { v as i32 });
    let place = env.new_object("android/widget/LinearLayout$LayoutParams", "(IIF)V", &[size(w), size(h), JValue::Float(weight)])?;
    env.set_field(&place, "topMargin", "I", JValue::Int(top as i32))?;
    env.set_field(&place, "leftMargin", "I", JValue::Int(left as i32))?;
    env.run(to, "addView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[view.into(), (&place).into()])
}
fn button<'a>(env: &mut JNIEnv<'a>, screen: &JObject, id: i32, text: &str, main: bool, dp: f32) -> Result<JObject<'a>> {
    let view = label(env, screen, id, text, if main { 16. } else { 15. }, if main { BACKGROUND } else { WHITE }, true)?;
    env.run(&view, "setGravity", "(I)V", &[JValue::Int(17)])?;
    env.run(&view, "setOnClickListener", "(Landroid/view/View$OnClickListener;)V", &[screen.into()])?;
    round(env, &view, if main { LIGHT } else { CHIP }, 26. * dp)?;
    Ok(view)
}
fn card<'a>(env: &mut JNIEnv<'a>, screen: &JObject, page: &JObject, title: &str, id: i32, text: &str, dp: f32) -> Result<JObject<'a>> {
    let card = stack(env, screen, true)?;
    round(env, &card, CARD, 22. * dp)?;
    pad(env, &card, 20. * dp, 20. * dp)?;
    let title = label(env, screen, 0, title, 18., WHITE, true)?;
    add(env, &card, &title, (-1., 0.), 0., 0., 0.)?;
    let text = label(env, screen, id, text, 15., FAINT, false)?;
    add(env, &card, &text, (-1., 0.), 6. * dp, 0., 0.)?;
    add(env, page, &card, (-1., 0.), 14. * dp, 0., 0.)?;
    Ok(card)
}
fn row(env: &mut JNIEnv, screen: &JObject, card: &JObject, first: i32, names: &[&str], dp: f32) -> Result<()> {
    let line = stack(env, screen, false)?;
    for (i, name) in names.iter().enumerate() {
        let chip = button(env, screen, first + i as i32, name, false, dp)?;
        add(env, &line, &chip, (1., 46. * dp), 0., if i > 0 { 8. * dp } else { 0. }, 1.)?;
    }
    add(env, card, &line, (-1., 0.), 14. * dp, 0., 0.)
}

fn build(env: &mut JNIEnv, screen: &JObject) -> Result<()> {
    let dp = density(env, screen)?;
    let page = stack(env, screen, true)?;
    pad(env, &page, 20. * dp, 16. * dp)?;

    let head = stack(env, screen, false)?;
    env.run(&head, "setGravity", "(I)V", &[JValue::Int(16)])?;
    let picture = env.new_object("android/widget/ImageView", "(Landroid/content/Context;)V", &[screen.into()])?;
    let res = env.call(screen, "getResources", "()Landroid/content/res/Resources;", &[])?;
    let (name, kind, package) = (env.text("hands")?, env.text("drawable")?, env.text("dev.dashhands")?);
    let hands = env.int(&res, "getIdentifier", "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)I", &[(&name).into(), (&kind).into(), (&package).into()])?;
    env.run(&picture, "setImageResource", "(I)V", &[JValue::Int(hands)])?;
    add(env, &head, &picture, (92. * dp, 92. * dp), 0., 0., 0.)?;
    let words = stack(env, screen, true)?;
    let title = label(env, screen, 0, "Hands", 28., WHITE, true)?;
    let heading = stack(env, screen, false)?;
    env.run(&heading, "setGravity", "(I)V", &[JValue::Int(16)])?;
    add(env, &heading, &title, (0., 0.), 0., 0., 0.)?;
    let mode = button(env, screen, TEST_MODE, "테스트 모드", false, dp)?;
    style(env, &mode, 13., FAINT, true)?;
    add(env, &heading, &mode, (105. * dp, 40. * dp), 0., 10. * dp, 0.)?;
    add(env, &words, &heading, (-1., 0.), 0., 0., 0.)?;
    let about = label(env, screen, 0, "폰과 차량 화면을 조작해요.", 15., FAINT, false)?;
    add(env, &words, &about, (0., 0.), 2. * dp, 0., 0.)?;
    add(env, &head, &words, (0., 0.), 0., 6. * dp, 0.)?;
    add(env, &page, &head, (-1., 0.), 0., 0., 0.)?;

    let drive = card(env, screen, &page, "조작 대상", READY, "연결 확인 중…", dp)?;
    row(env,screen,&drive,CONTROL,&["자동","폰","차량"],dp)?;
    let guide=label(env,screen,0,"자동은 Android Auto 연결 시 차량, 그 외에는 폰을 사용해요. 실행하면 명령과 선택한 화면을 AI에 보내요.",13.,FAINT,false)?;
    add(env,&drive,&guide,(-1.,0.),8.*dp,0.,0.)?;
    let talk = button(env, screen, TALK, "음성 시작", true, dp)?;
    add(env, &drive, &talk, (-1., 56. * dp), 14. * dp, 0., 0.)?;
    let demo = button(env, screen, PHONE_DEMO, "폰에서 핸즈 보기 · 계산기에 7+5 입력", false, dp)?;
    add(env, &drive, &demo, (-1., 50. * dp), 10. * dp, 0., 0.)?;
    let widget = button(env, screen, PIN_WIDGET, "홈 화면에 핸즈 위젯 추가", false, dp)?;
    add(env, &drive, &widget, (-1., 48. * dp), 10. * dp, 0., 0.)?;
    let phone_wake = button(env, screen, PHONE_WAKE, "폰 음성 대기 OFF", false, dp)?;
    add(env, &drive, &phone_wake, (-1., 48. * dp), 8. * dp, 0., 0.)?;
    let privacy = label(env,screen,0,"폰 대기는 조작 대상이 폰이고 잠금이 풀렸을 때만 작동해요. 오인식 시에도 명령과 폰 화면이 AI로 전송될 수 있어요.",13.,FAINT,false)?;
    add(env,&drive,&privacy,(-1.,0.),8.*dp,0.,0.)?;

    for (title, text, id, button_id) in [("화면 조작 권한", "", ACCESS_TEXT, ACCESS_BUTTON), ("ChatGPT 로그인", "", LOGIN_TEXT, LOGIN_BUTTON), ("핸들 버튼", "", WHEEL_TEXT, WHEEL_BUTTON)] {
        let card = card(env, screen, &page, title, id, text, dp)?;
        if id == WHEEL_TEXT { row(env, screen, &card, WAY, &["한 번", "두 번", "길게"], dp)? }
        if id == ACCESS_TEXT { row(env, screen, &card, AFTER, &["무선 디버깅 켜 두기", "연결 뒤 끄기"], dp)? }
        let button = button(env, screen, button_id, "", true, dp)?;
        add(env, &card, &button, (-1., 50. * dp), 14. * dp, 0., 0.)?;
    }
    let extra = card(env, screen, &page, "미디어 버튼 추가 호출", MEDIA_NOTE, "", dp)?;
    row(env, screen, &extra, MEDIA, &["끄기", "이전 곡", "다음 곡"], dp)?;
    let wake = card(env, screen, &page, "“핸즈” 음성 호출 · 실험 기능", WAKE_NOTE, "", dp)?;
    row(env, screen, &wake, WAKE, &["끄기", "시험", "켜기"], dp)?;
    let follow = card(env, screen, &page, "연속 음성 명령", 0, "‘핸즈’로 시작한 작업이 끝나면 호출어 없이 다음 명령을 약 8초간 기다립니다. 주변 말이 명령으로 전송될 수 있습니다. ‘그만’으로 종료하세요.", dp)?;
    row(env, screen, &follow, FOLLOW, &["한 번만", "연속으로"], dp)?;
    let depth = card(env, screen, &page, "생각하는 정도", 0, "깊을수록 어려운 일을 잘하지만 느려집니다. 다음에 부를 때부터 적용됩니다.", dp)?;
    row(env, screen, &depth, EFFORT, &["빠르게", "보통", "깊게"], dp)?;
    let video = card(env, screen, &page, "AI 화면 전송", 0, "초당 전송할 최대 화면 수입니다. 낮추면 데이터 사용량을 줄일 수 있지만 움직임이 덜 부드러울 수 있습니다. 다음 호출부터 적용됩니다.", dp)?;
    row(env, screen, &video, VIDEO, &["10 FPS", "15 FPS", "20 FPS"], dp)?;

    let text = card(env, screen, &page, "자막", 0, "차 화면에 보이는 말의 모양입니다. 차에 연결되어 있으면 바꿀 때 차 화면에도 잠깐 보여 줍니다.", dp)?;
    row(env, screen, &text, TEXT, &["보이기", "숨기기"], dp)?;
    let sample = label(env, screen, SAMPLE, "자막은 이렇게 보입니다", 20., WHITE, true)?;
    env.run(&sample, "setGravity", "(I)V", &[JValue::Int(17)])?;
    pad(env, &sample, 18. * dp, 10. * dp)?;
    add(env, &text, &sample, (-1., 0.), 14. * dp, 0., 0.)?;
    for (words, bar, low, high) in [(POINTS_TEXT, POINTS_BAR, look::POINTS.0, look::POINTS.1), (OPACITY_TEXT, OPACITY_BAR, 0, 100)] {
        let name = label(env, screen, words, "", 15., WHITE, false)?;
        add(env, &text, &name, (-1., 0.), 16. * dp, 0., 0.)?;
        let slider = env.new_object("android/widget/SeekBar", "(Landroid/content/Context;)V", &[screen.into()])?;
        env.run(&slider, "setId", "(I)V", &[JValue::Int(bar)])?;
        env.run(&slider, "setMin", "(I)V", &[JValue::Int(low)])?;
        env.run(&slider, "setMax", "(I)V", &[JValue::Int(high)])?;
        let tint = env.call_static_method("android/content/res/ColorStateList", "valueOf", "(I)Landroid/content/res/ColorStateList;", &[JValue::Int(LILAC)])?.l()?;
        for set in ["setProgressTintList", "setThumbTintList"] { env.run(&slider, set, "(Landroid/content/res/ColorStateList;)V", &[(&tint).into()])? }
        env.run(&slider, "setOnSeekBarChangeListener", "(Landroid/widget/SeekBar$OnSeekBarChangeListener;)V", &[screen.into()])?;
        add(env, &text, &slider, (-1., 44. * dp), 2. * dp, 0., 0.)?;
    }
    let name = label(env, screen, 0, "배경색", 15., WHITE, false)?;
    add(env, &text, &name, (-1., 0.), 12. * dp, 0., 0.)?;
    row(env, screen, &text, COLOR, &[""; look::COLORS.len()], dp)?;

    let test = card(env, screen, &page, "명령 보내기", TRY_TEXT, "", dp)?;
    let field = env.new_object("android/widget/EditText", "(Landroid/content/Context;)V", &[screen.into()])?;
    env.run(&field, "setId", "(I)V", &[JValue::Int(TRY_FIELD)])?;
    style(env, &field, 16., WHITE, false)?;
    env.run(&field, "setInputType", "(I)V", &[JValue::Int(0x20001)])?;
    env.run(&field, "setMaxLines", "(I)V", &[JValue::Int(8)])?;
    let hint = env.text("여러 명령은 한 줄에 하나씩 입력하고 ‘줄별 실행’을 누르세요.")?;
    env.run(&field, "setHint", "(Ljava/lang/CharSequence;)V", &[(&hint).into()])?;
    env.run(&field, "setHintTextColor", "(I)V", &[JValue::Int(FAINT)])?;
    round(env, &field, CHIP, 16. * dp)?;
    pad(env, &field, 16. * dp, 12. * dp)?;
    add(env, &test, &field, (-1., 0.), 14. * dp, 0., 0.)?;
    row(env, screen, &test, TRY_TYPED, &["글로 시키기", "말로 시키기"], dp)?;
    row(env, screen, &test, TRY_LINES, &["줄별 실행", "대기 비우기"], dp)?;
    let panel = card(env, screen, &page, "폰 앱 창 · DHU 전용", PANEL_NOTE, "", dp)?;
    env.run(&panel,"setId","(I)V",&[TEST_PANEL.into()])?;
    row(env, screen, &panel, PANEL, &["계산기", "시계", "창 닫기"], dp)?;
    card(env, screen, &page, "최근 호출 기록", TIMING, "", dp)?;

    let scroll = env.new_object("android/widget/ScrollView", "(Landroid/content/Context;)V", &[screen.into()])?;
    env.run(&scroll, "setBackgroundColor", "(I)V", &[JValue::Int(BACKGROUND)])?;
    env.run(&scroll, "setFitsSystemWindows", "(Z)V", &[JValue::Bool(1)])?;
    env.run(&scroll, "addView", "(Landroid/view/View;)V", &[(&page).into()])?;
    env.run(screen, "setContentView", "(Landroid/view/View;)V", &[(&scroll).into()])
}

/// What Android calls a button, in words.
fn wheel(code: i64) -> String {
    match code { 84 | 219 | 231 => "음성 버튼".into(), 79 | 85 => "재생/일시정지".into(), 126 => "재생".into(), 127 => "일시정지".into(), 87 => "다음 곡".into(), 88 => "이전 곡".into(),
        5 => "전화 받기".into(), 6 => "전화 끊기".into(), _ => format!("{code}번 버튼") }
}

fn draft(env: &mut JNIEnv, field: &JObject) -> Result<String> {
    let text = env.call(field, "getText", "()Landroid/text/Editable;", &[])?;
    let text = env.call(&text, "toString", "()Ljava/lang/String;", &[])?;
    Ok(env.string(text)?.unwrap_or_default())
}

// Serialize button presses over the local link. Independent threads could
// previously send a later command (or Stop) ahead of an earlier one.
fn direct(env:&mut JNIEnv,screen:&JObject,text:&str,lines:bool)->Result<()> {
    let mode=Target::from(&setup::settings(env,screen));
    let (connected,signed_in,busy)={
        let status=STATUS.lock().unwrap();
        (status["size"].is_array(),status["signed_in"]==true,status["busy"]==true)
    };
    let car=mode.car(connected);
    if car && !connected {return crate::widget::toast(env,screen,"Android Auto를 연결해 주세요.")}
    if !car {
        if !signed_in || busy || lines {return crate::widget::toast(env,screen,"로그인과 실행 중인 명령을 확인해 주세요.")}
        if !env.call_method(screen,"moveTaskToBack","(Z)Z",&[JValue::Bool(1)])?.z()? {
            return crate::widget::toast(env,screen,"위젯에서 다시 시도해 주세요.")
        }
    }
    tell(json!({"do":"routed","task":text,"lines":lines,"car":car,"control_target":mode as i32}));
    Ok(())
}

fn tell(question: Value) {
    static COMMANDS: std::sync::OnceLock<std::sync::mpsc::Sender<Value>> = std::sync::OnceLock::new();
    let sender = COMMANDS.get_or_init(|| {
        let (tx,rx) = std::sync::mpsc::channel::<Value>();
        thread::spawn(move || for q in rx {
            let submitted = q["do"] == "submit" || q["do"] == "routed";
            let draft = q["task"].as_str().unwrap_or("").to_owned();
            let response = setup::ask(q);
            if submitted {
                let error = match &response {
                    Some(v) if v.get("rejected").is_some() => v["rejected"].as_str().map(str::to_owned),
                    _ => Some("접수 여부를 확인할 수 없습니다. 대기 목록을 확인해 주세요.".into()),
                };
                *RECEIPT.lock().unwrap() = Some((draft,error));
            }
            if let Some(mut response) = response.filter(|v|v.get("pid").is_some()) {
                let mut status = STATUS.lock().unwrap();
                response["size"] = status["size"].clone();
                *status = response;
            }
            redraw();
        });
        tx
    });
    let _ = sender.send(question);
}

fn show(env: &mut JNIEnv, screen: &JObject) -> Result<()> {
    if let Some((sent,error)) = RECEIPT.lock().unwrap().take() {
        if error.is_none() {
            let field = env.call(screen,"findViewById","(I)Landroid/view/View;", &[TRY_FIELD.into()])?;
            if draft(env,&field)? == sent { write(env,&field,"")? }
        }
        *SUBMIT_ERROR.lock().unwrap() = error;
    }
    let dp = density(env, screen)?;
    let (access, login, status, settings, learn) = (ACCESS.lock().unwrap().clone(), STATE.lock().unwrap().clone(), STATUS.lock().unwrap().clone(), setup::settings(env, screen), LEARN.load(Relaxed));
    let tests = settings["test_mode"] == true;
    let phone_wake = env.call(screen,"findViewById","(I)Landroid/view/View;", &[PHONE_WAKE.into()])?;
    write(env,&phone_wake,if settings["phone_wake"]==true {"폰 음성 대기 ON"} else {"폰 음성 대기 OFF"})?;
    let mode = env.call(screen,"findViewById","(I)Landroid/view/View;", &[TEST_MODE.into()])?;
    write(env, &mode, if tests { "테스트 모드 ON" } else { "테스트 모드 OFF" })?;
    env.run(&mode, "setTextColor", "(I)V", &[JValue::Int(if tests { LILAC } else { FAINT })])?;
    for id in [PHONE_DEMO, TEST_PANEL] {
        let view = env.call(screen,"findViewById","(I)Landroid/view/View;", &[id.into()])?;
        env.run(&view,"setVisibility","(I)V",&[JValue::Int(if tests {0} else {8})])?;
    }
    let (code, way) = (settings["button"].as_i64().unwrap_or(0), settings["way"].as_i64().unwrap_or(press::TWICE));
    let access_words = match &access {
        Access::On => ("차 화면을 보고 누를 수 있습니다. Wi-Fi가 끊기거나 폰을 다시 켜면 재연결이 필요할 수 있습니다.".into(), "다시 연결"),
        Access::Unpaired => ("처음 한 번만 연결하면 됩니다.\n1. 아래 버튼을 누르면 개발자 옵션이 열립니다.\n2. 무선 디버깅에 들어가 '페어링 코드로 기기 페어링'을 누릅니다.\n3. 그 창을 둔 채 알림을 내려 6자리 코드를 입력합니다.".into(), "연결 시작"),
        Access::Pairing => ("무선 디버깅에서 '페어링 코드로 기기 페어링'을 누르고, 알림을 내려 코드를 입력하세요.".into(), "개발자 옵션 다시 열기"),
        Access::Failed(why) => (format!("{why}."), "다시 연결"),
        _ => ("연결하는 중입니다.".into(), "기다려 주세요"),
    };
    let login_words = match &login {
        State::In => ("로그인되어 있습니다.".into(), "로그아웃"),
        State::Waiting => ("브라우저에서 로그인을 마쳐 주세요.".into(), "로그인 창 다시 열기"),
        State::Failed(why) => (format!("로그인하지 못했습니다. ({why})"), "다시 로그인"),
        _ => ("Skydive를 쓸 수 있는 계정으로 로그인하세요.".into(), "로그인"),
    };
    let wheel_words = if learn > 0 { (format!("차에 연결한 상태에서 쓸 버튼을 눌러 주세요. {learn}초 남았습니다."), "취소") }
        else if code == 0 { ("부를 때 쓸 버튼을 정합니다. 같은 버튼을 다시 누르면 멈춥니다.".into(), "버튼 정하기") }
        else {
            let note = match code { 84 | 219 | 231 => " Gemini도 함께 열릴 수 있습니다.", 79 | 85 if way == press::TWICE => " 두 번 누르면 음악은 그대로입니다.", _ => " 버튼의 원래 기능도 함께 동작합니다." };
            (format!("{} {}으로 부르고, 다시 누르면 멈춥니다.{note}", wheel(code), ["한 번", "두 번", "길게 누르기"][way.clamp(0, 2) as usize]), "다른 버튼으로 바꾸기")
        };
    let busy = status["busy"] == true;
    let target=Target::from(&settings);
    let has_car=status["size"].is_array();
    let car=target.car(has_car);
    let state = status["state"].as_str().unwrap_or("");
    let panel = env.call(screen,"findViewById","(I)Landroid/view/View;", &[PANEL_NOTE.into()])?;
    let note = match status["panel"].as_str() {
        Some(app) => format!("{app} 표시 중 · 최대 1분\n다른 명령을 보내거나 폰을 잠그면 닫혀요."),
        None => "폰 잠금을 풀고 PC의 DHU에서 사용하세요.\n삼성 앱 화면만 표시하며 터치는 지원하지 않아요.".into(),
    };
    write(env,&panel,&note)?;
    let try_words = if access != Access::On || login != State::In { "위의 권한과 로그인이 필요합니다.".into() } else if busy { "작업을 진행하고 있어요.".into() }
        else { state.strip_prefix("failed: ").map_or_else(||format!("{} · 줄별 실행은 차량 전용이에요.",target.label(has_car)), |e| format!("하지 못했습니다. ({e})")) };
    let queued = status["queued"].as_u64().unwrap_or(0) as usize;
    let mut try_words = if queued > 0 { format!("{queued}건 대기 중 · 중단하면 대기 목록도 비웁니다.") }
        else if state == "following" { "다음 음성 명령을 듣고 있습니다. ‘그만’으로 종료하세요.".into() }
        else if state == "listening" { "폰에서 한국어 명령을 듣고 있습니다.".into() } else { try_words };
    if let Some(now) = status["current"].as_str().filter(|s| !s.is_empty()) {
        try_words = format!("실행 중  {now}\n{try_words}");
    }
    if let Some(items) = status["pending"].as_array() {
        for (i,item) in items.iter().enumerate() {
            try_words.push_str(&format!("\n{}. {}",i+1,item.as_str().unwrap_or("")));
        }
    }
    if let Some(error) = SUBMIT_ERROR.lock().unwrap().as_ref() {
        try_words = format!("{error}\n{try_words}");
    }
    for (id,enabled) in [(TRY_LINES,car && has_car && queued < crate::requests::LIMIT),(CLEAR_PENDING,queued > 0)] {
        let view = env.call(screen,"findViewById","(I)Landroid/view/View;", &[id.into()])?;
        env.run(&view,"setEnabled","(Z)V",&[JValue::Bool(enabled as u8)])?;
        env.run(&view,"setAlpha","(F)V",&[JValue::Float(if enabled {1.} else {0.45})])?;
    }
    let typed = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[TRY_TYPED.into()])?;
    write(env,&typed,if car && queued >= crate::requests::LIMIT { "대기 목록 가득 참" } else if busy && car { "다음 명령 추가" } else { "글로 시키기" })?;
    env.run(&typed,"setEnabled","(Z)V",&[JValue::Bool((if car {has_car && queued < crate::requests::LIMIT} else {!busy}) as u8)])?;
    let linked = status["pid"].as_u64();
    let size = &status["size"];
    let frames = status["audio_frames"].as_u64().unwrap_or(0);
    let ready = if busy && state == "mic_retry" {
        "마이크 다시 연결 중…".into()
    } else if busy && frames > 0 {
        format!("말씀하세요 · 마이크 {} dBFS\nWebRTC에 전달한 음성 {:.1}초", status["level"], frames as f64 / 50.)
    } else if busy { try_words.clone() }
        else if linked.is_none() { "권한 프로세스 연결을 확인해 주세요.".into() }
        else if login != State::In { "ChatGPT 로그인이 필요합니다.".into() }
        else if state.starts_with("failed: ") { try_words.clone() }
        else if !car { "폰 화면 · 잠금을 해제한 상태에서 사용하세요.".into() }
        else if has_car { format!("차량 화면 {} × {} · 정차 중에 시험하세요.", size[0], size[1]) }
        else { "Android Auto 연결 대기 중".into() };
    let ready = match linked { Some(pid) => format!("{} · 권한 프로세스 {pid}\n{ready}",target.label(has_car)), None => ready };
    let talk = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(TALK)])?;
    let enabled = busy || (linked.is_some() && (!car || has_car) && login == State::In);
    env.run(&talk, "setEnabled", "(Z)V", &[JValue::Bool(enabled as u8)])?;
    env.run(&talk, "setAlpha", "(F)V", &[JValue::Float(if enabled { 1. } else { 0.45 })])?;
    for (text_id, button_id, (text, button)) in [(READY, TALK, (ready, if busy { "중단" } else { "음성 시작" })), (ACCESS_TEXT, ACCESS_BUTTON, access_words), (LOGIN_TEXT, LOGIN_BUTTON, login_words), (WHEEL_TEXT, WHEEL_BUTTON, wheel_words), (TRY_TEXT, TRY_SPOKEN, (try_words, if busy { "중단" } else { "말로 시키기" }))] {
        for (id, text) in [(text_id, text.as_str()), (button_id, button)] {
            let view = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(id)])?;
            if !view.is_null() { write(env, &view, text)? }
        }
    }
    let look = Look::from(&settings);
    for (i, color) in look::COLORS.iter().enumerate() {
        let view = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(COLOR + i as i32)])?;
        if view.is_null() { continue }
        round(env, &view, (0xff000000 | color) as i32, 23. * dp)?;
        write(env, &view, if *color == look.color { "✓" } else { "" })?;
        env.run(&view, "setTextColor", "(I)V", &[JValue::Int(if (Look { color: *color, opacity: 100, ..look }).dark_text() { BACKGROUND } else { WHITE })])?;
    }
    if !SLIDING.load(Relaxed) {
        for (id, value) in [(POINTS_BAR, look.points), (OPACITY_BAR, 100 - look.opacity)] {
            let view = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(id)])?;
            if !view.is_null() { env.run(&view, "setProgress", "(I)V", &[JValue::Int(value)])? }
        }
        picture(env, screen, look)?;
    }
    let effort = settings["effort"].as_str().and_then(|e| EFFORTS.iter().position(|n| *n == e)).unwrap_or(0) as i32;
    // Only what still has to be done stands out.
    for (id, done) in [(ACCESS_BUTTON, access == Access::On), (LOGIN_BUTTON, login == State::In), (WHEEL_BUTTON, code != 0)] {
        let view = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(id)])?;
        if view.is_null() { continue }
        round(env, &view, if done { CHIP } else { LIGHT }, 26. * dp)?;
        env.run(&view, "setTextColor", "(I)V", &[JValue::Int(if done { WHITE } else { BACKGROUND })])?;
    }
    let media = match settings["media_button"].as_i64() { Some(88) => 1, Some(87) => 2, _ => 0 };
    let note = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[MEDIA_NOTE.into()])?;
    let mut words = if media != 0 && status["media_error"] == true { "미디어 버튼 감지에 실패했습니다. 기존 핸들 버튼은 그대로 작동합니다.".to_string() }
        else { "기존 핸들 버튼도 계속 사용할 수 있습니다. 차 화면 연결 중 선택한 버튼을 0.6초 안에 두 번 누르면 시작하거나 멈춥니다. 이어폰 버튼도 감지하며 음악 앱에서도 곡이 바뀔 수 있습니다.".to_string() };
    if media != 0 && let Some(code) = status["media_input"]["code"].as_i64() {
        words.push_str(&format!("\n최근 입력  {}", wheel(code)));
        if let Some(ms) = status["media_input"]["interval"].as_u64() {
            words.push_str(&format!(" · 같은 버튼 간격 {ms}ms"));
        }
    }
    write(env, &note, &words)?;
    let mode = match crate::wake::Mode::from(&settings) {
        crate::wake::Mode::Off => 0, crate::wake::Mode::Test => 1, crate::wake::Mode::Live => 2,
    };
    let wake = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[WAKE_NOTE.into()])?;
    let note = if mode == 0 {
        "Android Auto 연결 중 폰에서 “핸즈”를 감지합니다. 시험은 횟수만 표시합니다. 켜면 오인식 때도 인식된 명령문과 차량 화면이 AI에 전송될 수 있습니다.".into()
    } else {
        let state = if linked.is_none() { "권한 프로세스 연결 필요" }
            else { status["wake_note"].as_str().filter(|s| !s.is_empty()).unwrap_or("연결 확인 중…") };
        let tip = if mode == 1 { "AI를 호출하지 않습니다. “핸즈”라고 말하고 횟수를 확인하세요." }
            else { "“핸즈”라고 부르고 ‘말씀하세요’가 뜨면 명령하세요. 폰에서 인식한 명령문과 차량 화면이 AI에 전송됩니다." };
        format!("{state} · 감지 {}회\n{tip}", status["wake_hits"].as_u64().unwrap_or(0))
    };
    write(env, &wake, &note)?;
    let timing = &status["timing"];
    let mut lines = Vec::new();
    for (key, title) in [("screen", "화면 준비"), ("live", "AI 연결"), ("first_frame", "첫 유효 화면 전송"), ("input", "첫 마이크 신호"), ("audio", "첫 음성 전송"), ("action", "첫 조작"), ("end", "세션 종료")] {
        if let Some(ms) = timing[key].as_u64() { lines.push(format!("{title}  {ms}ms")) }
    }
    if let Some(n) = timing["skipped"].as_u64().filter(|n| *n > 0) { lines.push(format!("건너뛴 입력  {n}건")); }
    if let Some(n) = timing["peak_db"].as_i64() { lines.push(format!("최대 입력  {n} dBFS")); }
    if let Some(n) = timing["transcript"].as_u64() { lines.push(format!("한국어 명령 인식  {n}ms")); }
    if let Some(n) = timing["packets"].as_u64() { lines.push(format!("WebRTC 전달  {n}개")); }
    if let Some(n) = timing["retries"].as_u64().filter(|n| *n > 0) { lines.push(format!("마이크 재시도  {n}회")); }
    if let Some(n) = timing["dropped"].as_u64() { lines.push(format!("버린 음성 패킷  {n}개")); }
    let summary = if lines.is_empty() { "호출 후 단계별 소요 시간이 표시됩니다.".into() }
        else { format!("호출 시점부터 잰 누적 시간입니다.\n{}", lines.join("\n")) };
    let view = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[TIMING.into()])?;
    write(env, &view, &summary)?;
    let fps = look::video_fps(&settings);
    let video = look::FPS.iter().position(|f| *f == fps).unwrap_or(2) as i32;
    for (first, chosen) in [(CONTROL,target as i32),(FOLLOW, (settings["wake_follow"] == true) as i32), (WAKE, mode), (VIDEO, video), (MEDIA, media), (WAY, way as i32), (EFFORT, effort), (AFTER, (settings["wireless_off"] == true) as i32), (TEXT, !look.shown as i32)] { for i in 0..3 {
        let chip = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(first + i)])?;
        if chip.is_null() { continue }
        let on = i == chosen;
        round(env, &chip, if on { LILAC } else { CHIP }, 23. * dp)?;
        env.run(&chip, "setTextColor", "(I)V", &[JValue::Int(if on { BACKGROUND } else { WHITE })])?;
    } }
    Ok(())
}

/// The captions as they will look, and the numbers behind them.
fn picture(env: &mut JNIEnv, screen: &JObject, look: Look) -> Result<()> {
    let dp = density(env, screen)?;
    for (id, text) in [(POINTS_TEXT, format!("글씨 크기 {}pt", look.points)), (OPACITY_TEXT, format!("투명도 {}%", 100 - look.opacity))] {
        let view = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(id)])?;
        if !view.is_null() { write(env, &view, &text)? }
    }
    let view = env.call(screen, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(SAMPLE)])?;
    if view.is_null() { return Ok(()) }
    style(env, &view, look.points as f32, if look.dark_text() { BACKGROUND } else { WHITE }, true)?;
    round(env, &view, ((look.opacity * 255 / 100) << 24) | look.color as i32, 20. * dp)
}

/// Remembers a part of the look, and shows it in the car.
fn restyle(env: &mut JNIEnv, screen: &JObject, name: &str, value: Value) -> Result<()> {
    setup::change(env, screen, name, value)?;
    thread::spawn(|| { thread::sleep(Duration::from_millis(150)); setup::ask(json!({"do": "sample"})) });
    Ok(())
}
fn slid(env: &mut JNIEnv, screen: &JObject, bar: &JObject, done: bool) -> Result<()> {
    let (id, value) = (env.int(bar, "getId", "()I", &[])?, env.int(bar, "getProgress", "()I", &[])?);
    let mut look = Look::from(&setup::settings(env, screen));
    let name = if id == POINTS_BAR { look.points = value; "text_points" } else { look.opacity = 100 - value; "text_opacity" };
    picture(env, screen, look)?;
    if done { restyle(env, screen, name, if id == POINTS_BAR { look.points } else { look.opacity }.into())? }
    Ok(())
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onProgressChanged(mut env: JNIEnv, this: JObject, bar: JObject, _: i32, user: u8) {
    // Changes without a finger, such as from a screen reader, count right away.
    if user != 0 { java::check(&mut env, "slide", |env| slid(env, &this, &bar, !SLIDING.load(Relaxed))); }
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onStartTrackingTouch(_: JNIEnv, _: JObject, _: JObject) { SLIDING.store(true, Relaxed) }
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onStopTrackingTouch(mut env: JNIEnv, this: JObject, bar: JObject) {
    SLIDING.store(false, Relaxed);
    java::check(&mut env, "slide", |env| slid(env, &this, &bar, true));
}

/// Draws the screen again, if there is one. Works from any thread.
pub fn redraw() {
    let Some(screen) = SCREEN.lock().unwrap().clone() else { return };
    java::attached("redraw", |env| env.run(screen.as_obj(), "runOnUiThread", "(Ljava/lang/Runnable;)V", &[screen.as_obj().into()]));
}
fn set(state: State) { *STATE.lock().unwrap() = state; redraw() }

/// Follows the shell process while the screen is in front.
fn watch(context: GlobalRef, since: Instant) {
    setup::ensure(&context);
    let mut next_display = Instant::now();
    let mut size = Value::Null;
    while *FRONT.lock().unwrap() == Some(since) {
        let mut status = setup::ask(json!({"do": "status"})).unwrap_or(Value::Null);
        if status.is_object() {
            if Instant::now() >= next_display && status["busy"] != true {
                size = setup::ask(json!({"do": "display"})).unwrap_or(Value::Null)["size"].clone();
                next_display = Instant::now() + Duration::from_secs(5);
            }
            status["size"] = size.clone();
        }
        if *FRONT.lock().unwrap() != Some(since) { break }
        let left = LEARN.load(Relaxed);
        if left > 0 {
            if let Some(code) = status["press"]["code"].as_i64() {
                LEARN.store(0, Relaxed);
                java::attached("button", |env| {
                    setup::change(env, context.as_obj(), "button", code.into())?;
                    setup::change(env, context.as_obj(), "way", if status["press"]["held"] == true { press::LONG } else { press::TWICE }.into())
                });
            } else { LEARN.store(left - 1, Relaxed) }
        }
        let changed = std::mem::replace(&mut *STATUS.lock().unwrap(), status.clone()) != status;
        if status.is_null() && *ACCESS.lock().unwrap() == Access::On { setup::set(Access::Failed("연결이 끊겼습니다".into())) }
        if changed || left > 0 { redraw() }
        thread::sleep(Duration::from_secs(1));
    }
}

fn open(env: &mut JNIEnv, screen: &JObject, url: &str) -> Result<()> {
    let url = env.text(url)?;
    let uri = env.call_static_method("android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&url).into()])?.l()?;
    let view = env.text("android.intent.action.VIEW")?;
    let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;Landroid/net/Uri;)V", &[(&view).into(), (&uri).into()])?;
    env.run(screen, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])
}

static PAGE: Mutex<String> = Mutex::new(String::new());

fn sign_in(env: &mut JNIEnv, screen: &JObject) -> Result<()> {
    if *STATE.lock().unwrap() == State::Waiting {
        let page = PAGE.lock().unwrap().clone();
        return if page.is_empty() { Ok(()) } else { open(env, screen, &page) };
    }
    set(State::Waiting);
    // Android would freeze the app behind the browser, and the answer comes back to it.
    service::start(env, screen, "sign-in")?;
    let (context, screen) = (setup::global(env, screen)?, env.new_global_ref(screen)?);
    thread::spawn(move || {
        let start = Instant::now();
        let login = Login::browser(|url| {
            *PAGE.lock().unwrap() = url.into();
            java::attached("browser", |env| open(env, screen.as_obj(), url)).ok_or_else(|| "no browser".into())
        }, Some("dev.dashhands://signed-in"), || {
            for _ in 0..100 {
                if FRONT.lock().unwrap().is_some_and(|f| f > start) { break }
                thread::sleep(Duration::from_millis(100));
            }
        });
        PAGE.lock().unwrap().clear();
        let state = match login {
            Ok(login) => {
                let data = login.save();
                setup::ask(json!({"do": "login", "login": crate::link::text(&data)}));
                match java::attached("save", |env| account::store(env, context.as_obj(), "sign-in", &data)) { Some(true) => State::In, _ => State::Failed("저장 실패".into()) }
            }
            // These errors never contain a code or a token.
            Err(error) => { crate::log(&format!("sign-in: {error}")); State::Failed(error.to_string()) }
        };
        java::attached("keep", |env| service::stop(env, context.as_obj()));
        set(state);
    });
    Ok(())
}

/// The digits go into a notification, so those have to be allowed first.
fn start_pairing(env: &mut JNIEnv, screen: &JObject) -> Result<()> {
    let name = env.text("android.permission.POST_NOTIFICATIONS")?;
    if env.int(screen, "checkSelfPermission", "(Ljava/lang/String;)I", &[(&name).into()])? != 0 {
        let names: JObject = env.new_object_array(1, "java/lang/String", &name)?.into();
        return env.run(screen, "requestPermissions", "([Ljava/lang/String;I)V", &[(&names).into(), 1.into()]);
    }
    setup::set(Access::Pairing);
    service::start(env, screen, "pair")?;
    let action = env.text("android.settings.APPLICATION_DEVELOPMENT_SETTINGS")?;
    let intent = env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])?;
    let (key, value) = (env.text(":settings:fragment_args_key")?, env.text("toggle_adb_wireless")?);
    env.run(&intent, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[(&key).into(), (&value).into()])?;
    env.run(screen, "startActivity", "(Landroid/content/Intent;)V", &[(&intent).into()])
}

/// Calls the method as `android.app.Activity` has it. The system stops an activity that does not.
fn parent(env: &mut JNIEnv, on: &JObject, name: &str, sig: &str, args: &[JValue]) -> Result<()> {
    let class = env.find_class("android/app/Activity")?;
    let method = env.get_method_id(&class, name, sig)?;
    let args: Vec<_> = args.iter().map(|a| a.as_jni()).collect();
    let raw = env.get_native_interface();
    // SAFETY: the method was looked up with this signature, and `on` is an Activity.
    unsafe { ((**raw).CallNonvirtualVoidMethodA.unwrap())(raw, on.as_raw(), class.as_raw(), method.into_raw(), args.as_ptr()) };
    if env.exception_check()? { Err(jni::errors::Error::JavaException) } else { Ok(()) }
}

#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onCreate(mut env: JNIEnv, this: JObject, saved: JObject) {
    java::check(&mut env, "create", |env| {
        parent(env, &this, "onCreate", "(Landroid/os/Bundle;)V", &[(&saved).into()])?;
        *SCREEN.lock().unwrap() = Some(env.new_global_ref(&this)?);
        build(env, &this)?;
        if option_env!("DASHHANDS_TRIAL").is_some() { env.run(&this, "setShowWhenLocked", "(Z)V", &[JValue::Bool(1)])? }
        if *STATE.lock().unwrap() == State::Unknown {
            let login = account::fetch(env, &this, "sign-in").unwrap_or_else(|_| { let _ = env.exception_clear(); None }).and_then(|b| Login::load(&b));
            *STATE.lock().unwrap() = if login.is_some() { State::In } else { State::Out };
        }
        show(env, &this)
    });
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onResume(mut env: JNIEnv, this: JObject) {
    java::check(&mut env, "resume", |env| {
        parent(env, &this, "onResume", "()V", &[])?;
        let (now, context) = (Instant::now(), setup::global(env, &this)?);
        *FRONT.lock().unwrap() = Some(now);
        thread::spawn(move || watch(context, now));
        show(env, &this)
    });
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onPause(mut env: JNIEnv, this: JObject) {
    java::check(&mut env, "pause", |env| parent(env, &this, "onPause", "()V", &[]));
    *FRONT.lock().unwrap() = None;
    LEARN.store(0, Relaxed);
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onDestroy(mut env: JNIEnv, this: JObject) {
    java::check(&mut env, "destroy", |env| parent(env, &this, "onDestroy", "()V", &[]));
    let mut screen = SCREEN.lock().unwrap();
    // A newer screen may already have taken its place.
    if screen.as_ref().is_some_and(|s| env.is_same_object(s, &this).unwrap_or(false)) { *screen = None }
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_run(mut env: JNIEnv, this: JObject) { java::check(&mut env, "show", |env| show(env, &this)); }
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onRequestPermissionsResult(mut env: JNIEnv, this: JObject, _: i32, _: JObject, _: JObject) {
    java::check(&mut env, "permission", |env| {
        let name = env.text("android.permission.POST_NOTIFICATIONS")?;
        if env.int(&this, "checkSelfPermission", "(Ljava/lang/String;)I", &[(&name).into()])? == 0 { start_pairing(env, &this) }
        else { setup::set(Access::Failed("코드를 입력하려면 알림을 허용해야 합니다".into())); Ok(()) }
    });
}
#[unsafe(no_mangle)]
extern "system" fn Java_dev_dashhands_Main_onClick(mut env: JNIEnv, this: JObject, view: JObject) {
    java::check(&mut env, "click", |env| {
        let id = env.int(&view, "getId", "()I", &[])?;
        match id {
            ACCESS_BUTTON => {
                let access = ACCESS.lock().unwrap().clone();
                if matches!(access, Access::Unpaired | Access::Pairing) { return start_pairing(env, &this) }
                if access == Access::Starting { return Ok(()) }
                let context = setup::global(env, &this)?;
                thread::spawn(move || setup::ensure(&context));
            }
            LOGIN_BUTTON if *STATE.lock().unwrap() == State::In => {
                account::forget(env, &this, "sign-in")?;
                tell(json!({"do": "login"}));
                set(State::Out);
            }
            LOGIN_BUTTON => sign_in(env, &this)?,
            WHEEL_BUTTON => {
                let learning = LEARN.load(Relaxed) > 0;
                if !learning { tell(json!({"do": "learn"})) }
                LEARN.store(if learning { 0 } else { 15 }, Relaxed);
            }
            TALK | TRY_SPOKEN if STATUS.lock().unwrap()["busy"] == true => tell(json!({"do": "stop"})),
            TALK | TRY_SPOKEN => direct(env,&this,"",false)?,
            _ if (CONTROL..CONTROL+3).contains(&id) => {
                setup::change(env,&this,"control_target",(id-CONTROL).into())?;
                *SUBMIT_ERROR.lock().unwrap()=None;
            }
            TEST_MODE => {
                let enable = setup::settings(env,&this)["test_mode"] != true;
                setup::change(env,&this,"test_mode",enable.into())?;
            }
            PHONE_DEMO => tell(json!({"do":"phone_demo"})),
            PIN_WIDGET => crate::widget::pin(env,&this)?,
            PHONE_WAKE => {
                let enable=setup::settings(env,&this)["phone_wake"] != true;
                setup::change(env,&this,"phone_wake",enable.into())?;
            }
            _ if (PANEL..PANEL + 3).contains(&id) => tell(json!({"do":"submit","task":PANEL_TASKS[(id-PANEL) as usize]})),
            CLEAR_PENDING => {
                *SUBMIT_ERROR.lock().unwrap() = None;
                tell(json!({"do":"clear_pending"}))
            }
            TRY_TYPED | TRY_LINES => {
                let field = env.call(&this, "findViewById", "(I)Landroid/view/View;", &[JValue::Int(TRY_FIELD)])?;
                let text = draft(env,&field)?;
                if !text.trim().is_empty() { direct(env,&this,&text,id==TRY_LINES)? }
            }
            _ if (AFTER..AFTER + 2).contains(&id) => setup::change(env, &this, "wireless_off", (id > AFTER).into())?,
            _ if (TEXT..TEXT + 2).contains(&id) => restyle(env, &this, "text_shown", (id == TEXT).into())?,
            _ if (COLOR..COLOR + look::COLORS.len() as i32).contains(&id) => restyle(env, &this, "text_color", look::COLORS[(id - COLOR) as usize].into())?,
            _ if (MEDIA..MEDIA + 3).contains(&id) => setup::change(env, &this, "media_button", [0, 88, 87][(id - MEDIA) as usize].into())?,
            _ if (WAKE..WAKE + 3).contains(&id) => setup::change(env, &this, "wake", (id - WAKE).into())?,
            _ if (FOLLOW..FOLLOW + 2).contains(&id) => setup::change(env, &this, "wake_follow", (id > FOLLOW).into())?,
            _ if (VIDEO..VIDEO + 3).contains(&id) => setup::change(env, &this, "video_fps", look::FPS[(id - VIDEO) as usize].into())?,
            _ if (WAY..WAY + 3).contains(&id) => setup::change(env, &this, "way", (id - WAY).into())?,
            _ if (EFFORT..EFFORT + 3).contains(&id) => setup::change(env, &this, "effort", EFFORTS[(id - EFFORT) as usize].into())?,
            _ => {}
        }
        show(env, &this)
    });
}
