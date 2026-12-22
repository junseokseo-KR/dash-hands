//! Reads from Android Auto's own status report which displays make up the car screen, and where they lie.
//! It depends on names inside Android Auto, so an update can break it.

use regex_lite::Regex;
use std::collections::HashSet;

pub const SERVICE: &str = "com.google.android.projection.gearhead/com.google.android.apps.auto.carservice.service.impl.GearheadCarStartupService";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Rect { pub left: i32, pub top: i32, pub right: i32, pub bottom: i32 }
impl Rect {
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.left as f32 && x < self.right as f32 && y >= self.top as f32 && y < self.bottom as f32 }
    pub fn area(&self) -> i32 { (self.right - self.left) * (self.bottom - self.top) }
}

/// One window of the car screen. `shown` is its uncovered part, `left` and `top` are where its display starts.
#[derive(Clone, PartialEq, Debug)]
pub struct Part { pub name: String, pub display: i32, pub shown: Rect, pub left: i32, pub top: i32, pub w: i32, pub h: i32 }

#[derive(Clone, PartialEq, Debug)]
pub struct Display { pub name: String, pub id: i32, pub w: i32, pub h: i32 }

pub struct Reader { focusable: Regex, window: Regex, region: Regex, margins: Regex, display: Regex }

impl Default for Reader {
    fn default() -> Reader {
        let re = |text| Regex::new(text).unwrap();
        Reader {
            focusable: re(r"\(([^(),]+), Rect\((-?\d+), (-?\d+) - (-?\d+), (-?\d+)\)\)"),
            window: re(r"\{name=([^,}]+),region=CarRegionId\{regionId=(\d+)"),
            region: re(r"Region: CarRegionId\{regionId=(\d+)"),
            margins: re(r"Config: .*?width=(\d+), height=(\d+), leftMargin=(\d+), topMargin=(\d+)"),
            display: re(r#"mBaseDisplayInfo=DisplayInfo\{"([^"]*)", displayId (\d+).*?real (\d+) x (\d+).*?, state ([A-Z]+)"#),
        }
    }
}

fn number(text: &str) -> i32 { text.parse().unwrap_or(0) }

impl Reader {
    /// Displays that are on. Pictures nested in another part, and our own, do not count.
    pub fn displays(&self, dump: &str) -> Vec<Display> {
        self.display.captures_iter(dump).filter(|c| &c[5] != "OFF" && &c[2] != "0" && !["CarAppService", "TemplateCarFragment", "Dashhands"].contains(&&c[1]))
            .map(|c| Display { name: c[1].into(), id: number(&c[2]), w: number(&c[3]), h: number(&c[4]) }).collect()
    }

    /// Changes whenever the windows do.
    pub fn windows<'a>(&self, dump: &'a str) -> Option<&'a str> { dump.lines().find(|l| l.contains("Focusable windows:")) }

    pub fn shown(&self, dump: &str) -> Vec<Rect> {
        self.focusable.captures_iter(self.windows(dump).unwrap_or("")).map(|c| Rect { left: number(&c[2]), top: number(&c[3]), right: number(&c[4]), bottom: number(&c[5]) }).collect()
    }

    /// The parts from front to back, and whether every window had its display.
    pub fn parts(&self, dump: &str, displays: &[Display]) -> (Vec<Part>, bool) {
        let Some(line) = self.windows(dump) else { return (Vec::new(), true) };
        let lines: Vec<&str> = dump.lines().collect();
        let regions: Vec<(&str, [i32; 4])> = lines.iter().enumerate().filter_map(|(i, l)| {
            let id = self.region.captures(l)?.get(1)?.as_str();
            let c = lines[i..lines.len().min(i + 6)].iter().find_map(|l| self.margins.captures(l))?;
            Some((id, [number(&c[1]), number(&c[2]), number(&c[3]), number(&c[4])]))
        }).collect();
        let windows = dump.split_once("Windows by region:").map_or("", |d| d.1);
        let windows: Vec<(&str, &str)> = self.window.captures_iter(windows.split("Focusable windows:").next().unwrap())
            .map(|c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str())).collect();
        let (mut used, mut whole, mut parts) = (HashSet::new(), true, Vec::new());
        for c in self.focusable.captures_iter(line) {
            let name = &c[1];
            let shown = Rect { left: number(&c[2]), top: number(&c[3]), right: number(&c[4]), bottom: number(&c[5]) };
            let region = windows.iter().rev().find(|(n, _)| *n == name).and_then(|(_, id)| regions.iter().rev().find(|(r, _)| r == id));
            let [w, h, left, top] = region.map_or([shown.right - shown.left, shown.bottom - shown.top, shown.left, shown.top], |r| r.1);
            let short = name.rsplit(':').next().unwrap();
            // Displays of an earlier connection can linger, so the newest one wins.
            let newest = |test: &dyn Fn(&Display) -> bool| displays.iter().filter(|d| test(d) && !used.contains(&d.id)).map(|d| d.id).max();
            let display = if displays.iter().any(|d| d.name == short) { newest(&|d| d.name == short) }
                else { newest(&|d| d.name != "GhFacetBar" && d.name != "Dashboard" && d.w == w && d.h == h) };
            let Some(display) = display else { whole = false; continue };
            used.insert(display);
            parts.push(Part { name: short.into(), display, shown, left, top, w, h });
        }
        (parts, whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn finds_the_parts() {
        let reader = Reader::default();
        let displays = reader.displays(r#"
 mBaseDisplayInfo=DisplayInfo{"built-in", displayId 0, real 1080 x 2340, state ON}
 mBaseDisplayInfo=DisplayInfo{"GhFacetBar", displayId 3, displayGroupId 1, real 96 x 720, largest, state ON, x}
 mBaseDisplayInfo=DisplayInfo{"GhFacetBar", displayId 9, real 96 x 720, state ON}
 mBaseDisplayInfo=DisplayInfo{"Dashboard", displayId 10, real 420 x 720, state ON}
 mBaseDisplayInfo=DisplayInfo{"gearhead/abc", displayId 11, real 1280 x 720, state OFF}
 mBaseDisplayInfo=DisplayInfo{"CarAppService", displayId 13, real 1280 x 720, state ON}
 mBaseDisplayInfo=DisplayInfo{"gearhead/abd", displayId 12, real 1280 x 720, state ON}"#);
        assert_eq!(displays.len(), 4);
        let dump = include_str!("../tests/car.txt");
        let (parts, whole) = reader.parts(dump, &displays);
        assert!(whole);
        let ids: Vec<_> = parts.iter().map(|p| (p.name.as_str(), p.display, p.left, p.w)).collect();
        assert_eq!(ids[0], ("GhFacetBar", 9, 0, 96));
        assert_eq!((ids[1].0, ids[1].1), ("Dashboard", 10));
        assert_eq!(ids[2], ("TemplateNavigationService", 12, 0, 1280));
        assert!(!reader.parts(dump, &displays[..1]).1);
    }
}
