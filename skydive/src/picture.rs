//! Marks each H.264 picture with its time. Commands name that time to say which picture they were based on.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Identifies the timing message inside the video stream (`STIME`, version 3).
const MARK: [u8; 16] = [0x76, 0x8b, 0xb5, 0x8b, 0x6d, 0x65, 0x47, 0x3f, 0xa6, 0x8d, 0x53, 0x54, 0x49, 0x4d, 0x45, 0x03];
const NTP: u64 = 2_208_988_800_000;

pub struct Clock { start: Instant, origin: u64, last: u64 }

impl Default for Clock {
    fn default() -> Self {
        let unix = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
        Clock { start: Instant::now(), origin: unix + NTP, last: 0 }
    }
}

impl Clock {
    /// A new NTP time in milliseconds, never the same twice, and the microseconds since the start.
    pub fn next(&mut self) -> (u64, u64) {
        let elapsed = self.start.elapsed().as_micros() as u64;
        self.last = (self.origin + elapsed / 1000).max(self.last + 1);
        (self.last, elapsed)
    }
}

/// Inserts the time before the first slice of an Annex B picture.
pub fn stamp(picture: &[u8], ms: u64, elapsed_us: u64) -> Option<Vec<u8>> {
    let slice = picture.windows(4).position(|w| w[..3] == [0, 0, 1] && (1..=5).contains(&(w[3] & 31)))?;
    let at = if slice > 0 && picture[slice - 1] == 0 { slice - 1 } else { slice };
    let mut message = vec![5, 40];
    message.extend(MARK);
    message.extend(((ms / 1000) as u32).to_be_bytes());
    message.extend(((((ms % 1000) << 32) + 999) / 1000).to_be_bytes()[4..].iter());
    message.extend(elapsed_us.to_be_bytes());
    message.extend(i64::MIN.to_be_bytes());

    let mut out = Vec::with_capacity(picture.len() + 72);
    out.extend(&picture[..at]);
    out.extend([0, 0, 0, 1, 6]);
    let mut zeros = 0;
    for byte in message {
        // Three zeros in a row would look like the start of a new unit.
        if zeros == 2 && byte <= 3 { out.push(3); zeros = 0 }
        out.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    out.push(0x80);
    out.extend(&picture[at..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn stamps_before_the_slice() {
        let picture = [0, 0, 0, 1, 0x67, 9, 0, 0, 0, 1, 0x65, 7, 7];
        let out = stamp(&picture, NTP + 1_500, 0).unwrap();
        assert_eq!(out[..6], picture[..6]);
        assert_eq!(out[6..11], [0, 0, 0, 1, 6]);
        assert_eq!(out[out.len() - 7..], picture[6..]);
        let body = &out[11..out.len() - 7];
        assert!(!body.windows(3).any(|w| w[0] == 0 && w[1] == 0 && w[2] < 3));
        let mut plain = Vec::new();
        for (i, b) in body.iter().enumerate() { if !(*b == 3 && i > 1 && body[i - 2..i] == [0, 0]) { plain.push(*b) } }
        assert_eq!(plain.len(), 2 + 40 + 1);
        assert_eq!(plain[18..22], (((NTP + 1_500) / 1000) as u32).to_be_bytes());
        assert_eq!(plain[22..26], 0x8000_0000u32.to_be_bytes());
        assert!(stamp(&[0, 0, 0, 1, 0x67, 1], 0, 0).is_none());
    }
    #[test] fn never_repeats() {
        let mut clock = Clock::default();
        let times: Vec<u64> = (0..100).map(|_| clock.next().0).collect();
        assert!(times.windows(2).all(|w| w[0] < w[1]));
    }
}
