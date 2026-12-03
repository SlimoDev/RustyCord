use super::*;

fn voice() -> Input {
    Input {
        phase: Phase::Voice,
        call: Some(81934563434571),
        ..Default::default()
    }
}

#[test]
fn sample_cannot_cross_call_and_export_requires_consent() {
    let mut s = State::default();
    let t = Instant::now();
    s.change(voice(), t, at(0));
    let first = s.revision;
    s.sampled(first, at(0), process::ProcessSample::default());
    s.change(Input::default(), t, at(0));
    assert!(!s.active() && s.pending_call.is_none());
    s.change(
        Input {
            auto_save: true,
            ..voice()
        },
        t,
        at(0),
    );
    s.sampled(first, at(0), process::ProcessSample::default());
    assert!(s.latest.is_none());
    s.sampled(s.revision, at(0), process::ProcessSample::default());
    s.change(
        Input {
            auto_save: true,
            ..Default::default()
        },
        t,
        at(0),
    );
    let e = s.pending_call.take().unwrap();
    assert_eq!(e.body["stats"]["overall"]["attempts"], 1);
    assert_eq!(e.body["finished"], true);
    assert!(!e.body.to_string().contains("81934563434571"));
    s.change(
        Input {
            auto_save: true,
            ..voice()
        },
        t,
        at(0),
    );
    s.sampled(s.revision, at(0), process::ProcessSample::default());
    s.change(Input::default(), t, at(0));
    assert!(s.pending_call.is_none());
}

#[test]
fn recording_continues_in_the_tray_and_finishes_only_once() {
    let mut s = State::default();
    let t = Instant::now();
    s.change(
        Input {
            panel: true,
            ..Default::default()
        },
        t,
        at(0),
    );
    s.session = Some(Session::manual(t));
    s.sampled(s.revision, at(0), process::ProcessSample::default());
    s.change(
        Input {
            phase: Phase::Background,
            ..Default::default()
        },
        t,
        at(0),
    );
    assert!(s.active() && s.monitor.is_none());
    s.sampled(s.revision, at(0), process::ProcessSample::default());
    s.finish(t + RECORD_TIME);
    s.finish(t + RECORD_TIME + INTERVAL);
    assert!(!s.active());
    let r = s.pending_session.unwrap();
    assert_eq!(r.body["duration_seconds"], 1800.);
    assert_eq!(r.body["stats"]["by_phase"]["background"]["attempts"], 1);
    assert_eq!(r.body["stats"]["overall"]["attempts"], 2);
}

// Exercise the real Windows counters, async worker and local writer using
// only our own test process and a new dedicated temporary directory.
#[test]
fn worker_records_this_test_process_and_writes_only_a_requested_summary() {
    let root = std::env::temp_dir().join(format!("nd-perf-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let mut panel = Panel::default();
    panel.update(
        Input {
            panel: true,
            ..Default::default()
        },
        &root,
        &egui::Context::default(),
    );
    lock(&panel.shared).session = Some(Session::manual(Instant::now()));
    panel.update(
        Input {
            phase: Phase::Background,
            ..Default::default()
        },
        &root,
        &egui::Context::default(),
    );
    let end = Instant::now() + Duration::from_secs(15);
    while lock(&panel.shared)
        .session
        .as_ref()
        .unwrap()
        .report
        .overall
        .attempts
        == 0
    {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(25));
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    lock(&panel.shared).finish(Instant::now());
    panel.wake();
    let path = root.join(SESSION_FILE);
    while !path.exists() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(25));
    }
    let body: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(body["kind"], "session");
    assert_eq!(body["finished"], true);
    assert!(
        body["stats"]["overall"]["commit_private_bytes"]["count"]
            .as_u64()
            .unwrap()
            >= 1
    );
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(root).unwrap();
}

// A reproducible benchmark for assistants, with neither a live account nor a media host.
// Uses the production process sampler and aggregation, with one sample per 12 draws.
#[test]
#[ignore = "Headless UI benchmark. Run alone with --ignored --nocapture for metrics."]
fn performance_bench_offline_chat() {
    use notdiscord_core::models::{ChannelAccess, ChatLoad, ChatMessage, ConnectionPhase, Person};
    let (mut app, _, _rx) = crate::ui::tests::harness();
    if std::env::var("NOTDISCORD_BENCH_DISCORD").as_deref() == Ok("1") {
        app.prefs.discord_layout = true;
        app.theme = crate::ui::Theme::from_preferences(&app.prefs);
        app.theme.apply(&app.ctx, &app.prefs);
    }
    let mut state = crate::ui::tests::signed_in("100");
    state.selected_channel_id = "200".into();
    state.selected_channel_kind = "dm".into();
    state.connection_phase = ConnectionPhase::Synchronized;
    state.channel_access = ChannelAccess::private();
    state.chat_load = ChatLoad::Loaded;
    state.channel_name = "Prueba".into();
    let author = Person {
        id: "700".into(),
        name: "Luna".into(),
        ..Default::default()
    };
    let ctx = app.ctx.clone();
    for count in [20, 200, 20] {
        let messages: Vec<ChatMessage> = (0..count)
            .map(|i| ChatMessage {
                id: (1000 + i).to_string(),
                channel_id: "200".into(),
                author: author.clone(),
                timestamp: "2026-11-30T17:00:00Z".parse().unwrap(),
                content: format!(
                    "Mensaje {i} con **texto destacado** y una segunda línea.\nSeguimos aquí."
                ),
                ..Default::default()
            })
            .collect();
        state.messages = messages.into();
        let mut report = Report::default();
        let mut sampler = process::ProcessSampler::default();
        for i in 0..132 {
            let events = vec![egui::Event::PointerMoved(egui::pos2(
                660.,
                300. + (i % 100) as f32,
            ))];
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 800.));
            let now = Instant::now();
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.draw_shell(ctx, &state);
                },
            );
            let elapsed = now.elapsed();
            if i == 11 {
                assert!(output.shapes.iter().any(|s|matches!(&s.shape,egui::Shape::Text(t) if t.galley.job.text.contains("destacado"))));
            }
            if i < 12 {
                continue;
            }
            let mut frame = Draw::default();
            frame.record(elapsed);
            report.draw(Phase::Chat, frame);
            if i % 12 == 0 {
                report.add(Phase::Chat, SampleClock::now(), &sampler.sample());
            }
        }
        assert_eq!(report.overall.ui.updates, 120);
        println!(
            "ND_BENCH {}",
            serde_json::json!({"rows":count,"debug":cfg!(debug_assertions),"stats":report.overall})
        );
    }
}

fn at(seconds: u64) -> SampleClock {
    let ticks = seconds * 10_000_000;
    SampleClock { elapsed: ticks, awake: ticks }
}

fn reading(client: u64, media: u64) -> process::ProcessSample {
    process::ProcessSample {
        client: process::ProcessMetrics {
            private_working_set_bytes: Some(client * 1_000_000),
            private_commit_bytes: Some(client * 1_250_000),
            cpu_percent: Some(2.5),
            ..Default::default()
        },
        media: process::ProcessMetrics {
            private_working_set_bytes: Some(media * 1_000_000),
            private_commit_bytes: Some(media * 1_250_000),
            cpu_percent: Some(if media > 0 { 6. } else { 0. }),
            ..Default::default()
        },
        media_processes: (media > 0) as usize,
        media_complete: true,
    }
}

fn sharing() -> Input {
    Input { phase: Phase::Sharing, sharing: true, ..voice() }
}

fn measure(state: &mut State, seconds: u64, client: u64, media: u64) {
    state.sampled(state.revision, at(seconds), reading(client, media));
}

#[test]
fn exposure_counts_only_complete_contiguous_same_activity_pairs() {
    let t = Instant::now();
    let mut s = State::default();
    s.change(sharing(), t, at(0));
    measure(&mut s, 0, 100, 110);
    measure(&mut s, 3, 100, 120);
    measure(&mut s, 6, 100, 110);
    s.sampled(s.revision, at(9), process::ProcessSample::default());
    measure(&mut s, 12, 100, 110);
    measure(&mut s, 15, 100, 110);
    // Voice starts and stops between two samples. The old revision cannot return.
    let old = s.revision;
    s.change(voice(), t + Duration::from_secs(16), at(16));
    s.change(sharing(), t + Duration::from_secs(17), at(17));
    s.sampled(old, at(18), reading(240, 0));
    measure(&mut s, 18, 100, 110);
    measure(&mut s, 23, 100, 110); // overdue
    s.sampled(
        s.revision,
        SampleClock { elapsed: at(26).elapsed, awake: at(25).awake },
        reading(100, 110), // observed on return from suspension, still within 4 s
    );
    s.sampled(s.revision, SampleClock { elapsed: at(29).elapsed, awake: at(28).awake }, reading(100, 110));
    s.sampled(s.revision, SampleClock { elapsed: at(32).elapsed, awake: at(31).awake }, reading(100, 100));
    let r = &s.call.unwrap().report;
    assert_eq!(r.overall.observed_seconds, 15.);
    assert_eq!(r.overall.over_target_seconds, 12.);
    assert_eq!(r.overall.longest_over_target_seconds, 6.);
    assert_eq!(r.by_phase[&Phase::Sharing].over_target_seconds, 12.);
    assert_eq!(r.overall.over_target, 9);
    assert_eq!(r.overall.p95_private_resident_bytes, Some(220_000_000));
    assert_eq!(r.overall.resident_private_bytes.peak, 220_000_000.);
}

#[test]
fn phase_percentiles_have_independent_valid_sample_windows() {
    let mut r = Report::default();
    for i in 0..WINDOW {
        r.add(Phase::Voice, at(i as u64 * 3), &reading(85, 0));
        r.add(Phase::Sharing, at(i as u64 * 3 + 1), &reading(100, 130));
    }
    for i in 0..WINDOW {
        r.add(Phase::Sharing, at((WINDOW + i) as u64 * 3), &reading(100, 140));
    }
    let peak = r.by_phase[&Phase::Sharing].p95_private_resident_bytes;
    r.add(Phase::Sharing, at(WINDOW as u64 * 6), &process::ProcessSample::default());
    assert_eq!(r.by_phase[&Phase::Voice].p95_private_resident_bytes, Some(85_000_000));
    assert_eq!(peak, Some(240_000_000));
    assert_eq!(r.by_phase[&Phase::Sharing].p95_private_resident_bytes, peak);
    assert_eq!(r.overall.p95_private_resident_bytes, peak);
}

#[test]
fn recovery_uses_prior_activity_and_requires_two_adjacent_readings_in_range() {
    use recovery::Status;
    let t = Instant::now();
    let mut s = State { session: Some(Session::manual(t)), ..State::default() };
    let change = |state: &mut State, input: Input, sec: u64| state.change(input, t + Duration::from_secs(sec), at(sec));
    for (sec, ram) in [(0, 80), (3, 70), (6, 82)] {
        measure(&mut s, sec, ram, 0);
    }
    change(&mut s, voice(), 8);
    for sec in [9, 12, 15] {
        measure(&mut s, sec, 85, 15);
    }
    // Both phases serialize as duplex. The sharing flag distinguishes their transition.
    let duplex = Input { phase: Phase::Duplex, ..voice() };
    change(&mut s, duplex, 17);
    for sec in [18, 21, 24] {
        measure(&mut s, sec, 100, 60);
    }
    change(&mut s, Input {sharing: true, ..duplex}, 26);
    measure(&mut s, 27, 105, 120);
    measure(&mut s, 30, 102, 120);
    change(&mut s, duplex, 32);
    measure(&mut s, 33, 98, 60);
    measure(&mut s, 36, 105, 90);
    measure(&mut s, 39, 100, 65);
    let recovery = |s: &State| s.session.as_ref().unwrap().recovery.as_ref().unwrap().summary;
    assert_eq!(recovery(&s).share_stopped.unwrap().status, Status::Observing);
    measure(&mut s, 42, 95, 65);
    let share = recovery(&s).share_stopped.unwrap();
    assert_eq!(share.status, Status::Recovered);
    assert_eq!(share.baseline_bytes, Some(160_000_000));
    assert_eq!(share.threshold_bytes, Some(176_000_000));
    assert_eq!(share.recovery_seconds, Some(7.));
    change(&mut s, Input::default(), 44);
    measure(&mut s, 45, 91, 4);
    measure(&mut s, 48, 83, 0);
    measure(&mut s, 51, 81, 0);
    let end = recovery(&s).call_ended.unwrap();
    assert_eq!(end.status, Status::Recovered);
    assert_eq!(end.baseline_bytes, Some(80_000_000));
    assert_eq!(end.recovery_seconds, Some(4.));
    assert!(s.call.as_ref().unwrap().recovery.is_none());
}

#[test]
fn recovery_does_not_use_sparse_baselines_or_bridge_missing_reads() {
    let t = Instant::now();
    let mut s = State { session: Some(Session::manual(t)), ..State::default() };
    let change = |state: &mut State, input: Input, sec: u64| state.change(input, t + Duration::from_secs(sec), at(sec));
    measure(&mut s, 0, 85, 0);
    measure(&mut s, 3, 85, 0);
    change(&mut s, voice(), 5);
    for sec in [6, 9, 12] {
        measure(&mut s, sec, 85, 15);
    }
    change(&mut s, sharing(), 14);
    measure(&mut s, 15, 110, 120);
    change(&mut s, voice(), 17);
    measure(&mut s, 18, 85, 15);
    s.sampled(s.revision, at(21), process::ProcessSample::default());
    measure(&mut s, 24, 85, 15);
    change(&mut s, Input::default(), 26);
    s.finish(t + Duration::from_secs(30));
    let file = s.pending_session.unwrap().body;
    assert_eq!(file["recovery"]["share_stopped"]["status"], "interrupted");
    assert!(file["recovery"]["share_stopped"]["recovery_seconds"].is_null());
    assert_eq!(file["recovery"]["call_ended"]["status"], "no_baseline");
    assert!(file["recovery"]["call_ended"]["baseline_bytes"].is_null());
}

impl Panel {
    pub(in crate::ui) fn seed_offline_preview(&mut self) {
        let start = Instant::now() - Duration::from_secs(55);
        let mut state = lock(&self.shared);
        state.session = Some(Session::manual(start));
        let change = |s: &mut State, input: Input, sec: u64| s.change(input, start + Duration::from_secs(sec), at(sec));
        for (sec, ram) in [(0, 82), (3, 81), (6, 84)] {
            measure(&mut state, sec, ram, 0);
        }
        change(&mut state, voice(), 8);
        for (sec, ram) in [(9, 87), (12, 89), (15, 90)] {
            measure(&mut state, sec, ram, 18);
        }
        change(&mut state, sharing(), 17);
        for (sec, ram) in [(18, 121), (21, 127), (24, 132)] {
            measure(&mut state, sec, ram, 92);
        }
        change(&mut state, Input {phase: Phase::Duplex, ..sharing()}, 26);
        for (sec, ram) in [(27, 124), (30, 127), (33, 132)] {
            measure(&mut state, sec, ram, 104);
        }
        change(&mut state, voice(), 35);
        measure(&mut state, 36, 110, 28);
        measure(&mut state, 39, 91, 19);
        measure(&mut state, 42, 87, 18);
        change(&mut state, Input::default(), 44);
        for (sec, ram) in [(45, 98), (48, 86), (51, 81), (54, 83)] {
            measure(&mut state, sec, ram, 0);
        }
        let session = state.session.as_mut().unwrap();
        for ms in [7, 8, 12, 18] {
            let mut frame = Draw::default();
            frame.record(Duration::from_millis(ms));
            session.report.draw(Phase::Chat, frame);
        }
    }
}

#[test]
fn manual_export_contains_only_bounded_aggregates() {
    let mut panel = Panel::default();
    panel.seed_offline_preview();
    let mut state = lock(&panel.shared);
    state.finish(Instant::now());
    let export = state.pending_session.take().unwrap();
    let doc = &export.body;
    assert_eq!(doc["schema"], 2);
    assert_eq!(doc["stats"]["overall"]["longest_over_target_seconds"], 6.);
    assert_eq!(doc["stats"]["overall"]["over_target_seconds"], 12.);
    assert_eq!(doc["stats"]["by_phase"]["duplex"]["p95_private_resident_bytes"], 236_000_000);
    assert_eq!(doc["recovery"]["share_stopped"]["recovery_seconds"], 4.);
    assert_eq!(doc["recovery"]["call_ended"]["recovery_seconds"], 4.);
    let json = serde_json::to_vec_pretty(doc).unwrap();
    let text = std::str::from_utf8(&json).unwrap();
    assert!(json.len() < 65_536);
    assert!(!text.contains("81934563434571"));
    for internal in ["previous_ram", "recent_ram", "phase_ram", "last_clock", "baselines"] {
        assert!(!text.contains(internal));
    }
}