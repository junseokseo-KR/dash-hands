//! Asks Skydive to press a button on a made-up screen. Needs ffmpeg. Nothing on this computer is shown or touched.

use serde_json::Value;
use skydive::{Result, login::Login, session::{self, Options, Outcome, Screen}};
use std::{env, fs, path::PathBuf, process::Command, time::{Duration, Instant}};

/// Three seconds of a still screen, one entry per picture.
fn film(opened: bool) -> Result<Vec<Vec<u8>>> {
    let text = |t: &str, x: u32, y: u32, size: u32| format!("drawtext=fontfile='C\\:/Windows/Fonts/malgunbd.ttf':text='{t}':x={x}:y={y}:fontsize={size}:fontcolor=white");
    let mut draw = Vec::new();
    if opened { draw.push(text("지도가 열렸습니다", 280, 230, 48)) } else {
        for (i, (name, color)) in [("음악", "0xd0455f"), ("지도", "0x2f7f4f"), ("전화", "0x3f63c8")].iter().enumerate() {
            let x = 60 + 300 * i as u32;
            draw.push(format!("drawbox=x={x}:y=190:w=240:h=160:color={color}:t=fill"));
            draw.push(text(name, x + 75, 245, 44));
        }
    }
    let out = Command::new("ffmpeg").args(["-loglevel", "error", "-f", "lavfi", "-i", "color=0x20242c:s=960x540:r=10:d=3", "-vf", &draw.join(","),
        "-c:v", "libx264", "-profile:v", "baseline", "-pix_fmt", "yuv420p", "-level", "3.1", "-g", "10", "-bf", "0", "-b:v", "1M",
        "-x264-params", "aud=1:repeat-headers=1:slices=1", "-f", "h264", "-"]).output()?;
    if !out.status.success() { return Err(String::from_utf8_lossy(&out.stderr).into_owned().into()) }
    let marks: Vec<usize> = out.stdout.windows(5).enumerate().filter(|(_, w)| **w == [0, 0, 0, 1, 9]).map(|(i, _)| i).chain([out.stdout.len()]).collect();
    Ok(marks.windows(2).map(|w| out.stdout[w[0]..w[1]].to_vec()).collect())
}

struct Fake { closed: Vec<Vec<u8>>, opened: Vec<Vec<u8>>, at: usize, next: Instant, start: Instant, cursor: (i64, i64), hit: Option<Instant>, stamps: usize }

impl Screen for Fake {
    fn picture(&mut self) -> Option<Vec<u8>> {
        if Instant::now() < self.next { return None }
        self.next = Instant::now() + Duration::from_millis(100);
        self.at += 1;
        let film = if self.hit.is_some() { &self.opened } else { &self.closed };
        Some(film[self.at % film.len()].clone())
    }
    fn act(&mut self, command: &Value, stamp: Option<u64>) -> Outcome {
        println!("{:>5} ms  {command}", self.start.elapsed().as_millis());
        self.stamps += stamp.is_some() as usize;
        let axis = |v: &Value, from: i64| v["absolute"].as_i64().or(v["relative"].as_i64().map(|d| d + from)).unwrap_or(from);
        match command["type"].as_str() {
            Some("computer.move") => self.cursor = (axis(&command["x"], self.cursor.0), axis(&command["y"], self.cursor.1)),
            Some("computer.click") => {
                let inside = (360..600).contains(&self.cursor.0) && (190..350).contains(&self.cursor.1);
                println!("          pressed {:?}: {}", self.cursor, if inside { "the map button" } else { "not the map button" });
                // Start the new screen on a complete picture.
                if inside && self.hit.is_none() { self.hit = Some(Instant::now()); self.at = self.opened.len() - 1 }
            }
            _ => {}
        }
        Outcome::Done
    }
    fn say(&mut self, text: &str) { println!("          says: {text}") }
    fn done(&mut self) -> bool { self.start.elapsed().as_secs() > 45 || self.hit.is_some_and(|h| h.elapsed().as_secs() > 6) }
}

#[cfg(windows)]
fn guard(data: &[u8], lock: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    use std::ptr::{null, null_mut};
    unsafe {
        let ok = if lock { CryptProtectData(&input, null(), null(), null(), null(), 0, &mut out) }
            else { CryptUnprotectData(&input, null_mut(), null(), null(), null(), 0, &mut out) };
        if ok == 0 { return None }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData as _);
        Some(bytes)
    }
}

fn login() -> Result<Login> {
    let file = PathBuf::from(env::var("LOCALAPPDATA")?).join("Dashhands/login");
    let old = fs::read(&file).ok().and_then(|b| guard(&b, false)).and_then(|b| Login::load(&b));
    if let Some(login) = old.as_ref().filter(|l| l.fresh()) { return Ok(login.clone()) }
    let login = match old.map(|l| l.refreshed()) {
        Some(Ok(login)) => login,
        _ => {
            println!("Sign in with ChatGPT in the browser.");
            Login::browser(|url| Ok(drop(Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).spawn()?)), None, || ())?
        }
    };
    fs::create_dir_all(file.parent().unwrap())?;
    fs::write(&file, guard(&login.save(), true).ok_or("could not protect the sign-in")?)?;
    Ok(login)
}

fn main() -> Result<()> {
    let (closed, opened) = (film(false)?, film(true)?);
    println!("{} + {} pictures ready", closed.len(), opened.len());
    if env::args().any(|a| a == "film") { return Ok(()) }
    let login = login()?;
    println!("signed in");
    let now = Instant::now();
    let mut screen = Fake { closed, opened, at: 29, next: now, start: now, cursor: (480, 500), hit: None, stamps: 0 };
    let end = session::run(Options { login: &login, effort: "low", guide: "", task: "화면에서 지도 버튼을 한 번 눌러 줘." }, &mut screen);
    println!("{}, {} commands named their picture", if screen.hit.is_some() { "PASS" } else { "FAIL" }, screen.stamps);
    end
}
