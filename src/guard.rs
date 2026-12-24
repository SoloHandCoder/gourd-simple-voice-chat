//! Small helpers against too much and against twice.
use std::time::Duration;

/// Lets through `per_second` things on average, and up to `burst` at once.
#[derive(Clone, Copy, Debug)]
pub struct Bucket {
    per_second: f64,
    burst: f64,
    used: f64,
    last: Duration,
}
impl Bucket {
    pub fn new(per_second: u32, burst: u32) -> Self {
        Self { per_second: per_second.into(), burst: burst.into(), used: 0.0, last: Duration::ZERO }
    }
    /// Is there room for one more?
    pub fn take(&mut self, now: Duration) -> bool {
        self.used = (self.used - now.saturating_sub(self.last).as_secs_f64() * self.per_second).max(0.0);
        self.last = now;
        let ok = self.used + 1.0 <= self.burst;
        if ok {
            self.used += 1.0;
        }
        ok
    }
}

/// Remembers the numbers of the last 64 packets, which may arrive in another order, but only once.
#[derive(Clone, Copy, Debug, Default)]
pub struct Window {
    /// The highest number so far, and a bit for it (the lowest) and each of the 63 before.
    last: i64,
    seen: u64,
}
impl Window {
    /// Nobody loses this many packets in a connection. A larger jump could overflow the counters of listeners.
    const JUMP: i64 = 1_000_000;

    /// Is this number new and possible?
    pub fn accept(&mut self, n: i64) -> bool {
        // listeners take negative numbers for something that isn't Opus
        if n < 0 {
            return false;
        }
        if self.seen == 0 {
            (self.last, self.seen) = (n, 1);
            return true;
        }
        let ahead = n - self.last;
        if ahead > Self::JUMP || ahead <= -64 {
            return false;
        }
        if ahead > 0 {
            self.seen = self.seen.checked_shl(ahead as u32).unwrap_or(0) | 1;
            self.last = n;
            return true;
        }
        let bit = 1 << -ahead;
        let new = self.seen & bit == 0;
        self.seen |= bit;
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bucket() {
        let at = Duration::from_millis;
        let mut b = Bucket::new(10, 3);
        assert_eq!([0, 0, 0, 0].map(|t| b.take(at(t))), [true, true, true, false]);
        assert_eq!([100, 100, 150, 200].map(|t| b.take(at(t))), [true, false, false, true]);
        assert!((0..3).all(|_| b.take(at(60_000))) && !b.take(at(60_000)));
        // a clock that goes back is no reason to panic
        assert!(!b.take(at(5)));
    }
    #[test]
    fn window() {
        let mut w = Window::default();
        let mut go = |list: &[i64]| list.iter().map(|n| w.accept(*n)).collect::<Vec<_>>();
        assert_eq!(go(&[-1, i64::MIN, 100, 100, 101, 100, 103, 102, 102, 103]), [false, false, true, false, true, false, true, true, false, false]);
        assert_eq!(go(&[40, 39, 40, 200, 137, 136, 137, 104]), [true, false, false, true, true, false, false, false]);
        assert_eq!(go(&[i64::MAX, 200 + 1_000_001, 200 + 1_000_000, 200, 201]), [false, false, true, false, false]);
        assert!(Window::default().accept(i64::MAX));
    }
}
