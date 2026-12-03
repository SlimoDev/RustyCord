//! Local-only metrics. The sampler and writes run off the UI thread.
//! The worker sleeps without polling when there is no call, panel or recording.
use super::{AppSnapshot, Dialog, NotDiscordUi, VoiceRejoinState, theme};
use crate::performance_process as process;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
mod recovery;
mod report;
#[cfg(test)]
mod tests;
mod view;
use recovery::{Recoveries, Tracker};
use report::{Draw, Phase, Report, Stats, TARGET, WINDOW, total};

pub(super) const PAGE: usize = 4;
const INTERVAL: Duration = Duration::from_secs(3);
const MAX_SAMPLE_GAP: Duration = Duration::from_secs(INTERVAL.as_secs() + 1);
const CLOCK_TOLERANCE: Duration = Duration::from_millis(50);
const RECORD_TIME: Duration = Duration::from_secs(30 * 60);
const SESSION_FILE: &str = "notdiscord-performance.json";
const CALL_FILE: &str = "notdiscord-call-performance.json";

// Windows interrupt time includes suspension. Its unbiased counterpart only
// advances while Windows is awake. Compare them without using the wall clock.
#[derive(Clone, Copy, Debug, Default)]
struct SampleClock {
    elapsed: u64,
    awake: u64,
}

impl SampleClock {
    fn now() -> Self {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            #[link_name = "QueryInterruptTimePrecise"]
            fn interrupt_time(precise: *mut u64);
            #[link_name = "QueryUnbiasedInterruptTimePrecise"]
            fn unbiased_interrupt_time(precise: *mut u64);
        }

        let mut clock = Self::default();
        // Both APIs write one 64-bit value to the supplied pointer in 100 ns units.
        unsafe {
            interrupt_time(&mut clock.elapsed);
            unbiased_interrupt_time(&mut clock.awake);
        }
        clock
    }

    fn duration(ticks: u64) -> Duration {
        const TICKS_PER_SECOND: u64 = 10_000_000;
        Duration::new(ticks / TICKS_PER_SECOND, (ticks % TICKS_PER_SECOND) as u32 * 100)
    }

    fn elapsed_since(self, before: Self) -> Duration {
        Self::duration(self.elapsed.saturating_sub(before.elapsed))
    }

    fn awake_elapsed_since(self, before: Self) -> Option<Duration> {
        let elapsed = self.elapsed.checked_sub(before.elapsed)?;
        let awake = self.awake.checked_sub(before.awake)?;
        (Self::duration(elapsed.abs_diff(awake)) <= CLOCK_TOLERANCE)
            .then(|| Self::duration(elapsed))
    }

    fn adjacent_since(self, before: Self) -> Option<Duration> {
        self.awake_elapsed_since(before)
            .filter(|&elapsed| elapsed <= MAX_SAMPLE_GAP)
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
struct Input {
    phase: Phase,
    // In-memory routing only. Never serialize this struct.
    call: Option<u64>,
    panel: bool,
    sharing: bool,
    auto_save: bool,
}
impl Input {
    fn of(s: &AppSnapshot, minimized: bool, panel: bool, auto_save: bool) -> Self {
        let active = s.signed_in
            && !s.call_channel_id.is_empty()
            && (s.voice_connected
                || s.voice_connecting
                || s.voice_rejoin != VoiceRejoinState::Inactive);
        let phase = if !active {
            if minimized {
                Phase::Background
            } else {
                Phase::Chat
            }
        } else if !s.voice_connected {
            Phase::Connecting
        } else {
            let watching = s
                .call_videos
                .iter()
                .any(|v| v.active && !v.local && !v.preview);
            match (s.screen_sharing, s.camera_enabled, watching) {
                (true, _, true) | (_, true, true) => Phase::Duplex,
                (true, _, _) => Phase::Sharing,
                (_, true, _) => Phase::Camera,
                (_, _, true) => Phase::Viewing,
                _ => Phase::Voice,
            }
        };
        Self {
            phase,
            call: active.then_some(s.call_instance_id),
            sharing: active && s.screen_sharing,
            panel,
            auto_save,
        }
    }
}

struct Session {
    start: Instant,
    report: Report,
    end: Option<Instant>,
    recovery: Option<Tracker>,
}
impl Session {
    fn new(now: Instant) -> Self {
        Self {
            start: now,
            report: Report::default(),
            end: None,
            recovery: None,
        }
    }
    fn manual(now: Instant) -> Self {
        Self {
            recovery: Some(Tracker::default()),
            ..Self::new(now)
        }
    }
    fn duration(&self, now: Instant) -> Duration {
        self.end
            .unwrap_or(now)
            .saturating_duration_since(self.start)
    }
    fn file(&self, name: &'static str, now: Instant) -> Export {
        Export {
            name,
            body: serde_json::json!({
                "schema":2, "version":crate::updates::installed_version(),
                "kind":if name == CALL_FILE {"call"} else {"session"},
                "finished":self.end.is_some(), "duration_seconds":self.duration(now).as_secs_f64(),
                "sample_interval_seconds":INTERVAL.as_secs(), "target_bytes":TARGET,
                "max_sample_gap_seconds":MAX_SAMPLE_GAP.as_secs(),
                "p95_last_valid_samples":WINDOW,
                "p95_private_resident_bytes":self.report.overall.p95_private_resident_bytes,
                "recovery":self.recovery.as_ref().map(|r| r.summary),
                "stats":self.report,
            }),
        }
    }
    fn summary(&self, now: Instant) -> Summary {
        Summary {
            duration: self.duration(now),
            recovery: self.recovery.as_ref().map(|r| r.summary),
            phases: self
                .report
                .by_phase
                .iter()
                .map(|(phase, stats)| (*phase, *stats))
                .collect(),
            stats: self.report.overall,
            finished: self.end.is_some(),
        }
    }
}
struct Export {
    name: &'static str,
    body: serde_json::Value,
}
struct Summary {
    duration: Duration,
    stats: Stats,
    phases: Vec<(Phase, Stats)>,
    recovery: Option<Recoveries>,
    finished: bool,
}
#[derive(Default)]
struct State {
    input: Input,
    revision: u64,
    latest: Option<process::ProcessSample>,
    monitor: Option<Session>,
    call: Option<Session>,
    session: Option<Session>,
    // Bounded to the last requested report of each kind.
    pending_call: Option<Export>,
    pending_session: Option<Export>,
    notice: Option<&'static str>,
}
impl State {
    fn recording(&self) -> bool {
        self.session.as_ref().is_some_and(|s| s.end.is_none())
    }
    fn active(&self) -> bool {
        self.input.panel || self.input.call.is_some() || self.recording()
    }
    fn change(&mut self, next: Input, now: Instant, clock: SampleClock) {
        let last = self.input;
        let activity_changed =
            last.phase != next.phase || last.call != next.call || last.sharing != next.sharing;
        if activity_changed {
            // An intermediate phase can begin and end before the next sample.
            for session in self.sessions() {
                session.report.break_run();
                if let Some(recovery) = session.recovery.as_mut() {
                    recovery.change(last, next, clock);
                }
            }
        }
        if last.call != next.call {
            if last.call.is_some()
                && let Some(call) = self.call.as_mut()
            {
                call.end = Some(now);
                if next.auto_save && last.auto_save && call.report.overall.attempts > 0 {
                    self.pending_call = Some(call.file(CALL_FILE, now));
                }
            }
            if next.call.is_some() {
                self.call = Some(Session::new(now));
            }
        }
        if activity_changed || !self.active() {
            self.revision = self.revision.wrapping_add(1);
            self.latest = None;
        }
        if next.panel && !last.panel {
            self.monitor = Some(Session::new(now));
        }
        if !next.panel {
            self.monitor = None;
        }
        self.input = next;
    }
    fn sessions(&mut self) -> impl Iterator<Item = &mut Session> {
        [&mut self.monitor, &mut self.session, &mut self.call]
            .into_iter()
            .filter_map(Option::as_mut)
            .filter(|s| s.end.is_none())
    }
    fn sampled(&mut self, revision: u64, clock: SampleClock, sample: process::ProcessSample) {
        if revision != self.revision || !self.active() {
            return;
        }
        self.latest = Some(sample);
        let input = self.input;
        for s in self.sessions() {
            s.report.add(input.phase, clock, &sample);
            if let Some(recovery) = s.recovery.as_mut() {
                recovery.sample(input, clock, total(&sample).0);
            }
        }
    }
    fn finish(&mut self, now: Instant) {
        if let Some(s) = self.session.as_mut().filter(|s| s.end.is_none()) {
            s.end = Some(now);
            if let Some(recovery) = s.recovery.as_mut() {
                recovery.finish();
            }
            if s.report.overall.attempts > 0 {
                self.pending_session = Some(s.file(SESSION_FILE, now));
                self.notice = Some("Guardando medición…");
            } else {
                self.notice =
                    Some("No hubo muestras suficientes. El archivo anterior se conserva.");
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    shared: Arc<Mutex<State>>,
    worker: Option<mpsc::SyncSender<()>>,
    input: Input,
    unavailable: bool,
}
fn lock(shared: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(|err| err.into_inner())
}
impl Panel {
    pub fn retire_scope(&mut self) {
        // Keep the one serial writer. Never combine calls across account generations.
        let mut state = lock(&self.shared);
        let revision = state.revision.wrapping_add(1);
        *state = State {
            revision,
            ..Default::default()
        };
        self.input = Input::default();
        drop(state);
        self.wake();
    }
    fn wake(&mut self) {
        if let Some(tx) = &self.worker
            && matches!(tx.try_send(()), Err(mpsc::TrySendError::Disconnected(())))
        {
            self.unavailable = true;
        }
    }
    fn update(&mut self, next: Input, path: &Path, ctx: &egui::Context) {
        if self.input == next || self.unavailable {
            return;
        }
        self.input = next;
        let mut state = lock(&self.shared);
        state.change(next, Instant::now(), SampleClock::now());
        let active = state.active();
        drop(state);
        if active && self.worker.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let (shared, ctx, path) = (self.shared.clone(), ctx.clone(), path.to_path_buf());
            match std::thread::Builder::new()
                .name("performance".into())
                .spawn(move || work(shared, rx, path, ctx))
            {
                Ok(_) => self.worker = Some(tx),
                Err(_) => self.unavailable = true,
            }
        }
        self.wake();
    }
    pub fn drew(&self, duration: Duration) {
        if self.worker.is_none() {
            return;
        }
        let mut state = lock(&self.shared);
        let phase = state.input.phase;
        let mut draw = Draw::default();
        draw.record(duration);
        for s in state.sessions() {
            s.report.draw(phase, draw);
        }
    }
}

fn save(path: &Path, file: Export) -> bool {
    serde_json::to_vec_pretty(&file.body)
        .is_ok_and(|bytes| crate::storage::atomic_write(&path.join(file.name), &bytes).is_ok())
}

fn work(shared: Arc<Mutex<State>>, rx: mpsc::Receiver<()>, path: PathBuf, ctx: egui::Context) {
    let mut sampler = process::ProcessSampler::default();
    let mut due = Instant::now();
    let mut prior = None;
    loop {
        let now = Instant::now();
        let (revision, active, exports, panel) = {
            let mut state = lock(&shared);
            if state.recording()
                && state
                    .session
                    .as_ref()
                    .is_some_and(|s| s.duration(now) >= RECORD_TIME)
            {
                state.finish(now);
            }
            (
                state.revision,
                state.active(),
                [state.pending_call.take(), state.pending_session.take()],
                state.input.panel,
            )
        };
        let mut changed = false;
        for file in exports.into_iter().flatten() {
            let name = file.name;
            let ok = save(&path, file);
            lock(&shared).notice = Some(if !ok {
                "No se pudo guardar el informe. Puedes volver a intentarlo."
            } else if name == CALL_FILE {
                "Resumen de llamada guardado."
            } else {
                "Medición guardada."
            });
            changed = true;
        }
        if active && now >= due {
            let started = SampleClock::now();
            if !prior.is_some_and(|(prior_revision, clock)| {
                prior_revision == revision && started.adjacent_since(clock).is_some()
            }) {
                sampler = process::ProcessSampler::default();
            }
            let mut sample = sampler.sample();
            let clock = SampleClock::now();
            if clock.adjacent_since(started).is_none() {
                sample = process::ProcessSample::default();
                sampler = process::ProcessSampler::default();
            }
            lock(&shared).sampled(revision, clock, sample);
            prior = Some((revision, clock));
            due = Instant::now() + INTERVAL;
            changed = true;
        }
        if changed && panel {
            ctx.request_repaint();
        }
        if active {
            if matches!(
                rx.recv_timeout(due.saturating_duration_since(Instant::now())),
                Err(mpsc::RecvTimeoutError::Disconnected)
            ) {
                break;
            }
        } else {
            prior = None;
            if rx.recv().is_err() {
                break;
            }
            due = Instant::now();
        }
    }
}

impl NotDiscordUi {
    pub(super) fn update_performance(&mut self, ctx: &egui::Context, minimized: bool) {
        if self.preview.is_some() {
            return;
        }
        let panel = !minimized
            && matches!(self.dialog, Some(Dialog::Settings))
            && ctx.data(|d| d.get_temp::<usize>(egui::Id::new("appearance-section")) == Some(PAGE));
        let save = self
            .settings_backup
            .as_ref()
            .unwrap_or(&self.prefs)
            .save_local_call_metrics;
        self.performance.update(
            Input::of(&self.state, minimized, panel, save),
            &self.data_dir,
            ctx,
        );
    }
}
