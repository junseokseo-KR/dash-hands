//! Read-only Samsung app windows for the Desktop Head Unit.
use super::{Change, Glass, Reader, displays, java, probe, run};
use crate::java::Java;
use jni::{JNIEnv, errors::Result};
use std::{
    thread,
    time::{Duration, Instant},
};

use crate::panel::{App, Command};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc,
};

impl App {
    fn package(&self) -> &'static str {
        match self {
            Self::Calculator => "com.sec.android.app.popupcalculator",
            Self::Clock => "com.sec.android.app.clockpackage",
        }
    }
    pub(crate) fn intent(&self) -> &'static [&'static str] {
        match self {
            Self::Calculator => &["-n", "com.sec.android.app.popupcalculator/.Calculator"],
            Self::Clock => &[
                "-a",
                "android.intent.action.MAIN",
                "-c",
                "android.intent.category.LAUNCHER",
                "-n",
                "com.sec.android.app.clockpackage/.ClockPackage",
            ],
        }
    }
}
const SIZE: (i32, i32) = (540, 900);

fn desktop(dump: &str) -> bool {
    dump.lines()
        .any(|l| l.trim().starts_with("CarInfo: Google,Desktop Head Unit,"))
}

struct Active {
    app: App,
    cancel: mpsc::Sender<()>,
    worker: thread::JoinHandle<()>,
}
static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

pub fn current() -> Option<&'static str> {
    ACTIVE
        .lock()
        .unwrap()
        .as_ref()
        .filter(|a| !a.worker.is_finished())
        .map(|a| match a.app {
            App::Calculator => "계산기",
            App::Clock => "시계",
        })
}

pub fn close() {
    let old = ACTIVE.lock().unwrap().take();
    if let Some(active) = old {
        let _ = active.cancel.send(());
        let _ = active.worker.join();
    }
}

// The session queue serializes commands. A window outlives the opening request so the
// next wake word can close or replace it without holding the microphone open.
pub fn execute(command: Command, stop: &AtomicBool) -> std::result::Result<(), String> {
    close();
    let Command::Open(app) = command else {
        return Ok(());
    };
    if stop.load(Relaxed) {
        return Ok(());
    }
    let (cancel, rx) = mpsc::channel();
    let (notify, ready) = mpsc::channel();
    let worker = thread::spawn(move || {
        let window = Window {
            cancel: rx,
            ready: notify,
            limit: Duration::from_secs(60),
        };
        if let Err(e) = preview(app, &window) {
            let _ = window.ready.send(Err(e));
        }
    });
    *ACTIVE.lock().unwrap() = Some(Active {
        app,
        cancel,
        worker,
    });
    let result = ready
        .recv_timeout(Duration::from_secs(8))
        .unwrap_or(Err("앱 화면 응답이 없어요"));
    if stop.load(Relaxed) || result.is_err() {
        close()
    }
    if stop.load(Relaxed) {
        Ok(())
    } else {
        result.map_err(str::to_owned)
    }
}

struct Window {
    cancel: mpsc::Receiver<()>,
    ready: mpsc::Sender<std::result::Result<(), &'static str>>,
    limit: Duration,
}
pub fn trial(app: App) {
    let (_tx, cancel) = mpsc::channel();
    let (ready, _rx) = mpsc::channel();
    let window = Window {
        cancel,
        ready,
        limit: Duration::from_secs(15),
    };
    if let Err(e) = preview(app, &window) {
        println!("{e}")
    }
}

fn unlocked() -> bool {
    run(&["dumpsys", "window", "policy"])
        .lines()
        .any(|l| l.trim() == "showing=false")
}
fn preview(app: App, window: &Window) -> std::result::Result<(), &'static str> {
    let Some(screen) = probe() else {
        return Err("Android Auto 연결을 확인해 주세요");
    };
    if !desktop(&screen.dump) {
        return Err("앱 창은 PC의 DHU에서만 사용할 수 있어요");
    }
    let reader = Reader::default();
    let (parts, _) = reader.parts(&screen.dump, &reader.displays(&displays()));
    let Some(part) = parts
        .iter()
        .filter(|p| p.name != "GhFacetBar")
        .max_by_key(|p| p.shown.area())
    else {
        return Err("표시할 차량 화면이 없어요");
    };
    let h = (part.shown.bottom - part.shown.top - 16) as f32;
    let w = (part.shown.right - part.shown.left) as f32;
    let scale = (h / SIZE.1 as f32).min(w * 0.44 / SIZE.0 as f32);
    if scale < 0.25 {
        return Err("차량 화면이 너무 작아요");
    }
    let x = (part.shown.right - part.left - 8) as f32 - scale * SIZE.0 as f32;
    let y = (part.shown.top - part.top + 8) as f32 + (h - scale * SIZE.1 as f32) / 2.;
    if !unlocked() {
        return Err("폰 잠금을 먼저 풀어 주세요");
    }
    let pane = Pane {
        window,
        app,
        display: part.display,
        x,
        y,
        scale,
    };
    let result = java::attached("DHU app", |env| pane.open(env, &screen.dump, &reader));
    if result.is_none() {
        return Err("앱 전용 화면을 만들 수 없어요");
    }
    Ok(())
}

struct Pane<'a> {
    window: &'a Window,
    app: App,
    display: i32,
    x: f32,
    y: f32,
    scale: f32,
}

impl Pane<'_> {
    fn open(&self, env: &mut JNIEnv, dump: &str, reader: &Reader) -> Result<()> {
        let context = super::super::context(env)?;
        let manager = env.new_object(
            "android/hardware/display/DisplayManager",
            "(Landroid/content/Context;)V",
            &[(&context).into()],
        )?;
        let name = env.text("Dashhands App")?;
        let glass = Glass::new(env, "Dashhands app preview", self.display, SIZE.0, SIZE.1)?;
        // PRIVATE + OWN_CONTENT_ONLY + DESTROY_CONTENT_ON_REMOVAL. Never mirror the phone.
        let flags = 8 | 256;
        let display=env.call(&manager,"createVirtualDisplay","(Ljava/lang/String;IIILandroid/view/Surface;I)Landroid/hardware/display/VirtualDisplay;",
        &[(&name).into(),SIZE.0.into(),SIZE.1.into(),240.into(),glass.surface.as_obj().into(),flags.into()]);
        let display = match display {
            Ok(v) if !v.is_null() => v,
            other => {
                glass.drop(env);
                return other.map(drop);
            }
        };
        let result = java::check(env, "app preview", |env| {
            let shown = env.call(&display, "getDisplay", "()Landroid/view/Display;", &[])?;
            let id = env.int(&shown, "getDisplayId", "()I", &[])?;
            if id > 0 {
                self.project(env, &glass, id, dump, reader)?
            }
            Ok(())
        });
        let release = env.run(&display, "release", "()V", &[]);
        glass.drop(env);
        if result.is_none() {
            let _ = self.window.ready.send(Err("앱 화면을 열지 못했어요"));
        }
        release
    }

    fn project(
        &self,
        env: &mut JNIEnv,
        glass: &Glass,
        id: i32,
        dump: &str,
        reader: &Reader,
    ) -> Result<()> {
        let dst = id.to_string();
        println!("app display={id}, target={}", self.display);
        let start = std::process::Command::new("am")
            .args([
                "start",
                "--user",
                "0",
                "--display",
                &dst,
                "-f",
                "0x18800000",
            ])
            .args(self.app.intent())
            .output();
        if !matches!(&start,Ok(o) if o.status.success() && !String::from_utf8_lossy(&o.stderr).contains("Error"))
        {
            let _ = self
                .window
                .ready
                .send(Err("삼성 계산기 또는 시계 앱을 실행할 수 없어요"));
            if let Ok(o) = start {
                println!(
                    "Launch failed: {}",
                    String::from_utf8_lossy(&o.stderr)
                        .chars()
                        .take(300)
                        .collect::<String>()
                )
            }
            return Ok(());
        }
        let begin = Instant::now();
        let mut visible = false;
        while begin.elapsed() < self.window.limit {
            let apps = run(&["dumpsys", "activity", "activities"]);
            let section = apps
                .split("Display #")
                .skip(1)
                .find(|s| s.starts_with(&format!("{id} ")))
                .unwrap_or_default();
            let ready = section
                .lines()
                .find(|l| l.contains("* Task{"))
                .is_some_and(|l| {
                    l.contains(self.app.package()) && l.contains("visibleRequested=true")
                })
                && section.contains("reportedDrawn=true");
            if !unlocked()
                || !probe().is_some_and(|p| {
                    desktop(&p.dump) && reader.windows(&p.dump) == reader.windows(dump)
                })
            {
                break;
            }
            if ready && !visible {
                show(env, glass, self.x, self.y, self.scale)?;
                visible = true;
                let _ = self.window.ready.send(Ok(()));
                crate::log("DHU app window opened");
                println!("App reported drawn on display {id}");
            }
            if !ready && (visible || begin.elapsed() > Duration::from_secs(4)) {
                break;
            }
            if !matches!(
                self.window
                    .cancel
                    .recv_timeout(Duration::from_millis(if visible { 800 } else { 120 })),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
        }
        if !visible {
            let _ = self.window.ready.send(Err(
                "앱 화면이 표시되지 않았어요. 잠금과 DHU 연결을 확인하세요",
            ));
        } else {
            crate::log("DHU app window closed");
        }
        Ok(())
    }
}

fn show(env: &mut JNIEnv, glass: &Glass, x: f32, y: f32, scale: f32) -> Result<()> {
    let on = glass.control.as_obj();
    let mut c = Change::new(env)?;
    c.set("setScale", "FF", on, &[scale.into(), scale.into()])?;
    c.place(on, x, y)?;
    c.show(on, true)?;
    c.apply()
}
