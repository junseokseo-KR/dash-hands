//! `cargo x apk` builds the APK without Gradle. `cargo x run <serial>` installs a quick build.

use dex::Class;
use std::{env, fs, io::Write, path::{Path, PathBuf}, process::Command};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const CLASSES: &[Class] = &[
    Class {
        name: "Ldev/dashhands/MediaKeys;", parent: "Ljava/lang/Object;",
        interfaces: &["Landroid/media/session/MediaSessionManager$OnMediaKeyEventDispatchedListener;"],
        methods: &[("onMediaKeyEventDispatched", &["Landroid/view/KeyEvent;", "Ljava/lang/String;", "Landroid/media/session/MediaSession$Token;"], "V")],
    },
    Class { name: "Ldev/dashhands/Shell;", parent: "Ljava/lang/Object;", interfaces: &[], methods: &[("main", &["[Ljava/lang/String;"], "V")] },
    Class {
        name: "Ldev/dashhands/Main;",
        parent: "Landroid/app/Activity;",
        interfaces: &["Landroid/view/View$OnClickListener;", "Landroid/widget/SeekBar$OnSeekBarChangeListener;", "Ljava/lang/Runnable;"],
        methods: &[
            ("onCreate", &["Landroid/os/Bundle;"], "V"),
            ("onResume", &[], "V"),
            ("onPause", &[], "V"),
            ("onDestroy", &[], "V"),
            ("onProgressChanged", &["Landroid/widget/SeekBar;", "I", "Z"], "V"),
            ("onStartTrackingTouch", &["Landroid/widget/SeekBar;"], "V"),
            ("onStopTrackingTouch", &["Landroid/widget/SeekBar;"], "V"),
            ("onRequestPermissionsResult", &["I", "[Ljava/lang/String;", "[I"], "V"),
            ("onClick", &["Landroid/view/View;"], "V"),
            ("run", &[], "V"),
        ],
    },
    Class {
        name: "Ldev/dashhands/Door;",
        parent: "Landroid/content/ContentProvider;",
        interfaces: &[],
        methods: &[
            ("onCreate", &[], "Z"),
            ("call", &["Ljava/lang/String;", "Ljava/lang/String;", "Landroid/os/Bundle;"], "Landroid/os/Bundle;"),
            ("query", &["Landroid/net/Uri;", "[Ljava/lang/String;", "Ljava/lang/String;", "[Ljava/lang/String;", "Ljava/lang/String;"], "Landroid/database/Cursor;"),
            ("getType", &["Landroid/net/Uri;"], "Ljava/lang/String;"),
            ("insert", &["Landroid/net/Uri;", "Landroid/content/ContentValues;"], "Landroid/net/Uri;"),
            ("delete", &["Landroid/net/Uri;", "Ljava/lang/String;", "[Ljava/lang/String;"], "I"),
            ("update", &["Landroid/net/Uri;", "Landroid/content/ContentValues;", "Ljava/lang/String;", "[Ljava/lang/String;"], "I"),
        ],
    },
    Class {
        name: "Ldev/dashhands/Quick;", parent: "Landroid/app/Activity;",
        interfaces: &["Landroid/view/View$OnClickListener;","Landroid/view/View$OnTouchListener;","Landroid/view/ViewTreeObserver$OnGlobalLayoutListener;","Ljava/lang/Runnable;"],
        methods: &[("onCreate", &["Landroid/os/Bundle;"], "V"), ("onPause",&[],"V"), ("onStop",&[],"V"), ("onClick", &["Landroid/view/View;"], "V"),
            ("onTouch", &["Landroid/view/View;", "Landroid/view/MotionEvent;"], "Z"), ("onGlobalLayout",&[],"V"), ("run",&[],"V")],
    },
    Class {
        name: "Ldev/dashhands/Follow;", parent: "Ldev/dashhands/Quick;",
        interfaces: &[], methods: &[],
    },
    Class {
        name: "Ldev/dashhands/Widget;",
        parent: "Landroid/content/BroadcastReceiver;",
        interfaces: &[],
        methods: &[("onReceive", &["Landroid/content/Context;", "Landroid/content/Intent;"], "V")],
    },
    Class {
        name: "Ldev/dashhands/Boot;",
        parent: "Landroid/content/BroadcastReceiver;",
        interfaces: &[],
        methods: &[("onReceive", &["Landroid/content/Context;", "Landroid/content/Intent;"], "V")],
    },
    Class {
        name: "Ldev/dashhands/Keep;",
        parent: "Landroid/app/Service;",
        interfaces: &[],
        methods: &[
            ("onBind", &["Landroid/content/Intent;"], "Landroid/os/IBinder;"),
            ("onStartCommand", &["Landroid/content/Intent;", "I", "I"], "I"),
            ("onDestroy", &[], "V"),
        ],
    },
];

fn run(command: &mut Command) {
    let status = command.status().unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(status.success(), "{command:?} failed");
}

fn newest(dir: PathBuf) -> PathBuf {
    fs::read_dir(&dir).unwrap_or_else(|_| panic!("{} is missing", dir.display())).map(|e| e.unwrap().path()).max().unwrap()
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let sdk = env::var("ANDROID_HOME").map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env::var("LOCALAPPDATA").expect("set ANDROID_HOME")).join("Android/Sdk"));
    let (tools, ndk) = (newest(sdk.join("build-tools")), newest(sdk.join("ndk")));
    let host = newest(ndk.join("toolchains/llvm/prebuilt"));
    let (exe, script, batch) = if cfg!(windows) { (".exe", ".cmd", ".bat") } else { ("", "", "") };

    let profile = if args.first().is_some_and(|a| a == "run") { "quick" } else { "release" };
    let tool = |name: String| host.join("bin").join(name);
    run(Command::new("cargo").current_dir(root)
        .env("CC_aarch64_linux_android", tool(format!("aarch64-linux-android33-clang{script}")))
        .env("AR_aarch64_linux_android", tool(format!("llvm-ar{exe}"))).env("ANDROID_NDK_ROOT", &ndk).args(["build", "--profile", profile, "-p", "dashhands", "--target", "aarch64-linux-android"])
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER", host.join(format!("bin/aarch64-linux-android33-clang{script}")))
        .env("CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS", "-Clink-arg=-Wl,-z,max-page-size=16384"));

    let out = root.join("target/apk");
    fs::create_dir_all(&out).unwrap();
    let (raw, aligned, apk) = (out.join("raw.apk"), out.join("aligned.apk"), out.join("dashhands.apk"));
    let res = out.join("res.zip");
    run(Command::new(tools.join(format!("aapt2{exe}"))).arg("compile").arg("--dir").arg(root.join("app/res")).arg("-o").arg(&res));
    run(Command::new(tools.join(format!("aapt2{exe}"))).arg("link").arg(&res).arg("-o").arg(&raw)
        .arg("-I").arg(newest(sdk.join("platforms")).join("android.jar")).arg("--manifest").arg(root.join("app/AndroidManifest.xml")));
    let classes = dex::build("dashhands", CLASSES);
    fs::write(out.join("classes.dex"), &classes).unwrap();
    let mut zip = ZipWriter::new_append(fs::File::options().read(true).write(true).open(&raw).unwrap()).unwrap();
    let kws = root.join("app/kws");
    let bridge = out.join("libhands-wake.so");
    run(Command::new(tool(format!("aarch64-linux-android33-clang{script}")))
        .args(["-O2", "-fPIC", "-shared", "-Wl,-z,max-page-size=16384", "-Wl,--no-undefined"])
        .arg(kws.join("wake.c")).arg("-L").arg(&kws).arg("-lsherpa-onnx-c-api").arg("-o").arg(&bridge));
    for name in ["libc++_shared.so", "libonnxruntime.so", "libsherpa-onnx-c-api.so", "libhands-wake.so",
                 "APACHE-2.0.txt", "ONNXRuntime.txt", "LLVM.txt", "NOTICE.txt"] {
        let dir = if name.ends_with(".so") { "lib/arm64-v8a" } else { "assets/licenses" };
        zip.start_file(format!("{dir}/{name}"), SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
        let path = if name == "libhands-wake.so" { bridge.clone() } else { kws.join(name) };
        std::io::copy(&mut fs::File::open(path).unwrap(), &mut zip).unwrap();
    }
    let library = fs::read(root.join("target/aarch64-linux-android").join(profile).join("libdashhands.so")).unwrap();
    for (name, bytes) in [("classes.dex", classes), ("lib/arm64-v8a/libdashhands.so", library)] {
        zip.start_file(name, SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).unwrap();
        zip.write_all(&bytes).unwrap();
    }
    zip.finish().unwrap();
    run(Command::new(tools.join(format!("zipalign{exe}"))).args(["-f", "-P", "16", "4"]).arg(&raw).arg(&aligned));
    let home = env::var("USERPROFILE").or_else(|_| env::var("HOME")).unwrap();
    run(Command::new(tools.join(format!("apksigner{batch}"))).arg("sign").arg("--ks").arg(Path::new(&home).join(".android/debug.keystore"))
        .args(["--ks-pass", "pass:android", "--out"]).arg(&apk).arg(&aligned));
    println!("{} ({} KB)", apk.display(), fs::metadata(&apk).unwrap().len() / 1024);

    if args.first().is_some_and(|a| a == "run") {
        run(Command::new("adb").args(["-s", args.get(1).expect("device serial"), "install", "-r"]).arg(&apk));
    }
}
