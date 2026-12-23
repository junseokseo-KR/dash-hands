//! Local-only standby. The detector owns the microphone exclusively and
//! releases it before requesting a normal, fresh voice session.
use super::{Hub, car, hub, media::Mic, spotter::Spotter, start_session};
use crate::target::Target;
use crate::wake::Mode;

use std::{
    sync::atomic::Ordering::Relaxed,
    thread,
    time::{Duration, Instant},
};

pub static CAPTURE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Default)]
pub struct State {
    pub mode: Mode,
    pub epoch: u64,
    pub auto: bool,
    pub following: bool,
    pub phone: bool,
    phone_ready: bool,
    pub hits: u32,
    pub note: &'static str,
    seen: Option<Instant>,
}

impl State {
    pub fn retarget(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.seen = None;
        self.phone_ready = false;
    }
    pub fn configure(&mut self, mode: Mode) {
        if self.mode != mode {
            self.mode = mode;
            self.epoch = self.epoch.wrapping_add(1);
            self.hits = 0;
            self.note = "";
            self.seen = None;
        }
    }
    fn connected(&self) -> bool {
        self.seen
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    }
}

fn permitted(h: &Hub) -> bool {
    !h.dictation.active()
        && h.wake.connected()
        && if h.wake.phone_ready {
            h.wake.phone && h.login.is_some() && h.session.is_none()
        } else {
            h.wake.mode.allowed(h.login.is_some(), h.session.is_some())
        }
}

pub fn start() {
    thread::spawn(|| {
        let mut last = None;
        let mut interval = Duration::ZERO;
        loop {
            let current = hub(|h| {
                (
                    h.wake.mode,
                    h.wake.epoch,
                    h.login.is_some(),
                    h.session.is_some(),
                    h.wake.auto,
                    h.wake.phone,
                )
            });
            let (mode, epoch, login, busy, auto, phone) = current;
            if (auto || mode.allowed(login, busy) || (phone && login && !busy))
                && last.is_none_or(|(old, at): (_, Instant)| {
                    old != current || at.elapsed() >= interval
                })
            {
                let target = hub(|h| Target::from(&h.settings));
                let car = car::probe();
                let phone_ready =
                    phone && login && !busy && !target.car(car.is_some()) && car::phone::unlocked();
                let connected =
                    (auto || target.car(car.is_some())) && car.is_some_and(|p| p.can_listen());
                interval = Duration::from_secs(if phone_ready {
                    1
                } else if connected || phone {
                    2
                } else {
                    8
                });
                hub(|h| {
                    if h.wake.epoch != epoch {
                        return;
                    }
                    h.wake.phone_ready = phone_ready;
                    h.wake.seen = (connected || phone_ready).then(Instant::now);
                    if !connected && auto && h.wake.auto {
                        if let Some(stop) = &h.session {
                            stop.store(true, Relaxed)
                        }
                    }
                });
                last = Some((current, Instant::now()));
            } else if busy && !auto {
                hub(|h| h.wake.seen = None);
                last = None;
            }
            thread::sleep(Duration::from_millis(if mode == Mode::Off && !phone {
                1500
            } else {
                500
            }));
        }
    });
    thread::spawn(worker);
}

fn worker() {
    loop {
        let Some((mode, epoch, phone)) = hub(|h| {
            if !permitted(h) {
                h.wake.note = if h.wake.mode == Mode::Off {
                    ""
                } else if h.session.is_some() {
                    "AI 사용 중 · 호출 대기 일시 중지"
                } else if (h.wake.mode == Mode::Live || h.wake.phone) && h.login.is_none() {
                    "ChatGPT 로그인이 필요합니다"
                } else {
                    "Android Auto 연결 대기 중"
                };
                return None;
            }
            h.wake.note = "호출어 준비 중…";
            Some((h.wake.mode, h.wake.epoch, h.wake.phone_ready))
        }) else {
            thread::sleep(Duration::from_millis(600));
            continue;
        };
        let active =
            || hub(|h| permitted(h) && h.wake.epoch == epoch && h.wake.phone_ready == phone);
        let Some(mut model) = Spotter::new() else {
            hub(|h| h.wake.note = "호출어 모델을 열 수 없습니다");
            thread::sleep(Duration::from_secs(10));
            continue;
        };
        let capture = CAPTURE.lock().unwrap();
        if !active() {
            continue;
        }
        let Ok(mic) = Mic::open() else {
            drop(capture);
            hub(|h| h.wake.note = "마이크 연결 재시도 중");
            thread::sleep(Duration::from_secs(3));
            continue;
        };
        hub(|h| h.wake.note = "“핸즈” 대기 중");
        let mut pcm = [0; 960];
        let mut zeros = 0;
        let mut hit = false;
        let mut last_hit: Option<Instant> = None;
        while active() {
            if mic.read(&mut pcm).is_err() {
                break;
            }
            if pcm.iter().all(|&x| x == 0) {
                zeros += 1
            } else {
                zeros = 0
            }
            if zeros >= 150 {
                break;
            }
            match model.feed(&pcm) {
                Some(false) => continue,
                Some(true) => (),
                None => break,
            }
            if last_hit.is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
                continue;
            }
            last_hit = Some(Instant::now());
            if !hub(|h| {
                if !permitted(h) || h.wake.epoch != epoch || h.wake.phone_ready != phone {
                    return false;
                }
                h.wake.hits = h.wake.hits.saturating_add(1);
                true
            }) {
                break;
            }
            if phone || mode == Mode::Live {
                hit = true;
                break;
            }
        }
        drop(mic);
        drop(capture);
        drop(model);
        if hit {
            let started = Instant::now();
            if phone {
                if !hub(|h| Target::from(&h.settings)).car(car::probe().is_some()) {
                    super::phone_request(String::new(), Some(epoch), None);
                }
            } else if let Some(probe) = car::probe().filter(|p| p.can_listen()) {
                start_session(String::new(), Some(probe), started, Some(epoch));
            }
            thread::sleep(Duration::from_secs(2));
        } else if active() {
            hub(|h| h.wake.note = "마이크 입력 재시도 중");
            thread::sleep(Duration::from_secs(3));
        }
    }
}
