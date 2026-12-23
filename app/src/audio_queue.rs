//! Single microphone producer and one network consumer. Keep recent speech
//! when transport stalls, including stalls during which capture also stopped.
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, mpsc::TryRecvError},
    time::{Duration, Instant},
};

// Opus packets carry 20 ms each at 48 kHz.
const CAPACITY: usize = 12;
const MAX_AGE: Duration = Duration::from_millis(20 * CAPACITY as u64);

struct Queue {
    packets: VecDeque<(Instant, Vec<u8>)>,
    dropped: u64,
    recovering: bool,
}

// Neither endpoint is cloneable. A single remaining reference means its peer exited.
pub struct Sender(Arc<Mutex<Queue>>);
pub struct Receiver(Arc<Mutex<Queue>>);

pub fn channel() -> (Sender, Receiver) {
    let queue = Arc::new(Mutex::new(Queue {
        packets: VecDeque::with_capacity(CAPACITY),
        dropped: 0,
        recovering: false,
    }));
    (Sender(queue.clone()), Receiver(queue))
}

impl Sender {
    pub fn restarting(&self) {
        let mut q = self.0.lock().unwrap();
        q.dropped += q.packets.len() as u64;
        q.packets.clear();
        q.recovering = true;
    }

    pub fn push(&self, packet: Vec<u8>) -> bool {
        if Arc::strong_count(&self.0) == 1 {
            return false;
        }
        let mut q = self.0.lock().unwrap();
        if q.packets.len() == CAPACITY {
            q.packets.pop_front();
            q.dropped += 1;
        }
        q.packets.push_back((Instant::now(), packet));
        true
    }
}

impl Receiver {
    pub fn recovering(&self) -> bool {
        self.0.lock().unwrap().recovering
    }

    pub fn dropped(&self) -> u64 {
        self.0.lock().unwrap().dropped
    }

    pub fn try_recv(&self) -> Result<Vec<u8>, TryRecvError> {
        self.recv_at(Instant::now())
    }

    fn recv_at(&self, now: Instant) -> Result<Vec<u8>, TryRecvError> {
        let mut q = self.0.lock().unwrap();
        while let Some((at, packet)) = q.packets.pop_front() {
            if now.saturating_duration_since(at) < MAX_AGE {
                q.recovering = false;
                return Ok(packet);
            }
            q.dropped += 1;
        }
        if Arc::strong_count(&self.0) == 1 {
            Err(TryRecvError::Disconnected)
        } else {
            Err(TryRecvError::Empty)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_waits_for_fresh_encoded_audio() {
        let (tx, rx) = channel();
        tx.push(vec![1]);
        tx.restarting();
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        assert_eq!(rx.dropped(), 1);
        tx.push(vec![2]);
        assert_eq!(rx.recv_at(Instant::now() + MAX_AGE), Err(TryRecvError::Empty));
        assert!(rx.recovering());
        tx.push(vec![3]);
        assert_eq!(rx.try_recv(), Ok(vec![3]));
        assert!(!rx.recovering());
    }

    #[test]
    fn overload_discards_oldest_and_preserves_order() {
        let (tx, rx) = channel();
        for n in 0..CAPACITY + 4 {
            assert!(tx.push(vec![n as u8]));
        }
        let now = Instant::now();
        for n in 4..CAPACITY + 4 {
            assert_eq!(rx.recv_at(now), Ok(vec![n as u8]));
        }
        assert_eq!(rx.dropped(), 4);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn stale_speech_expires_even_without_new_packets() {
        let (tx, rx) = channel();
        assert!(tx.push(vec![1]));
        assert_eq!(
            rx.recv_at(Instant::now() + MAX_AGE),
            Err(TryRecvError::Empty)
        );
        assert_eq!(rx.dropped(), 1);
        assert!(tx.push(vec![2]));
        drop(tx);
        assert_eq!(rx.try_recv(), Ok(vec![2]));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn capture_stops_when_network_exits() {
        let (tx, rx) = channel();
        drop(rx);
        assert!(!tx.push(vec![0]));
    }
}
