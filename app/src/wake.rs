//! Policy shared by the Android worker and host tests.
use serde_json::Value;

pub fn follow(mode: Mode, settings: &Value, completed: bool, pending: usize) -> bool {
    completed && pending == 0 && mode == Mode::Live && settings["wake_follow"] == true
}

pub fn stop_phrase(command: &str) -> bool {
    let text: String = command.chars().filter(|c| !c.is_whitespace()).collect();
    matches!(
        text.trim_end_matches(['.', '!']),
        "그만" | "그만해" | "됐어" | "종료" | "취소" | "아니야취소" | "핸즈종료"
    )
}

#[test]
fn follow_only_when_opted_in_after_an_action_with_no_queue() {
    let settings = serde_json::json!({"wake_follow":true});
    assert!(follow(Mode::Live, &settings, true, 0));
    assert!(!follow(Mode::Live, &serde_json::json!({}), true, 0));
    assert!(!follow(Mode::Test, &settings, true, 0));
    assert!(!follow(Mode::Live, &settings, false, 0));
    assert!(!follow(Mode::Live, &settings, true, 1));
    assert!(stop_phrase("그만 해."));
    assert!(!stop_phrase("길 안내 취소해 줘"));
}

pub fn available(dump: &str) -> bool {
    dump.lines()
        .find(|line| line.contains("Focusable windows:"))
        .is_some_and(|line| !line.contains("TelecomService") && line.contains("Rect("))
}

#[test]
fn pause_for_phone_ui() {
    assert!(!available(""));
    assert!(!available(
        "Focusable windows: (TelecomService, Rect(0, 0 - 800, 384))"
    ));
    assert!(available(
        "Focusable windows: (Dashboard, Rect(0, 0 - 800, 384))"
    ));
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Mode {
    #[default]
    Off,
    Test,
    Live,
}

impl Mode {
    pub fn from(settings: &Value) -> Self {
        match settings["wake"].as_u64() {
            Some(1) => Self::Test,
            Some(2) => Self::Live,
            _ => Self::Off,
        }
    }
    pub fn allowed(self, login: bool, busy: bool) -> bool {
        !busy
            && match self {
                Self::Off => false,
                Self::Test => true,
                Self::Live => login,
            }
    }
    pub fn trigger(self, observed: Self, connected: bool, login: bool, busy: bool) -> bool {
        self == Self::Live && self == observed && connected && self.allowed(login, busy)
    }
}

#[test]
fn default_and_unknown_modes_never_listen() {
    for v in [
        serde_json::json!({}),
        serde_json::json!({"wake":true}),
        serde_json::json!({"wake":3}),
    ] {
        assert!(!Mode::from(&v).allowed(true, false));
    }
}

#[test]
fn test_never_calls_ai_and_live_rechecks_at_dispatch() {
    use Mode::*;
    assert!(Test.allowed(false, false));
    for now in [Off, Test, Live] {
        assert!(!now.trigger(Test, true, true, false));
        assert!(!now.trigger(Live, false, true, false));
        assert!(!now.trigger(Live, true, false, false));
        assert!(!now.trigger(Live, true, true, true));
        assert_eq!(now.trigger(Live, true, true, false), now == Live);
    }
}
