//! Select a display before accepting a command. Never reroute a queued action.
use serde_json::Value;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(i32)]
pub enum Target {
    #[default]
    Auto,
    Phone,
    Car,
}

impl Target {
    pub fn from(settings: &Value) -> Self {
        match settings["control_target"].as_i64() {
            Some(1) => Self::Phone,
            Some(2) => Self::Car,
            _ => Self::Auto,
        }
    }

    pub fn car(self, connected: bool) -> bool {
        match self {
            Self::Auto => connected,
            Self::Phone => false,
            Self::Car => true,
        }
    }

    pub fn label(self, connected: bool) -> &'static str {
        match (self, connected) {
            (Self::Auto, true) => "자동 · 차량",
            (Self::Auto, false) => "자동 · 폰",
            (Self::Phone, _) => "폰 고정",
            (Self::Car, true) => "차량 고정",
            (Self::Car, false) => "차량 미연결",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Phone,
            Self::Phone => Self::Car,
            Self::Car => Self::Auto,
        }
    }

    pub fn check(self, connected: bool, preview_car: bool) -> Result<(), &'static str> {
        if self.car(connected) != preview_car {
            return Err("연결이 바뀌었어요. 조작 대상을 확인하고 다시 실행해 주세요.");
        }
        if preview_car && !connected {
            return Err("Android Auto 연결을 확인해 주세요. 폰에서는 실행하지 않았어요.");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_requires_a_fresh_confirmation_after_a_change() {
        for connected in [true, false] {
            assert_eq!(Target::Auto.car(connected), connected);
            assert!(Target::Auto.check(connected, !connected).is_err());
            assert!(Target::Auto.check(connected, connected).is_ok());
        }
    }
    #[test]
    fn manual_never_falls_back() {
        assert!(Target::Car.check(false, true).is_err());
        assert!(Target::Car.check(false, false).is_err());
        assert!(Target::Phone.check(true, false).is_ok());
        assert!(Target::Phone.check(true, true).is_err());
        assert_eq!(Target::from(&Value::Null), Target::Auto);
        assert_eq!(Target::Auto.next().next().next(), Target::Auto);
    }
}
