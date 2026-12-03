//! Numeric, bounded reports. No filenames, identities, clocks or content.
use super::process::ProcessSample;
use serde::Serialize;
use std::collections::VecDeque;
use std::time::Duration;

pub(super) const TARGET: u64 = 200_000_000;
pub(super) const WINDOW: usize = 600;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Phase {
    #[default]
    Chat,
    Background,
    Connecting,
    Voice,
    Camera,
    Viewing,
    Sharing,
    Duplex,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Chat => "En pantalla",
            Self::Background => "En segundo plano",
            Self::Connecting => "Conectando",
            Self::Voice => "Voz",
            Self::Camera => "Cámara",
            Self::Viewing => "Viendo vídeo",
            Self::Sharing => "Compartiendo",
            Self::Duplex => "Enviando y viendo vídeo",
        }
    }
}

#[derive(Default, Debug, Clone, Copy, Serialize)]
pub(super) struct Range {
    pub count: u64,
    pub min: f64,
    pub mean: f64,
    pub peak: f64,
}
impl Range {
    fn push(&mut self, value: f64) {
        if value < 0. || !value.is_finite() {
            return;
        }
        self.count += 1;
        self.min = if self.count == 1 {
            value
        } else {
            self.min.min(value)
        };
        self.mean += (value - self.mean) / self.count as f64;
        self.peak = self.peak.max(value);
    }
}

// Time of visible UI updates only. Sleeping for input or audio is not a slow frame.
#[derive(Default, Debug, Clone, Copy, Serialize)]
pub(super) struct Draw {
    pub updates: u64,
    pub mean_ms: f64,
    pub peak_ms: f64,
    pub over_16_67_ms: u64,
    pub over_33_33_ms: u64,
}
impl Draw {
    pub fn record(&mut self, duration: Duration) {
        let ms = duration.as_secs_f64() * 1000.;
        self.merge(Self {
            updates: 1,
            mean_ms: ms,
            peak_ms: ms,
            over_16_67_ms: (ms > 1000. / 60.) as u64,
            over_33_33_ms: (ms > 1000. / 30.) as u64,
        });
    }
    pub fn merge(&mut self, d: Self) {
        if d.updates == 0 {
            return;
        }
        self.updates += d.updates;
        self.mean_ms += (d.mean_ms - self.mean_ms) * (d.updates as f64 / self.updates as f64);
        self.peak_ms = self.peak_ms.max(d.peak_ms);
        self.over_16_67_ms += d.over_16_67_ms;
        self.over_33_33_ms += d.over_33_33_ms;
    }
}

pub(super) fn total(s: &ProcessSample) -> (Option<u64>, Option<u64>, Option<f64>) {
    if !s.media_complete {
        return (None, None, None);
    }
    let (c, m) = (s.client, s.media);
    let sum = |a: Option<u64>, b: Option<u64>| a.zip(b).and_then(|(a, b)| a.checked_add(b));
    (
        sum(c.private_working_set_bytes, m.private_working_set_bytes),
        sum(c.private_commit_bytes, m.private_commit_bytes),
        c.cpu_percent
            .zip(m.cpu_percent)
            .map(|(a, b)| (a + b).min(100.)),
    )
}

#[derive(Default, Clone, Debug, Serialize)]
pub(super) struct Stats {
    pub attempts: u64,
    pub over_target: u64,
    pub resident_private_bytes: Range,
    pub commit_private_bytes: Range,
    pub client_private_resident_bytes: Range,
    pub media_private_resident_bytes: Range,
    pub max_media_processes: usize,
    pub cpu_percent: Range,
    pub ui: Draw,
}
impl Stats {
    fn add(&mut self, s: &ProcessSample) {
        self.attempts += 1;
        self.max_media_processes = self.max_media_processes.max(s.media_processes);
        let (ram, commit, cpu) = total(s);
        if let Some(n) = ram {
            self.resident_private_bytes.push(n as f64);
            if n > TARGET {
                self.over_target += 1;
            }
        }
        if let Some(n) = s.client.private_working_set_bytes {
            self.client_private_resident_bytes.push(n as f64);
        }
        if let Some(n) = s
            .media
            .private_working_set_bytes
            .filter(|_| s.media_complete)
        {
            self.media_private_resident_bytes.push(n as f64);
        }
        if let Some(n) = commit {
            self.commit_private_bytes.push(n as f64);
        }
        if let Some(n) = cpu {
            self.cpu_percent.push(n);
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub(super) struct Report {
    pub overall: Stats,
    pub by_phase: std::collections::BTreeMap<Phase, Stats>,
    #[serde(skip)]
    recent_ram: VecDeque<u64>,
}

impl Report {
    pub fn draw(&mut self, phase: Phase, draw: Draw) {
        if draw.updates == 0 {
            return;
        }
        self.overall.ui.merge(draw);
        self.by_phase.entry(phase).or_default().ui.merge(draw);
    }
    pub fn add(&mut self, phase: Phase, s: &ProcessSample) {
        self.overall.add(s);
        self.by_phase.entry(phase).or_default().add(s);
        if let Some(n) = total(s).0 {
            if self.recent_ram.len() == WINDOW {
                self.recent_ram.pop_front();
            }
            self.recent_ram.push_back(n);
        }
    }
    pub fn percentile(&self) -> Option<u64> {
        let n = self.recent_ram.len();
        if n == 0 {
            return None;
        }
        let mut points: Vec<u64> = self.recent_ram.iter().copied().collect();
        Some(*points.select_nth_unstable((n * 95).div_ceil(100) - 1).1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_children_are_not_reported_as_savings_and_shared_pages_never_add() {
        let mut s = ProcessSample::default();
        s.client.private_working_set_bytes = Some(90_000_000);
        s.media.private_working_set_bytes = Some(120_000_000);
        s.client.working_set_bytes = Some(300_000_000);
        s.media.working_set_bytes = Some(320_000_000);
        let mut r = Report::default();
        s.media_complete = false;
        r.add(Phase::Voice, &s);
        s.media_complete = true;
        r.add(Phase::Sharing, &s);
        assert_eq!(r.overall.attempts, 2);
        assert_eq!(r.overall.resident_private_bytes.count, 1);
        assert_eq!(r.overall.over_target, 1);
        assert_eq!(r.percentile(), Some(210_000_000));
        assert_eq!(r.overall.cpu_percent.count, 0);
    }
    #[test]
    fn long_call_preserves_peak_but_bounds_exact_percentile_window() {
        let mut s = ProcessSample::default();
        s.media_complete = true;
        s.media.private_working_set_bytes = Some(0);
        let mut r = Report::default();
        for i in std::iter::once(9999u64).chain(1..=600) {
            s.client.private_working_set_bytes = Some(i);
            r.add(Phase::Voice, &s);
        }
        assert_eq!(r.recent_ram.len(), WINDOW);
        assert_eq!(r.percentile(), Some(570));
        assert_eq!(r.overall.resident_private_bytes.peak, 9999.);
        let mut d = Draw::default();
        for ms in [4, 8, 20, 40] {
            d.record(Duration::from_millis(ms));
        }
        r.draw(Phase::Voice, d);
        assert_eq!(r.overall.ui.mean_ms, 18.);
        assert_eq!(r.overall.ui.over_16_67_ms, 2);
        assert_eq!(r.overall.ui.over_33_33_ms, 1);
    }
}
