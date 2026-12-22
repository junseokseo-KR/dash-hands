//! Tells one press, two presses and a long press of a steering wheel button apart. Times are in milliseconds.

pub const ONCE: i64 = 0;
pub const TWICE: i64 = 1;
pub const LONG: i64 = 2;
const HOLD: i64 = 600;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Event { pub at: i64, pub code: i64, pub down: bool, pub long: bool }

pub struct Presses { pub code: i64, pub way: i64, down: Option<i64>, last: i64, fired: i64 }

impl Presses {
    pub fn new(code: i64, way: i64) -> Presses { Presses { code, way, down: None, last: -1_000, fired: -10_000 } }
    /// True when this event completes the chosen gesture.
    pub fn add(&mut self, e: Event) -> bool {
        if e.code != self.code { if e.down { self.last = -1_000 } return false }
        if e.down { let down = self.down.unwrap_or(e.at); self.down = Some(if e.long { down.min(e.at - HOLD) } else { down }); return false }
        let held = self.down.take().is_some_and(|d| e.at - d >= HOLD);
        let hit = match self.way { ONCE => !held, LONG => held, _ => !held && e.at - self.last <= HOLD };
        self.last = if hit || held { -1_000 } else { e.at };
        if !hit || e.at - self.fired < 800 { return false }
        self.fired = e.at;
        true
    }
}

/// A line of Android Auto's log, which names every button that the car sends.
pub fn read(line: &str) -> Option<Event> {
    let (_, rest) = line.split_once("Received keycode {")?;
    let field = |name: &str| rest.split([',', '}']).find_map(|f| f.trim().strip_prefix(name)?.strip_prefix(':')).map(str::trim);
    let (seconds, ms) = line.split_whitespace().next()?.split_once('.')?;
    Some(Event { at: seconds.parse::<i64>().ok()? * 1000 + ms.get(..3)?.parse::<i64>().ok()?,
        code: field("keycode")?.parse().ok()?, down: field("down")? == "true", long: field("longpress") == Some("true") })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reads_the_log() {
        let line = "  1765000000.123  9223  9300 I CAR.CAM : Received keycode {keycode:85, down:true, metaState:0, longpress:false}";
        assert_eq!(read(line), Some(Event { at: 1_765_000_000_123, code: 85, down: true, long: false }));
        assert_eq!(read("1.000 x CAR.CAM: something else"), None);
    }
    #[test] fn tells_gestures_apart() {
        let run = |way, events: &[(i64, bool)]| { let mut p = Presses::new(85, way); events.iter().filter(|(at, down)| p.add(Event { at: *at, code: 85, down: *down, long: false })).count() };
        let (once, twice, long) = ([(0, true), (90, false)], [(0, true), (90, false), (300, true), (390, false)], [(0, true), (700, false)]);
        assert_eq!([run(ONCE, &once), run(TWICE, &once), run(LONG, &once)], [1, 0, 0]);
        assert_eq!([run(ONCE, &twice), run(TWICE, &twice), run(LONG, &twice)], [1, 1, 0]);
        assert_eq!([run(ONCE, &long), run(TWICE, &long), run(LONG, &long)], [0, 0, 1]);
        assert_eq!(run(TWICE, &[(0, true), (90, false), (900, true), (990, false)]), 0);
    }
}
