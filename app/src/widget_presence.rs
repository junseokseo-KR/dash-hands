//! A session may outlive the editor and overlap its follow-up panel.
#[derive(Default)]
pub(crate) struct Presence {
    panels: usize,
    session: Option<u64>,
}

impl Presence {
    pub fn away(&self) -> bool {
        self.panels != 0 || self.session.is_some()
    }
    pub fn open(&mut self) {
        self.panels += 1;
    }
    pub fn close(&mut self) {
        self.panels = self.panels.saturating_sub(1);
    }
    pub fn handoff(&mut self, id: u64) {
        self.session = Some(id);
    }
    pub fn returned(&mut self, id: u64) {
        if self.session == Some(id) {
            self.session = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_away_until_both_overlay_and_followup_leave() {
        let mut p = Presence::default();
        p.open();
        p.handoff(1);
        p.close();
        assert!(p.away());
        p.open();
        p.returned(1);
        assert!(p.away());
        p.close();
        assert!(!p.away());
    }

    #[test]
    fn stale_completion_does_not_restore_a_new_session() {
        let mut p = Presence::default();
        p.handoff(1);
        p.handoff(2);
        p.returned(1);
        assert!(p.away());
        p.returned(2);
        assert!(!p.away());
    }

    #[test]
    fn failed_start_and_overlapping_panels() {
        let mut p = Presence::default();
        p.open();
        p.handoff(3);
        p.returned(3);
        p.open();
        p.close();
        assert!(p.away());
        p.close();
        assert!(!p.away());
    }
}
