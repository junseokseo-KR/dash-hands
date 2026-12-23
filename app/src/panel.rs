//! The DHU preview has two exact shortcuts. Phone requests always use the AI.
#[derive(Debug, PartialEq, Eq)]
pub enum PhoneRequest {
    Listen,
    Text(String),
}

impl PhoneRequest {
    pub fn parse(input: &str) -> Result<Self, &'static str> {
        let text = input.trim();
        if text.is_empty() {
            Ok(Self::Listen)
        } else if text.len() > 8192 {
            Err("명령이 너무 깁니다. 짧게 나눠 주세요.")
        } else {
            Ok(Self::Text(text.to_owned()))
        }
    }
}

/// A phone request must never fall back to an active AA or virtual display.
pub fn phone_size(windows: &str) -> Option<(i32, i32)> {
    let display = windows
        .split("Display: mDisplayId=")
        .skip(1)
        .find(|d| d.starts_with("0 "))?;
    let (w, h) = display
        .split_once(" cur=")?
        .1
        .split_whitespace()
        .next()?
        .split_once('x')?;
    let size = (w.parse().ok()?, h.parse().ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum App {
    Calculator,
    Clock,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Command {
    Open(App),
    Close,
}

pub fn parse(text: &str) -> Option<Command> {
    if text.trim().contains(['\n', '\r']) {
        return None;
    }
    let compact: String = text.split_whitespace().collect();
    let phrase = compact.trim_end_matches(['.', '!', '?']);
    let phrase = phrase.strip_prefix("핸즈").unwrap_or(phrase);
    let phrase = phrase.strip_prefix("폰").unwrap_or(phrase);
    let phrase = phrase.strip_suffix('요').unwrap_or(phrase);
    if matches!(
        phrase,
        "창닫아줘" | "창닫기" | "앱창닫아줘" | "앱창닫기" | "계산기닫아줘" | "시계닫아줘"
    ) {
        return Some(Command::Close);
    }
    for (name, app) in [("계산기", App::Calculator), ("시계", App::Clock)] {
        let Some(rest) = phrase.strip_prefix(name) else {
            continue;
        };
        let rest = rest.strip_prefix("앱").unwrap_or(rest);
        let rest = rest.strip_prefix(['를', '을']).unwrap_or(rest);
        if matches!(
            rest,
            "띄워줘"
                | "열어줘"
                | "켜줘"
                | "보여줘"
                | "실행해줘"
                | "열기"
                | "띄워"
                | "열어"
                | "켜"
                | "실행"
                | "띄워주세"
                | "열어주세"
        ) {
            return Some(Command::Open(app));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widget_and_dhu_commands_are_distinct() {
        for input in ["", "   ", "\n"] {
            assert_eq!(PhoneRequest::parse(input), Ok(PhoneRequest::Listen));
        }
        for input in [
            "계산기 열어줘",
            "시계 띄워줘",
            "창 닫아줘",
            "날씨 앱에서 오늘 기온 알려줘",
        ] {
            assert_eq!(
                PhoneRequest::parse(&format!(" {input} ")),
                Ok(PhoneRequest::Text(input.into()))
            );
        }
        assert!(PhoneRequest::parse(&"a".repeat(8193)).is_err());
    }
    #[test]
    fn selects_only_the_default_phone_display() {
        let car = "Display: mDisplayId=602 (organized)\n init=800x480 cur=800x480 app=800x480";
        let phone = "Display: mDisplayId=0 (organized)\n init=1080x2340 cur=2340x1080 app=2340x972";
        assert_eq!(phone_size(&format!("{car}\n{phone}")), Some((2340, 1080)));
        assert_eq!(phone_size(car), None);
        assert_eq!(
            phone_size(&format!("Display: mDisplayId=0 (organized)\n{car}")),
            None
        );
        assert_eq!(
            phone_size("Display: mDisplayId=0 (organized) cur=0x0"),
            None
        );
    }
    #[test]
    fn matches_short_commands() {
        assert_eq!(
            parse("핸즈 계산기 띄워 줘."),
            Some(Command::Open(App::Calculator))
        );
        assert_eq!(
            parse("폰 시계 앱을 열어 줘"),
            Some(Command::Open(App::Clock))
        );
        assert_eq!(parse("창 닫아줘!"), Some(Command::Close));
    }
    #[test]
    fn leaves_other_requests_alone() {
        for other in [
            "시계 방향으로",
            "계산기 열지 마",
            "시계 열어줘 그리고 알람 맞춰줘",
            "시계\n열어줘",
            "카톡 열어줘",
            "창문 닫아줘",
        ] {
            assert_eq!(parse(other), None);
        }
    }
}
