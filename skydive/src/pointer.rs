//! Turns Skydive's desktop commands into touches. An action spends the picture it was based on:
//! whatever comes next must be based on a picture taken afterwards.

use crate::session::Outcome;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Touch { Down, Move, Up, Cancel }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key { Back, Up, Down, Left, Right, Enter, Tab }

pub trait Device {
    fn touch(&mut self, kind: Touch, x: f32, y: f32) -> bool;
    fn key(&mut self, key: Key) -> bool;
    /// Shows all apps.
    fn home(&mut self) -> bool;
    /// Sends the visible cursor somewhere.
    fn aim(&mut self, x: f32, y: f32);
    /// How long the visible cursor still needs to get there.
    fn travel(&self) -> Duration;
}

const HOLD: Duration = Duration::from_secs(10);
const DOUBLE: Duration = Duration::from_millis(220);
const MOVE_INTERVAL: Duration = Duration::from_millis(14);
const STEPS: u32 = 14;

enum Gesture {
    Click { duration: Duration, remember: bool },
    Scroll { from: (f32, f32), by: (f32, f32), step: u32 },
}

/// Talk keeps the same command at the front of its queue until the finger lifts.
struct Pending {
    stamp: u64,
    started: Instant,
    point: (f32, f32),
    gesture: Gesture,
}

pub struct Pointer {
    size: (i64, i64),
    at: Option<(i64, i64)>,
    /// Commands about pictures before this one are too late. None until there is a new picture.
    oldest: Option<u64>,
    drag: Option<(u64, Instant)>,
    tap: Option<(u64, Instant)>,
    pending: Option<Pending>,
}

impl Pointer {
    pub fn new(width: i64, height: i64) -> Pointer { Pointer { size: (width, height), at: None, oldest: None, drag: None, tap: None, pending: None } }

    /// A picture taken after the last action has gone out.
    pub fn seen(&mut self, stamp: u64) { if self.pending.is_none() { self.oldest.get_or_insert(stamp); } }
    pub fn blind(&self) -> bool { self.oldest.is_none() }

    /// The screen has changed by itself, or a person has taken over.
    pub fn interrupt(&mut self, device: &mut dyn Device) {
        if let Some(Pending { point: (x, y), .. }) = self.pending.take() { device.touch(Touch::Cancel, x, y); }
        if self.drag.take().is_some() { let (x, y) = self.place(); device.touch(Touch::Cancel, x, y); }
        (self.at, self.oldest, self.tap) = (None, None, None);
    }

    /// Call regularly, so that a forgotten finger is lifted.
    pub fn tick(&mut self, device: &mut dyn Device) {
        if self.drag.is_some_and(|(_, at)| at.elapsed() > HOLD) || self.pending.as_ref().is_some_and(|p| p.started.elapsed() > HOLD) {
            self.interrupt(device)
        }
    }

    fn start(&mut self, stamp: u64, point: (f32, f32), gesture: Gesture, device: &mut dyn Device) -> Outcome {
        self.oldest = None;
        let delay = match gesture { Gesture::Click { duration, .. } => duration, Gesture::Scroll { .. } => MOVE_INTERVAL };
        if !device.touch(Touch::Down, point.0, point.1) {
            device.touch(Touch::Cancel, point.0, point.1);
            return Outcome::Skipped
        }
        self.pending = Some(Pending { stamp, started: Instant::now(), point, gesture });
        Outcome::Later(delay)
    }

    fn advance(&mut self, now: Instant, device: &mut dyn Device) -> Outcome {
        let p = self.pending.as_mut().unwrap();
        let elapsed = now.duration_since(p.started);
        let remember = match &mut p.gesture {
            Gesture::Click { duration, remember } => {
                if elapsed < *duration { return Outcome::Later(*duration - elapsed) }
                *remember
            }
            Gesture::Scroll { from, by, step } => {
                // When UDP processing runs late, move to the current point instead
                // of queuing a burst of obsolete moves or stretching the gesture.
                let due = (elapsed.as_millis() / MOVE_INTERVAL.as_millis()).min(STEPS as u128) as u32;
                if due > *step {
                    *step = due;
                    let fraction = due as f32 / STEPS as f32;
                    p.point = (from.0 + by.0 * fraction, from.1 + by.1 * fraction);
                    if !device.touch(Touch::Move, p.point.0, p.point.1) {
                        self.interrupt(device);
                        return Outcome::Skipped
                    }
                }
                if due < STEPS { return Outcome::Later(MOVE_INTERVAL * (due + 1) - elapsed) }
                false
            }
        };
        let Pending { stamp, point: (x, y), .. } = self.pending.take().unwrap();
        if !device.touch(Touch::Up, x, y) { return Outcome::Skipped }
        if remember { self.tap = Some((stamp, Instant::now())) }
        Outcome::Done
    }

    fn place(&self) -> (f32, f32) { self.at.map_or((0., 0.), |(x, y)| (x as f32, y as f32)) }

    pub fn act(&mut self, command: &Value, stamp: Option<u64>, device: &mut dyn Device) -> Outcome {
        let kind = command["type"].as_str().unwrap_or("");
        if let Some(p) = &self.pending {
            if stamp == Some(p.stamp) && matches!((&p.gesture, kind),
                (Gesture::Click { .. }, "computer.click") | (Gesture::Scroll { .. }, "computer.scroll")) {
                return self.advance(Instant::now(), device)
            }
            self.interrupt(device);
            return Outcome::Skipped
        }
        if kind == "computer.sleep" {
            return match command["ms"].as_u64() { Some(ms) if ms < HOLD.as_millis() as u64 => Outcome::Wait(Duration::from_millis(ms)), _ => Outcome::Invalid };
        }
        let Some(stamp) = stamp else { return Outcome::Skipped };
        let holding = self.drag.is_some_and(|(s, _)| s == stamp);
        let second = kind == "computer.click" && self.tap.take().is_some_and(|(s, at)| s == stamp && at.elapsed() < DOUBLE);
        if !holding && !second && self.oldest.is_none_or(|oldest| stamp < oldest) {
            self.interrupt(device);
            return Outcome::Skipped;
        }
        if self.drag.is_some() && !matches!(kind, "computer.move" | "computer.release") { self.interrupt(device); return Outcome::Invalid }
        // The finger comes down where the driver sees the cursor.
        if !matches!(kind, "computer.move" | "computer.label") && !device.travel().is_zero() { return Outcome::Later(device.travel()) }
        let ok = |ok: bool| if ok { Outcome::Done } else { Outcome::Skipped };
        match kind {
            "computer.move" => {
                let axis = |v: &Value, from: Option<i64>, size: i64| v["absolute"].as_i64().or_else(|| Some(from? + v["relative"].as_i64()?)).filter(|v| (0..size).contains(v));
                let (Some(x), Some(y)) = (axis(&command["x"], self.at.map(|a| a.0), self.size.0), axis(&command["y"], self.at.map(|a| a.1), self.size.1))
                    else { return Outcome::Invalid };
                self.at = Some((x, y));
                device.aim(x as f32, y as f32);
                ok(self.drag.is_none() || device.touch(Touch::Move, x as f32, y as f32))
            }
            "computer.click" => {
                let (Some(_), Some(button @ ("left" | "right"))) = (self.at, command["button"].as_str()) else { return Outcome::Invalid };
                let duration = Duration::from_millis(if button == "right" { 600 } else { 45 });
                self.start(stamp, self.place(), Gesture::Click { duration, remember: button == "left" && !second }, device)
            }
            "computer.drag" => {
                if self.at.is_none() || command["button"] != "left" || !command["x"].is_null() { return Outcome::Invalid }
                self.drag = Some((stamp, Instant::now()));
                let (x, y) = self.place();
                ok(device.touch(Touch::Down, x, y))
            }
            "computer.release" => {
                if self.drag.take().is_none() { return Outcome::Skipped }
                let (x, y) = self.place();
                self.oldest = None;
                ok(device.touch(Touch::Up, x, y))
            }
            "computer.scroll" => {
                let (Some(dx), Some(dy)) = (command["dx"].as_i64(), command["dy"].as_i64()) else { return Outcome::Invalid };
                if dx == 0 && dy == 0 { return Outcome::Done }
                let (w, h) = self.size;
                let scale = (dx.abs() as f32 / (w - 1) as f32).max(dy.abs() as f32 / (h - 1) as f32).max(1.);
                let (dx, dy) = ((dx as f32 / scale) as i64, (dy as f32 / scale) as i64);
                let (x, y) = self.at.unwrap_or((w / 2, h / 2));
                // The whole swipe has to stay on the screen.
                let start = |p: i64, d: i64, size: i64| p.min(size - 1 - d).max(-d).max(0) as f32;
                let (x, y) = (start(x, dx, w), start(y, dy, h));
                self.start(stamp, (x, y), Gesture::Scroll { from: (x, y), by: (dx as f32, dy as f32), step: 0 }, device)
            }
            "computer.hotkey" if command["name"] == "spotlight" => { self.oldest = None; ok(device.home()) }
            "computer.press" | "computer.hotkey" => {
                let name = command["key"].as_str().or(command["name"].as_str()).unwrap_or("").to_lowercase();
                let key = match name.trim_start_matches("arrow").trim_start_matches('_') {
                    "back" | "esc" | "escape" | "browser_back" | "browserback" | "alt+left" => Key::Back,
                    "up" => Key::Up, "down" => Key::Down, "left" => Key::Left, "right" => Key::Right,
                    "enter" | "return" => Key::Enter, "tab" => Key::Tab,
                    _ => return Outcome::Invalid,
                };
                self.oldest = None;
                ok(device.key(key))
            }
            // Android Auto takes text only from its own keyboard, which can be pressed like anything else.
            _ => Outcome::Invalid,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[derive(Default)] struct Log { did: Vec<String>, late: bool }
    impl Device for Log {
        fn touch(&mut self, kind: Touch, x: f32, y: f32) -> bool { self.did.push(format!("{kind:?} {x},{y}")); true }
        fn key(&mut self, key: Key) -> bool { self.did.push(format!("{key:?}")); true }
        fn home(&mut self) -> bool { self.did.push("home".into()); true }
        fn aim(&mut self, _: f32, _: f32) {}
        fn travel(&self) -> Duration { Duration::from_millis(self.late as u64 * 50) }
    }
    fn to(x: i64, y: i64) -> Value { json!({"type": "computer.move", "x": {"absolute": x}, "y": {"absolute": y}}) }
    fn click() -> Value { json!({"type": "computer.click", "button": "left"}) }

    #[test] fn a_click_spends_its_picture() {
        let (mut p, mut log) = (Pointer::new(800, 480), Log::default());
        assert_eq!(p.act(&to(5, 6), Some(10), &mut log), Outcome::Skipped);
        p.seen(10);
        assert_eq!(p.act(&to(5, 6), Some(10), &mut log), Outcome::Done);
        log.late = true;
        assert!(matches!(p.act(&click(), Some(10), &mut log), Outcome::Later(_)));
        log.late = false;
        let delay = Duration::from_millis(45);
        assert_eq!(p.act(&click(), Some(10), &mut log), Outcome::Later(delay));
        assert_eq!(log.did, ["Down 5,6"]);
        let started = p.pending.as_ref().unwrap().started;
        p.seen(11);
        assert!(p.blind());
        assert_eq!(p.advance(started + delay, &mut log), Outcome::Done);
        assert_eq!(log.did, ["Down 5,6", "Up 5,6"]);
        // Right away it is a double tap, but never a third one.
        assert_eq!(p.act(&click(), Some(10), &mut log), Outcome::Later(delay));
        let started = p.pending.as_ref().unwrap().started;
        assert_eq!(p.advance(started + delay, &mut log), Outcome::Done);
        assert_eq!(p.act(&click(), Some(10), &mut log), Outcome::Skipped);
        p.seen(20);
        assert_eq!(p.act(&to(9, 9), Some(19), &mut log), Outcome::Skipped);
        assert_eq!(p.act(&to(900, 9), Some(20), &mut log), Outcome::Skipped, "an old picture blinds until the next");
        p.seen(30);
        assert_eq!(p.act(&to(900, 9), Some(30), &mut log), Outcome::Invalid);
    }
    #[test] fn a_drag_keeps_its_picture() {
        let (mut p, mut log) = (Pointer::new(800, 480), Log::default());
        p.seen(1);
        let steps = [to(10, 10), json!({"type": "computer.drag", "button": "left"}), json!({"type": "computer.move", "x": {"relative": 5}, "y": {"relative": 0}}), json!({"type": "computer.release"})];
        for step in &steps { assert_eq!(p.act(step, Some(1), &mut log), Outcome::Done) }
        assert_eq!(log.did, ["Down 10,10", "Move 15,10", "Up 15,10"]);
        assert!(p.blind());
        p.seen(2);
        for step in &steps[..2] { p.act(step, Some(2), &mut log); }
        p.interrupt(&mut log);
        assert_eq!(log.did.last().unwrap(), "Cancel 10,10");
    }
    #[test] fn a_scroll_stays_inside() {
        let (mut p, mut log) = (Pointer::new(800, 480), Log::default());
        p.seen(1);
        p.act(&to(400, 470), Some(1), &mut log);
        let scroll = json!({"type": "computer.scroll", "dx": 0, "dy": 5000});
        assert_eq!(p.act(&scroll, Some(1), &mut log), Outcome::Later(MOVE_INTERVAL));
        let started = p.pending.as_ref().unwrap().started;
        assert_eq!(p.advance(started + MOVE_INTERVAL * 7, &mut log), Outcome::Later(MOVE_INTERVAL));
        assert_eq!(log.did, ["Down 400,0", "Move 400,239.5"]);
        assert_eq!(p.advance(started + MOVE_INTERVAL * STEPS, &mut log), Outcome::Done);
        assert_eq!(log.did.len(), 4);
        assert_eq!((log.did[0].as_str(), log.did.last().unwrap().as_str()), ("Down 400,0", "Up 400,479"));
    }
    #[test] fn interrupt_does_not_replay_the_old_command() {
        let (mut p, mut log) = (Pointer::new(800, 480), Log::default());
        p.seen(1);
        p.act(&to(10, 20), Some(1), &mut log);
        let hold = json!({"type":"computer.click","button":"right"});
        assert_eq!(p.act(&hold, Some(1), &mut log), Outcome::Later(Duration::from_millis(600)));
        p.interrupt(&mut log);
        p.seen(2);
        assert_eq!(p.act(&hold, Some(1), &mut log), Outcome::Skipped);
        assert_eq!(log.did, ["Down 10,20", "Cancel 10,20"]);
    }
    #[test] fn retry_lifts_without_repeating_down() {
        let (mut p, mut log) = (Pointer::new(800, 480), Log::default());
        p.seen(1);
        p.act(&to(30, 40), Some(1), &mut log);
        p.act(&click(), Some(1), &mut log);
        p.pending.as_mut().unwrap().started -= Duration::from_millis(45);
        assert_eq!(p.act(&click(), Some(1), &mut log), Outcome::Done);
        assert_eq!(log.did, ["Down 30,40", "Up 30,40"]);
    }
}
