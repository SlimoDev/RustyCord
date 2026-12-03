use super::{Input, Phase, SampleClock};
use serde::Serialize;
use std::collections::BTreeMap;

const BASELINE_SAMPLES: usize = 3;
const MIN_MARGIN_BYTES: u64 = 5_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Status {
    NoBaseline,
    Observing,
    Recovered,
    Interrupted,
    NotRecovered,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Recovery {
    pub phase: Phase,
    pub status: Status,
    pub baseline_bytes: Option<u64>,
    pub threshold_bytes: Option<u64>,
    pub observed_seconds: Option<f64>,
    pub recovery_seconds: Option<f64>,
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
pub(super) struct Recoveries {
    pub share_stopped: Option<Recovery>,
    pub call_ended: Option<Recovery>,
}

#[derive(Clone, Copy)]
enum Event {
    ShareStopped,
    CallEnded,
}

struct Watch {
    event: Event,
    start: SampleClock,
    last: SampleClock,
    first_in_range: Option<f64>,
}

#[derive(Default)]
pub(super) struct Tracker {
    pub summary: Recoveries,
    watch: Option<Watch>,
    last_clock: Option<SampleClock>,
    baselines: BTreeMap<Phase, u64>,
    candidate: Vec<u64>,
}

impl Tracker {
    fn entry(&mut self, event: Event) -> &mut Option<Recovery> {
        match event {
            Event::ShareStopped => &mut self.summary.share_stopped,
            Event::CallEnded => &mut self.summary.call_ended,
        }
    }

    fn stop(&mut self, status: Status) {
        if let Some(w) = self.watch.take()
            && let Some(r) = self.entry(w.event)
        {
            r.status = status;
        }
    }

    pub fn finish(&mut self) {
        self.stop(Status::NotRecovered);
    }

    fn check_suspend(&mut self, clock: SampleClock) {
        if self
            .last_clock
            .is_some_and(|last| clock.awake_elapsed_since(last).is_none())
        {
            self.baselines.clear();
            self.candidate.clear();
            self.stop(Status::Interrupted);
        }
        self.last_clock = Some(clock);
    }

    pub fn change(&mut self, before: Input, after: Input, clock: SampleClock) {
        self.check_suspend(clock);
        self.stop(Status::Interrupted);
        self.candidate.clear();
        if before.call != after.call {
            self.baselines.retain(|phase, _| phase.idle());
        }
        let event = if before.call.is_some() && after.call.is_none() {
            Event::CallEnded
        } else if before.call.is_some()
            && before.call == after.call
            && before.sharing
            && !after.sharing
        {
            Event::ShareStopped
        } else {
            return;
        };
        let baseline = self.baselines.get(&after.phase).copied();
        *self.entry(event) = Some(Recovery {
            phase: after.phase,
            status: if baseline.is_some() {
                Status::Observing
            } else {
                Status::NoBaseline
            },
            baseline_bytes: baseline,
            threshold_bytes: baseline.map(|n| n.saturating_add((n / 10).max(MIN_MARGIN_BYTES))),
            observed_seconds: None,
            recovery_seconds: None,
        });
        if baseline.is_some() {
            self.watch = Some(Watch {
                event,
                start: clock,
                last: clock,
                first_in_range: None,
            });
        }
    }

    pub fn sample(&mut self, input: Input, clock: SampleClock, ram: Option<u64>) {
        let last = self.last_clock;
        self.check_suspend(clock);
        if self.watch.is_some() {
            self.observe(clock, ram);
            return;
        }
        let contiguous = last.is_some_and(|last| clock.adjacent_since(last).is_some());
        if !contiguous || ram.is_none() {
            self.candidate.clear();
        }
        if let Some(ram) = ram.filter(|_| !input.sharing && input.phase != Phase::Connecting) {
            if self.candidate.len() == BASELINE_SAMPLES {
                self.candidate.rotate_left(1);
                self.candidate[BASELINE_SAMPLES - 1] = ram;
            } else {
                self.candidate.push(ram);
            }
            if let [a, b, c] = self.candidate.as_slice() {
                let mut samples = [*a, *b, *c];
                samples.sort_unstable();
                self.baselines.insert(input.phase, samples[1]);
            }
        }
    }

    fn observe(&mut self, clock: SampleClock, ram: Option<u64>) {
        let Some(mut w) = self.watch.take() else {
            return;
        };
        let Some(recovery) = self.entry(w.event).as_mut() else {
            return;
        };
        let Some((ram, _)) = ram.zip(clock.adjacent_since(w.last)) else {
            recovery.status = Status::Interrupted;
            return;
        };
        let seconds = clock.elapsed_since(w.start).as_secs_f64();
        recovery.observed_seconds = Some(seconds);
        w.last = clock;
        if recovery.threshold_bytes.is_some_and(|threshold| ram <= threshold) {
            if let Some(first) = w.first_in_range {
                recovery.recovery_seconds = Some(first);
                recovery.status = Status::Recovered;
                return;
            }
            w.first_in_range = Some(seconds);
        } else {
            w.first_in_range = None;
        }
        self.watch = Some(w);
    }
}
