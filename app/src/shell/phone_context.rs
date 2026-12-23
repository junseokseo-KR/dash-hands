//! Short-lived, single-use memory shared only with the matching Follow window.
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(60);
const MAX_CHARS: usize = 240;

struct Turn {
    id: i32,
    user: u32,
    expires: Instant,
    task: String,
}

#[derive(Default)]
pub struct Memory(Option<Turn>);

impl Memory {
    pub fn clear(&mut self) {
        self.0 = None;
    }

    pub fn remember(&mut self, id: i32, user: u32, task: &str, now: Instant) -> i32 {
        self.clear();
        let task = task.trim();
        // Dropping a suffix could turn an exception or negation into an instruction.
        if id <= 0 || task.is_empty() || task.chars().count() > MAX_CHARS {
            return 0;
        }
        self.0 = Some(Turn {
            id,
            user,
            expires: now + LIFETIME,
            task: task.into(),
        });
        id
    }

    pub fn dismiss(&mut self, id: i32) {
        if self.0.as_ref().is_some_and(|t| t.id == id) {
            self.clear();
        }
    }

    pub fn active(&mut self, id: i32, now: Instant) -> bool {
        if self.0.as_ref().is_some_and(|t| now >= t.expires) {
            self.clear();
        }
        self.0.as_ref().is_some_and(|t| t.id == id)
    }

    pub fn take(&mut self, id: i32, user: Option<u32>, now: Instant) -> Option<String> {
        let t = self.0.take()?;
        (t.id == id && Some(t.user) == user && now < t.expires).then_some(t.task)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_is_single_use_and_never_accumulates() {
        let mut m = Memory::default();
        let now = Instant::now();
        m.remember(5, 0, " 네이버 지도 열어줘 ", now);
        assert_eq!(
            m.take(5, Some(0), now).as_deref(),
            Some("네이버 지도 열어줘")
        );
        assert_eq!(m.take(5, Some(0), now), None);
        m.remember(6, 0, "집으로 가자", now);
        assert_eq!(m.take(6, Some(0), now).as_deref(), Some("집으로 가자"));
    }

    #[test]
    fn expired_or_dismissed_prompt_forgets_task() {
        let mut m = Memory::default();
        let now = Instant::now();
        m.remember(7, 0, "old", now);
        assert_eq!(m.take(7, Some(0), now + LIFETIME), None);
        m.remember(8, 0, "new", now);
        m.dismiss(7);
        assert!(m.active(8, now));
        m.dismiss(8);
        assert_eq!(m.take(8, Some(0), now), None);
        m.remember(9, 0, "expired", now);
        assert!(!m.active(9, now + LIFETIME));
        assert!(m.0.is_none());
    }

    #[test]
    fn fresh_request_wrong_user_or_old_window_cannot_recall() {
        let mut m = Memory::default();
        let now = Instant::now();
        for (id, user) in [(0, Some(0)), (8, Some(0)), (7, Some(1)), (7, None)] {
            m.remember(7, 0, "old", now);
            assert_eq!(m.take(id, user, now), None);
            assert_eq!(m.take(7, Some(0), now), None);
        }
    }

    #[test]
    fn skips_empty_or_oversized_commands_and_clears_previous() {
        let mut m = Memory::default();
        let now = Instant::now();
        for task in [" ".to_owned(), "가".repeat(MAX_CHARS + 1)] {
            m.remember(1, 0, "old", now);
            assert_eq!(m.remember(2, 0, &task, now), 0);
            assert_eq!(m.take(1, Some(0), now), None);
        }
    }
}
