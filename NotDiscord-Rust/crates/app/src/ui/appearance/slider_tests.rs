#[test]
fn settings_sliders_track_the_mouse_with_shell_dpi_and_interrupted_drag_responses() {
    for desktop in [false, true] {
        for (zoom, dpi, focus) in [
            (1., 1., true),
            (1.25, 1.5, true),
            (1.5, 1., true),
            (0.8, 1., true),
            (1., 1.5, false),
        ] {
            let (mut app, _, _rx) = super::super::tests::harness();
            let ctx = app.ctx.clone();
            let mut state = super::super::tests::signed_in("100");
            state.connection_phase = ConnectionPhase::Synchronized;
            state.selected_channel_kind = "dm".into();
            state.channel_access = ChannelAccess::private();
            state.chat_load = ChatLoad::Loaded;
            app.prefs.discord_layout = desktop;
            app.prefs.zoom = zoom;
            app.theme = Theme::from_preferences(&app.prefs);
            app.theme.apply(&ctx, &app.prefs);
            app.paint_scope = super::super::dialogs::PaintScope::of(&state);
            app.settings_backup = Some(app.prefs.clone());
            app.dialog = Some(Dialog::Settings);
            let frame = |app: &mut NotDiscordUi, events: Vec<egui::Event>| {
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1920., 1080.) / (ctx.zoom_factor() * dpi),
                    )),
                    events,
                    focused: focus,
                    ..Default::default()
                };
                let viewport = raw.viewports.get_mut(&egui::ViewportId::ROOT).unwrap();
                viewport.native_pixels_per_point = Some(dpi);
                viewport.focused = Some(true);
                ctx.run(raw, |ctx| {
                    if ctx.input(|input| input.pointer.primary_down()) {
                        ctx.stop_dragging();
                    }
                    app.handle_interface_zoom_shortcuts(ctx);
                    app.dismiss_outside_overlays(ctx);
                    super::super::input_ownership::begin(app, ctx, &state);
                    app.draw_modal_barrier(ctx);
                    app.draw_shell(ctx, &state);
                    app.draw_overlay_surfaces(ctx, &state);
                })
            };
            for _ in 0..7 {
                frame(&mut app, vec![]);
            }
            for (setting, key) in [
                (slider::Setting::Zoom, "settings-test-slider"),
                (slider::Setting::Text, "settings-test-text-slider"),
            ] {
                let track = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(key)))
                    .unwrap();
                let origin = settings_to_global(&ctx) * track.left_center();
                frame(&mut app, vec![egui::Event::PointerMoved(origin)]);
                frame(&mut app, vec![pointer_button(origin, true)]);
                let mut latest = origin;
                let mut last = setting.pending(&ctx).expect("track press");
                for dx in [0.05, 0.18, 0.36, 0.5, 0.66, 0.83, 1.] {
                    latest = settings_to_global(&ctx)
                        * egui::pos2(track.left() + dx * track.width(), track.center().y);
                    frame(&mut app, vec![egui::Event::PointerMoved(latest)]);
                    let drawn = frame(&mut app, vec![]);
                    if dx == 0.5 || dx == 1. {
                        let x = if dx == 0.5 {
                            track.center().x
                        } else {
                            track.right() - track.height() / 2.5
                        };
                        let expected = settings_to_global(&ctx) * egui::pos2(x, track.center().y);
                        assert!(
                            drawn.shapes.iter().any(|s| s.clip_rect.contains(expected)
                                && matches!(&s.shape,
                                egui::Shape::Circle(c) if c.center.distance(expected) < 2.)),
                            "thumb missing at {expected:?} on {key}"
                        );
                    }
                    let pending = setting.pending(&ctx).expect("held across idle frame");
                    assert!(pending >= last);
                    last = pending;
                }
                if setting == slider::Setting::Zoom {
                    assert_eq!(app.prefs.zoom, zoom);
                }
                frame(&mut app, vec![pointer_button(latest, false)]);
                assert_eq!(setting.pending(&ctx), None);
                for _ in 0..4 {
                    frame(&mut app, vec![]);
                }
                if setting == slider::Setting::Zoom {
                    assert_eq!((last, app.prefs.zoom, ctx.zoom_factor()), (300, 4., 4.));
                } else {
                    assert_eq!((last, app.prefs.chat_size), (22, 22.));
                }
            }
        }
    }
}

#[test]
fn scale_click_applies_but_blur_and_drag_entering_from_outside_do_not() {
    let (mut app, _, _rx) = super::super::tests::harness();
    let ctx = app.ctx.clone();
    app.settings_backup = Some(app.prefs.clone());
    app.dialog = Some(Dialog::Settings);
    for _ in 0..5 {
        settings_frame(&mut app, vec![]);
    }
    let initial = app.prefs.zoom;
    let rect = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings-test-slider")))
        .unwrap();
    let inside = rect.center();
    let outside = inside - egui::vec2(0., rect.height());
    settings_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(outside),
            pointer_button(outside, true),
        ],
    );
    settings_frame(&mut app, vec![egui::Event::PointerMoved(inside)]);
    settings_frame(&mut app, vec![pointer_button(inside, false)]);
    assert_eq!(app.prefs.zoom, initial);
    settings_frame(&mut app, vec![pointer_button(inside, true)]);
    assert!(slider::Setting::Zoom.pending(&ctx).is_some());
    settings_frame(&mut app, vec![egui::Event::WindowFocused(false)]);
    assert!(slider::Setting::Zoom.pending(&ctx).is_none());
    settings_frame(&mut app, vec![pointer_button(inside, false)]);
    assert_eq!(app.prefs.zoom, initial);
    settings_frame(
        &mut app,
        vec![
            egui::Event::PointerMoved(inside),
            pointer_button(inside, true),
            pointer_button(inside, false),
        ],
    );
    assert!((app.prefs.zoom - 2.4).abs() < 0.01);
}
