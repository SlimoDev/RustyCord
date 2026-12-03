//! Choose by source time, not by the number of paints. The caller limits redraws
//! to 30 FPS while missed frames are skipped without slowing the animation.
use std::time::Duration;
pub(super) fn source_delay(numerator_ms: u32, denominator: u32) -> Duration {
    if numerator_ms == 0 {
        return Duration::from_millis(20);
    }
    Duration::from_nanos(
        (u64::from(numerator_ms) * 1_000_000 / u64::from(denominator.max(1))).max(1),
    )
}
pub(super) struct Timeline {
    ends_ns: Vec<u128>,
}

impl Timeline {
    pub(super) fn new(delays: impl Iterator<Item = Duration>) -> Self {
        let mut end_ns = 0;
        let ends_ns = delays.map(|delay| {
            end_ns += delay.as_nanos();
            end_ns
        }).collect();
        Self { ends_ns }
    }

    pub(super) fn frame_at(&self, elapsed: Duration) -> (usize, Duration) {
        let period = self.ends_ns.last().copied().unwrap_or(0);
        if period == 0 {
            return (0, Duration::from_millis(100));
        }
        let position = elapsed.as_nanos() % period;
        let index = self.ends_ns.partition_point(|end| *end <= position);
        let remaining = self.ends_ns[index] - position;
        (index, Duration::from_nanos(remaining.min(u128::from(u64::MAX)) as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_timeline_handles_exact_boundaries_and_missed_loops() {
        let time = |ms| Duration::from_millis(ms);
        let timeline = Timeline::new((1..=400).map(time));
        let period = 400 * 401 / 2;
        for (offset, expected) in [(0, (0, 1)), (1, (1, 2)), (period - 400, (399, 400)), (period - 1, (399, 1))] {
            assert_eq!(timeline.frame_at(time(9000 * period + offset)), (expected.0, time(expected.1)));
        }
    }
}
