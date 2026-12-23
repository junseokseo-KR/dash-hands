//! How the captions look. The settings screen and the car draw them the same way.

use serde_json::Value;

pub const FPS: [i32; 3] = [10, 15, 20];
pub fn video_fps(settings: &Value) -> i32 {
    let value = settings["video_fps"].as_i64();
    FPS.into_iter().find(|fps| Some(i64::from(*fps)) == value).unwrap_or(20)
}

/// `points` is the size on a car screen 480 points high, which is how Android Auto measures them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Look { pub shown: bool, pub points: i32, pub color: u32, pub opacity: i32 }

pub const POINTS: (i32, i32) = (14, 40);
pub const COLORS: [u32; 6] = [0x141416, 0x4a4a50, 0xffffff, 0x14305c, 0x17442f, 0xdccdff];

impl Default for Look { fn default() -> Look { Look { shown: true, points: 23, color: COLORS[0], opacity: 100 } } }

impl Look {
    pub fn from(settings: &Value) -> Look {
        let (other, number) = (Look::default(), |name: &str| settings[name].as_i64().map(|v| v as i32));
        Look { shown: settings["text_shown"].as_bool().unwrap_or(true), points: number("text_points").unwrap_or(other.points).clamp(POINTS.0, POINTS.1),
            color: number("text_color").map_or(other.color, |c| c as u32 & 0xffffff), opacity: number("text_opacity").unwrap_or(other.opacity).clamp(0, 100) }
    }
    pub fn rgb(&self) -> [f32; 3] { [16, 8, 0].map(|s| (self.color >> s & 255) as f32) }
    /// Black on light boxes and white on dark ones. Without much of a box, white with a shadow reads best.
    pub fn dark_text(&self) -> bool { let [r, g, b] = self.rgb(); self.opacity >= 40 && r * 0.299 + g * 0.587 + b * 0.114 > 150. }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn video_defaults_match_existing_installations() {
        assert_eq!(video_fps(&Value::Null), 20);
        assert_eq!(video_fps(&serde_json::json!({"video_fps": -1})), 20);
        for rate in FPS { assert_eq!(video_fps(&serde_json::json!({"video_fps": rate})), rate); }
    }
    #[test]
    fn reads_settings() {
        assert_eq!(Look::from(&Value::Null), Look::default());
        let look = Look::from(&serde_json::json!({"text_points": 99, "text_color": 0xffffff, "text_opacity": 80}));
        assert_eq!((look.points, look.dark_text()), (40, true));
        assert!(!Look { opacity: 10, ..look }.dark_text());
    }
}
