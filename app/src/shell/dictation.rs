//! Local widget dictation only. The app decides whether to submit the transcript.
mod state;
use super::{
    car, hub,
    listener::CAPTURE,
    media::{BLOCK, Mic},
    spotter::Recognizer,
};
use serde_json::{Value, json};
use state::Phase;
pub(super) use state::Slot;
use std::{
    sync::{OnceLock, mpsc},
    thread,
    time::{Duration, Instant},
};

fn reply(phase: &Phase) -> Value {
    let (name, level, text, error) = match phase {
        Phase::Preparing => ("preparing", 0., "", ""),
        Phase::Listening(level, preview) => ("listening", *level, preview.as_str(), ""),
        Phase::Done(text) => ("done", 0., text.as_str(), ""),
        Phase::Error(error) => ("error", 0., "", *error),
        Phase::Cancelled => ("cancelled", 0., "", ""),
    };
    json!({"phase":name,"level":level,"text":text,"error":error})
}

pub(super) fn answer(op: &str, id: &str) -> Value {
    if id.trim().is_empty() || id.len() > 128 {
        return reply(&Phase::Error("음성 입력 ID를 확인해 주세요."));
    }
    let mut start = false;
    let response = hub(|h| {
        let slot = &mut h.dictation;
        match op {
            "cancel_dictation" => slot.cancel(id),
            "dictate" => {
                if h.session.is_some() {
                    return reply(&Phase::Error("핸즈가 이미 실행 중입니다."));
                }
                start = slot.start(id);
            }
            _ => (),
        }
        reply(slot.poll(id))
    });
    if start {
        static JOBS: OnceLock<mpsc::Sender<String>> = OnceLock::new();
        let jobs = JOBS.get_or_init(|| {
            let (tx, rx) = mpsc::channel();
            thread::spawn(move || run_jobs(rx));
            tx
        });
        let _ = jobs.send(id.to_owned());
    }
    response
}

fn active(id: &str) -> bool {
    hub(|h| h.dictation.owns(id) && h.dictation.active())
}

/// On-device smoke test. Uses silence and an isolated loopback echo server,
/// never the microphone, the live helper or an AI session.
pub(super) fn check() {
    use crate::link;
    use std::net::TcpListener;
    let mut cache = None;
    for i in 0..4 {
        let start = Instant::now();
        let mut model = Recognizer::resume(&mut cache).expect("load model");
        let elapsed = start.elapsed();
        assert!(model.preview().is_empty());
        for _ in 0..20 {
            assert!(model.feed(&[0; BLOCK]).unwrap().is_none());
        }
        cache = Some(model.park());
        println!("model {i} ready in {} us", elapsed.as_micros());
    }
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let key = rand::random::<link::Secret>();
    let echo = thread::spawn(move || {
        for _ in 0..2 {
            let (socket, _) = server.accept().unwrap();
            link::answer(socket, &key, |q| {
                let phase = match q["do"].as_str().unwrap() {
                    "dictate" => "preparing",
                    "cancel_dictation" => "cancelled",
                    _ if q["n"] == 100 => "done",
                    _ => "listening",
                };
                json!({"phase": phase, "n":q["n"]})
            })
            .unwrap();
        }
    });
    for cancel in [true, false] {
        let mut client = link::Connection::connect(port, key).unwrap();
        let mut call = |op, n| {
            client
                .request(&json!({"do":op,"n":n,"reuse":true}))
                .unwrap()
        };
        assert_eq!(call("dictate", 0)["phase"], "preparing");
        if cancel {
            assert_eq!(call("cancel_dictation", 1)["phase"], "cancelled");
        } else {
            for n in 1..=100 {
                let reply = call("dictation", n);
                assert_eq!(reply["n"], n);
                assert_eq!(reply["phase"], if n == 100 { "done" } else { "listening" });
            }
        }
    }
    echo.join().unwrap();
    println!("pocket-check ok: 103 requests, 2 connections, cancel and done");
}

// Keep the native recognizer on its owning thread. A new job wakes the
// worker immediately, even while the previous result awaits cancellation.
fn run_jobs(rx: mpsc::Receiver<String>) {
    let mut cache = None;
    let mut next = rx.recv().ok();
    while let Some(id) = next.take() {
        worker(&id, &mut cache);
        let idle = Instant::now();
        while hub(|h| {
            h.dictation.expire();
            h.dictation.owns(&id)
        }) {
            if let Ok(job) = rx.recv_timeout(Duration::from_millis(200)) {
                next = Some(job);
                break;
            }
        }
        if next.is_none() && cache.is_some() {
            next = rx
                .recv_timeout(Duration::from_secs(45).saturating_sub(idle.elapsed()))
                .ok();
        }
        if next.is_none() {
            cache = None;
            next = rx.recv().ok();
        }
    }
}

fn worker(id: &str, cache: &mut Option<Recognizer>) {
    if !active(id) {
        return;
    }
    if !car::phone::unlocked() {
        hub(|h| {
            h.dictation
                .publish(id, Phase::Error("폰 잠금을 먼저 풀어 주세요."))
        });
    } else {
        thread::scope(|scope| {
            // Keep shell queries off the 20 ms audio path.
            let guard = scope.spawn(|| {
                while active(id) {
                    thread::park_timeout(Duration::from_millis(300));
                    if active(id) && !car::phone::unlocked() {
                        hub(|h| h.dictation.cancel(id));
                        break;
                    }
                }
            });
            let result = listen(id, cache);
            if active(id) && !car::phone::unlocked() {
                hub(|h| h.dictation.cancel(id));
            } else {
                hub(|h| h.dictation.publish(id, result));
            }
            guard.thread().unpark();
        });
    }
}

fn read_block(mic: &Mic) -> Result<[i16; BLOCK], Phase> {
    let mut pcm = [0; BLOCK];
    for attempt in 0..4 {
        match mic.read(&mut pcm) {
            Ok(()) => return Ok(pcm),
            Err(0) if attempt < 3 => continue,
            _ => return Err(Phase::Error("마이크 입력이 끊겼어요.")),
        }
    }
    unreachable!()
}

fn level(pcm: &[i16; BLOCK]) -> f32 {
    let rms = (pcm.iter().map(|&x| (x as f32).powi(2)).sum::<f32>() / BLOCK as f32).sqrt();
    (rms / 4000.).min(1.)
}

// Keep the recognizer on its creating thread. Hand the live mic back with
// the first blocks in order, then resume ordinary synchronous reads.
fn start_mic(
    id: &str,
    ready: std::sync::mpsc::Receiver<()>,
) -> Result<(Mic, Vec<[i16; BLOCK]>), Phase> {
    if !active(id) {
        return Err(Phase::Cancelled);
    }
    let mic = Mic::open().map_err(|_| Phase::Error("마이크 연결에 실패했어요."))?;
    let mut early = Vec::new();
    while active(id) {
        let pcm = read_block(&mic)?;
        if !hub(|h| {
            h.dictation
                .publish(id, Phase::Listening(level(&pcm), String::new()))
        }) {
            return Err(Phase::Cancelled);
        }
        early.push(pcm);
        match ready.try_recv() {
            Ok(()) => return Ok((mic, early)),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err(Phase::Cancelled),
            // 200 x 20 ms covers slow cold starts. Never submit truncated speech.
            Err(_) if early.len() >= 200 => {
                return Err(Phase::Error(
                    "음성 인식 준비가 지연됐어요. 다시 말해 주세요.",
                ));
            }
            Err(_) => (),
        }
    }
    Err(Phase::Cancelled)
}

fn listen(id: &str, cache: &mut Option<Recognizer>) -> Phase {
    let _capture = CAPTURE.lock().unwrap();
    if !active(id) {
        return Phase::Cancelled;
    }
    let (tx, rx) = mpsc::channel();
    let (decoder, input) = if cache.is_some() {
        // A new stream on a warm model takes less than a millisecond.
        // No need to start another capture thread on this path.
        let decoder = Recognizer::resume(cache);
        if decoder.is_none() {
            return Phase::Error("한국어 음성 인식을 준비하지 못했어요.");
        }
        let _ = tx.send(());
        (decoder, start_mic(id, rx))
    } else {
        thread::scope(|scope| {
            let audio = scope.spawn(move || start_mic(id, rx));
            let decoder = Recognizer::resume(cache);
            if decoder.is_some() {
                let _ = tx.send(());
            }
            drop(tx);
            (decoder, audio.join().unwrap())
        })
    };
    let Some(mut decoder) = decoder else {
        return Phase::Error("한국어 음성 인식을 준비하지 못했어요.");
    };
    if !active(id) {
        *cache = Some(decoder.park());
        return Phase::Cancelled;
    }
    let (mic, early) = match input {
        Ok(input) => input,
        Err(error) => {
            *cache = Some(decoder.park());
            return error;
        }
    };
    let result = decode(id, &mut decoder, mic, early);
    if !matches!(result, Phase::Error(_)) {
        *cache = Some(decoder.park());
    }
    result
}

fn decode(id: &str, decoder: &mut Recognizer, mic: Mic, early: Vec<[i16; BLOCK]>) -> Phase {
    let mut buffered = early.into_iter();
    let mut meter = 0.0f32;
    let mut preview = String::new();
    let mut blocks = 0;
    let started = Instant::now();
    while active(id) && started.elapsed() < Duration::from_secs(25) {
        let pcm = match buffered.next().map_or_else(|| read_block(&mic), Ok) {
            Ok(pcm) => pcm,
            Err(error) => return error,
        };
        meter = (meter * 0.75).max(level(&pcm));
        match decoder.feed(&pcm) {
            Ok(None) => (),
            Ok(Some(text)) if text.trim().is_empty() => preview.clear(),
            Ok(Some(text)) if !text.trim().is_empty() => return Phase::Done(text),
            _ => return Phase::Error("말씀을 인식하지 못했어요."),
        }
        blocks += 1;
        if blocks % 6 == 0 {
            preview = decoder.preview()
        }
        if !hub(|h| {
            h.dictation
                .publish(id, Phase::Listening(meter, preview.clone()))
        }) {
            return Phase::Cancelled;
        }
    }
    Phase::Error("음성 입력 시간이 지났어요.")
}
