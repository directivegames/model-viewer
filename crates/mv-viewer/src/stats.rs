//! Frame-rate measurement for the stats overlay.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// A gap longer than this means drawing paused (the window was minimized
/// or hidden), so the measurement starts again.
const IDLE: Duration = Duration::from_millis(500);
const WINDOW: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct FrameTimer {
    frames: VecDeque<Instant>,
}

impl FrameTimer {
    /// Records a frame presented at `now`.
    pub fn tick(&mut self, now: Instant) {
        if self.frames.back().is_some_and(|&t| now - t > IDLE) {
            self.frames.clear();
        }
        self.frames.push_back(now);
        while self.frames.len() > 2 && now - self.frames[0] > WINDOW {
            self.frames.pop_front();
        }
    }

    /// Frames per second and average frame time in milliseconds over the
    /// last second, or `None` until a few frames have been measured.
    pub fn rate(&self, now: Instant) -> Option<(f32, f32)> {
        let (first, last) = (*self.frames.front()?, *self.frames.back()?);
        if self.frames.len() < 3 || now - last > IDLE {
            return None;
        }
        let span = (last - first).as_secs_f32();
        let intervals = (self.frames.len() - 1) as f32;
        (span > 0.0).then(|| (intervals / span, span * 1000.0 / intervals))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_sixty() {
        let mut t = FrameTimer::default();
        let start = Instant::now();
        for i in 0..90 {
            t.tick(start + Duration::from_micros(16_667 * i));
        }
        let now = start + Duration::from_micros(16_667 * 89);
        let (fps, ms) = t.rate(now).unwrap();
        assert!((fps - 60.0).abs() < 0.5, "{fps}");
        assert!((ms - 16.67).abs() < 0.1, "{ms}");
    }

    #[test]
    fn idle_has_no_rate() {
        let mut t = FrameTimer::default();
        let start = Instant::now();
        for i in 0..10 {
            t.tick(start + Duration::from_millis(16 * i));
        }
        assert!(t.rate(start + Duration::from_secs(2)).is_none());
        // A frame after a long pause starts a new measurement.
        t.tick(start + Duration::from_secs(3));
        assert!(t.rate(start + Duration::from_secs(3)).is_none());
    }
}
