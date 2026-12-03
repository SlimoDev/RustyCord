use super::*;
use crate::ui::tests::harness;

struct Fixture {
    app: NotDiscordUi,
    state: AppSnapshot,
    ids: Vec<egui::TextureId>,
}

impl Fixture {
    fn new() -> Self {
        let (mut app, _, _) = harness();
        let mut state = AppSnapshot {
            view: "chat".into(),
            selected_channel_id: "200".into(),
            signed_in: true,
            channel_access: ChannelAccess::private(),
            ..Default::default()
        };
        let mut ids = Vec::new();
        let mut messages = Vec::new();
        for n in 0..60 {
            let mut m = ChatMessage {
                channel_id: "200".into(),
                id: (300 + n).to_string(),
                author: Person {
                    id: "100".into(),
                    name: "Luna".into(),
                    ..Default::default()
                },
                timestamp: "2026-10-20T10:00:00Z".parse().unwrap(),
                content: format!("Fotos {n}"),
                ..Default::default()
            };
            if n % 15 == 0 {
                for tint in [Color32::RED, Color32::GREEN, Color32::BLUE] {
                    let id = (900 + ids.len()).to_string();
                    let url = format!("https://cdn.discordapp.com/attachments/200/{id}/photo.png");
                    ids.push(app.pictures.seed_card(
                        &app.ctx,
                        &url,
                        egui::ColorImage::new([360, 220], vec![tint; 360 * 220]),
                    ));
                    m.attachments.push(notdiscord_core::models::ChatAttachment {
                        id,
                        url,
                        name: "photo.png".into(),
                        width: 360,
                        height: 220,
                        content_type: Some("image/png".into()),
                        ..Default::default()
                    });
                }
            }
            messages.push(m);
        }
        state.messages = messages.into();
        app.scroll_bottom = false;
        app.pending_scroll = Some(446.);
        let mut fixture = Self { app, state, ids };
        for _ in 0..4 {
            fixture.frame();
        }
        fixture
    }

    fn set(&mut self, n: usize, zoom: f32) {
        let app = &mut self.app;
        app.prefs.discord_layout = n % 2 != 0;
        app.prefs.compact = n % 3 == 1;
        app.prefs.spacious = n % 3 == 2;
        app.prefs.compact_messages = n % 4 < 2;
        app.prefs.message_spacing = Some([0, 8, 24][n % 3]);
        app.prefs.zoom = zoom;
        app.theme = Theme::from_preferences(&app.prefs);
        app.theme.apply(&app.ctx, &app.prefs);
    }

    fn frame(&mut self) -> egui::FullOutput {
        let ctx = self.app.ctx.clone();
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 1600.) / ctx.zoom_factor(),
                )),
                ..Default::default()
            },
            |ctx| {
                prepare_composer_input(ctx);
                egui::CentralPanel::default().show(ctx, |ui| self.app.draw_chat(ui, &self.state));
            },
        )
    }

    fn at_top(&self, output: &egui::FullOutput) -> Option<(usize, f32)> {
        let viewport = self
            .app
            .ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::new("history-viewport")))
            .unwrap();
        output.shapes.iter().find_map(|shape| {
            let egui::Shape::Mesh(mesh) = &shape.shape else {
                return None;
            };
            let index = self.ids.iter().position(|id| *id == mesh.texture_id)?;
            let r = mesh.calc_bounds();
            (r.top() <= viewport.top() && viewport.top() < r.bottom())
                .then_some((index, (viewport.top() - r.top()) / r.height()))
        })
    }
}

#[test]
fn settings_reflow_keeps_the_same_attachment_at_the_reading_line() {
    let mut f = Fixture::new();
    let initial = f.frame();
    let (index, fraction) = f.at_top(&initial).unwrap();
    assert_eq!(index, 1);
    for (n, zoom) in [1., 4., 1., 0.8, 2., 3., 4., 1.25, 1.]
        .into_iter()
        .enumerate()
    {
        f.set(n, zoom);
        for _ in 0..3 {
            let out = f.frame();
            let (now, y) = f
                .at_top(&out)
                .unwrap_or_else(|| panic!("no card at zoom {zoom}"));
            assert_eq!(now, index, "different card at zoom {zoom}");
            assert!((y - fraction).abs() < 0.035, "{fraction} -> {y} at {zoom}");
            assert_eq!(f.app.pictures.pending_fixture_requests(), 0);
            assert!(
                !out.textures_delta
                    .set
                    .iter()
                    .any(|(id, _)| f.ids.contains(id))
            );
        }
    }
}

#[test]
#[ignore = "separate processes for each offline settings comparison"]
fn settings_reflow_benchmark() {
    let mut f = Fixture::new();
    let mode = std::env::var("ND_REFLOW_MODE").unwrap_or_else(|_| "scale".into());
    let mut sampler = crate::performance_process::ProcessSampler::default();
    let mut ram = || sampler.sample().client.private_working_set_bytes.unwrap();
    let before = ram();
    let mut peak = before;
    let mut times = Vec::new();
    let mut drift = 0;
    let mut max_error = 0_f32;
    let first = f.frame();
    let (target, fraction) = f.at_top(&first).unwrap();
    for step in 0..120 {
        // 'row' deliberately keeps only the old message-level reference.
        let zoom = if mode == "density" {
            1.
        } else {
            [1., 1.25, 1.5, 2., 3., 4.][step % 6]
        };
        if mode == "row" {
            f.app.media_reading = Default::default();
        }
        let start = std::time::Instant::now();
        if mode != "steady" {
            f.set(step, zoom);
        }
        let out = f.frame();
        times.push(start.elapsed().as_secs_f64() * 1000.);
        match f.at_top(&out) {
            Some((id, y)) if id == target => max_error = max_error.max((fraction - y).abs()),
            _ => drift += 1,
        }
        assert!(
            !out.textures_delta
                .set
                .iter()
                .any(|(id, _)| f.ids.contains(id))
        );
        assert_eq!(f.app.pictures.pending_fixture_requests(), 0);
        peak = peak.max(ram());
    }
    f.set(0, 1.);
    for _ in 0..10 {
        f.frame();
    }
    let after = ram();
    times.sort_by(f64::total_cmp);
    println!(
        "ND_SETTINGS {}",
        serde_json::json!({"mode":mode,"changes":120,
        "p50_ms":times[59], "p95_ms":times[113], "peak_bytes":peak, "before_bytes":before,
        "after_bytes":after,"wrong_attachment":drift, "max_fraction_error":max_error})
    );
    if mode != "row" {
        assert_eq!(drift, 0);
    }
}
