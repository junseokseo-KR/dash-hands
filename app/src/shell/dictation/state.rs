use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

// Polls normally arrive every 100 ms. Allow for scheduling and short UI stalls.
const LEASE: Duration = Duration::from_millis(900);

#[derive(Debug, PartialEq)]
pub enum Phase {
    Preparing,
    Listening(f32, String),
    Done(String),
    Error(&'static str),
    Cancelled,
}

struct Request {
    id: String,
    polled: Instant,
    phase: Phase,
}

#[derive(Default)]
pub struct Slot {
    current: Option<Request>,
    // The link dispatches each request on a separate thread. A cancellation
    // can arrive before its corresponding start.
    retired: VecDeque<String>,
}

impl Slot {
    pub fn active(&self) -> bool {
        self.current.as_ref().is_some_and(|r| {
            r.polled.elapsed() < LEASE && matches!(r.phase, Phase::Preparing | Phase::Listening(..))
        })
    }
    pub fn owns(&self, id: &str) -> bool {
        self.current.as_ref().is_some_and(|r| r.id == id)
    }
    fn retire(&mut self, id: String) {
        if self.retired.len() == 16 {
            self.retired.pop_front();
        }
        self.retired.push_back(id);
    }
    pub fn clear(&mut self) {
        if let Some(old) = self.current.take() {
            self.retire(old.id)
        }
    }
    pub fn cancel(&mut self, id: &str) {
        if self.owns(id) {
            self.clear()
        } else if !self.retired.iter().any(|s| s == id) {
            self.retire(id.to_owned())
        }
    }
    pub fn start(&mut self, id: &str) -> bool {
        if self.owns(id) || self.retired.iter().any(|s| s == id) {
            return false;
        }
        self.clear();
        self.current = Some(Request {
            id: id.to_owned(),
            polled: Instant::now(),
            phase: Phase::Preparing,
        });
        true
    }
    pub fn poll(&mut self, id: &str) -> &Phase {
        self.expire();
        if let Some(r) = &mut self.current
            && r.id == id
        {
            r.polled = Instant::now();
            return &r.phase;
        }
        &Phase::Cancelled
    }
    pub fn expire(&mut self) {
        if self
            .current
            .as_ref()
            .is_some_and(|r| r.polled.elapsed() >= LEASE)
        {
            self.clear()
        }
    }
    pub fn publish(&mut self, id: &str, phase: Phase) -> bool {
        if self.active()
            && let Some(r) = &mut self.current
            && r.id == id
        {
            r.phase = phase;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replacement_rejects_old_results_and_late_cancellations() {
        let mut slot = Slot::default();
        assert!(slot.start("a"));
        assert!(!slot.start("a"));
        assert!(slot.start("b"));
        assert!(!slot.publish("a", Phase::Done("old".into())));
        slot.cancel("a");
        assert!(!slot.start("a"));
        assert!(slot.publish("b", Phase::Listening(0.4, "partial".into())));
        assert_eq!(slot.poll("b"), &Phase::Listening(0.4, "partial".into()));
        assert!(slot.publish("b", Phase::Done("ok".into())));
        assert!(!slot.active());
        assert!(!slot.publish("b", Phase::Error("duplicate")));
        assert_eq!(slot.poll("b"), &Phase::Done("ok".into()));
        slot.clear();
        assert_eq!(slot.poll("b"), &Phase::Cancelled);
    }
    #[test]
    fn missing_polls_cannot_restart_recording() {
        let mut slot = Slot::default();
        slot.cancel("a");
        assert!(!slot.start("a"));
        assert!(slot.start("b"));
        slot.current.as_mut().unwrap().polled -= LEASE;
        assert!(!slot.active());
        assert_eq!(slot.poll("b"), &Phase::Cancelled);
        assert!(!slot.start("b"));
    }
}
