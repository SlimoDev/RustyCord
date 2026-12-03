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
    s.change(voice(), t);
    let first = s.revision;
    s.sampled(first, process::ProcessSample::default());
    s.change(Input::default(), t);
    assert!(!s.active() && s.pending_call.is_none());
    s.change(
        Input {
            auto_save: true,
            ..voice()
        },
        t,
    );
    s.sampled(first, process::ProcessSample::default());
    assert!(s.latest.is_none());
    s.sampled(s.revision, process::ProcessSample::default());
    s.change(
        Input {
            auto_save: true,
            ..Default::default()
        },
        t,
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
    );
    s.sampled(s.revision, process::ProcessSample::default());
    s.change(Input::default(), t);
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
    );
    s.session = Some(Session::new(t));
    s.sampled(s.revision, process::ProcessSample::default());
    s.change(
        Input {
            phase: Phase::Background,
            ..Default::default()
        },
        t,
    );
    assert!(s.active() && s.monitor.is_none());
    s.sampled(s.revision, process::ProcessSample::default());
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
    lock(&panel.shared).session = Some(Session::new(Instant::now()));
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
                report.add(Phase::Chat, &sampler.sample());
            }
        }
        assert_eq!(report.overall.ui.updates, 120);
        println!(
            "ND_BENCH {}",
            serde_json::json!({"rows":count,"debug":cfg!(debug_assertions),"stats":report.overall})
        );
    }
}
