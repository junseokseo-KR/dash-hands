//! Requests are held in memory only. Validate a whole batch before accepting any line.
use std::collections::VecDeque;

pub const LIMIT: usize = 8;
const MAX_BYTES: usize = 8192;

#[derive(Default)]
pub struct Pending(VecDeque<String>);

impl Pending {
    pub fn submit(
        &mut self,
        input: &str,
        lines: bool,
        busy: bool,
    ) -> Result<Option<String>, &'static str> {
        let input = input.trim();
        if input.is_empty() {
            return Err("명령을 입력해 주세요.");
        }
        let commands: Vec<_> = if lines {
            input
                .lines()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(LIMIT + 1)
                .collect()
        } else {
            vec![input]
        };
        if commands.len() > LIMIT - self.len() {
            return Err(
                "대기 공간이 부족해 요청을 추가하지 않았습니다. 한 번에 최대 8건까지 보낼 수 있습니다.",
            );
        }
        if commands.iter().any(|s| s.len() > MAX_BYTES) {
            return Err("명령이 너무 깁니다. 짧게 나눠 주세요.");
        }
        self.0.extend(commands.into_iter().map(str::to_owned));
        Ok(if busy { None } else { self.next() })
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn preview(&self) -> Vec<String> {
        self.0.iter().map(|s| preview(s)).collect()
    }
    pub fn next(&mut self) -> Option<String> {
        self.0.pop_front()
    }
    pub fn cancel(&mut self) {
        self.0.clear()
    }
}

pub fn preview(text: &str) -> String {
    let mut chars = text
        .chars()
        .map(|ch| if ch.is_whitespace() { ' ' } else { ch });
    let mut short: String = chars.by_ref().take(30).collect();
    if chars.next().is_some() {
        short.push('…')
    }
    short
}

#[test]
fn successive_requests_keep_order_and_repeats() {
    let mut q = Pending::default();
    assert_eq!(
        q.submit(" 목록\r\n\n 지도 \n지도", true, false)
            .unwrap()
            .as_deref(),
        Some("목록")
    );
    assert_eq!(q.submit("다음", false, true), Ok(None));
    assert_eq!(q.preview(), ["지도", "지도", "다음"]);
    assert_eq!(q.next().as_deref(), Some("지도"));
    assert_eq!(q.next().as_deref(), Some("지도"));
    assert_eq!(q.next().as_deref(), Some("다음"));
    assert_eq!(q.next(), None);
}

#[test]
fn ordinary_multiline_is_one_request() {
    let mut q = Pending::default();
    assert_eq!(
        q.submit("내용\n줄바꿈", false, false).unwrap().as_deref(),
        Some("내용\n줄바꿈")
    );
    assert!(q.submit("  \n ", true, true).is_err());
    assert_eq!(q.len(), 0);
}

#[test]
fn overflow_never_submits_a_partial_batch() {
    let mut q = Pending::default();
    assert!(q.submit(&"행\n".repeat(LIMIT + 1), true, false).is_err());
    assert_eq!(q.len(), 0);
    q.submit(&"행\n".repeat(LIMIT - 1), true, true).unwrap();
    assert!(q.submit("첫째\n둘째", true, true).is_err());
    assert_eq!(q.len(), LIMIT - 1);
    q.cancel();
    assert_eq!(q.next(), None);
    assert!(q.submit(&"a".repeat(MAX_BYTES + 1), false, false).is_err());
    assert_eq!(preview(&"한".repeat(31)), format!("{}…", "한".repeat(30)));
}
