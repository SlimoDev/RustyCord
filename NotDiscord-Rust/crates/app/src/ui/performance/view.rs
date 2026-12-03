use super::*;

fn mb(value: Option<u64>) -> String {
    value.map_or_else(|| "—".into(), |n| format!("{:.1} MB", n as f64 / 1e6))
}
fn percent(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.1} %"))
}
fn memory_bar(ui: &mut egui::Ui, theme: &theme::Theme, current: process::ProcessSample) {
    let (ram, commit, cpu) = total(&current);
    let frame = egui::Frame::new()
        .fill(theme.panel)
        .corner_radius(12)
        .inner_margin(12);
    frame.show(ui,|ui|{
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui|{
            ui.label(theme::author_text(mb(ram).as_str(),23.));
            ui.label("RAM privada");
            if ram.is_some_and(|n|n>TARGET) {ui.label("Por encima de la referencia");}
        });
        if let Some(n)=ram {
            let (track,_) = ui.allocate_exact_size(egui::vec2(ui.available_width(),10.),egui::Sense::hover());
            let pos=|bytes:u64|track.left()+track.width()*(bytes as f32/n.max(TARGET) as f32);
            let part=|from,to,color| {
                if to>from {
                    let rect=egui::Rect::from_min_max(egui::pos2(pos(from),track.top()),egui::pos2(pos(to),track.bottom()));
                    ui.painter().rect_filled(rect,4.,color);
                }
            };
            ui.painter().rect_filled(track,4.,theme.surface);
            let client=current.client.private_working_set_bytes.unwrap_or(0);
            part(0,client,theme.accent);
            part(client,n,egui::Color32::from_rgb(45,188,162));
            if n>TARGET {
                ui.painter().vline(pos(TARGET),track.y_range(),egui::Stroke::new(2_f32,theme.ink));
            }
        } else {
            ui.label("No se pudo medir toda la RAM privada. Esta muestra se excluye del total.");
        }
        ui.horizontal_wrapped(|ui|{
            ui.colored_label(theme.accent,"●");
            ui.label(format!("Cliente   {}",mb(current.client.private_working_set_bytes)));
            ui.colored_label(egui::Color32::from_rgb(45,188,162),"●");
            if current.media_complete {
                ui.label(format!("Multimedia ({})   {}",current.media_processes,mb(current.media.private_working_set_bytes)));
            } else {ui.label("Multimedia · lectura incompleta");}
        });
        ui.horizontal_wrapped(|ui|{
            ui.label(format!("CPU total   {}",percent(cpu))).on_hover_text(format!(
                "Sobre todos los procesadores lógicos. Cliente {} · Multimedia {}. Requiere dos lecturas.",
                percent(current.client.cpu_percent), percent(current.media.cpu_percent)));
            ui.label(format!("Memoria comprometida   {}",mb(commit)))
                .on_hover_text(format!(
                    "Memoria privada respaldada por Windows. Cliente {} · Multimedia {}.",
                    mb(current.client.private_commit_bytes),
                    mb(current.media.private_commit_bytes.filter(|_| current.media_complete))
                ));
        });
    });
}

fn seconds(value: f64) -> String {
    if value < 60. {
        format!("{value:.1} s")
    } else {
        let whole = value as u64;
        format!("{} min {:02} s", whole / 60, whole % 60)
    }
}

fn exposure(ui: &mut egui::Ui, s: &Stats) {
    if s.observed_seconds > 0. {
        ui.label(format!(
            "Tiempo estimado sobre 200 MB · {} en total · Racha máxima {}",
            seconds(s.over_target_seconds),
            seconds(s.longest_over_target_seconds)
        ))
        .on_hover_text(format!(
            "Tiempo estimado entre dos lecturas completas consecutivas de la misma actividad. Cobertura de intervalos válidos: {}.",
            seconds(s.observed_seconds)
        ));
    } else {
        ui.small("Sin intervalos completos para estimar la duración.");
    }
}

fn recovery_row(ui: &mut egui::Ui, title: &str, r: recovery::Recovery) {
    use recovery::Status;
    let result = match r.status {
        Status::NoBaseline => "Sin referencia previa para esta actividad".into(),
        Status::Observing => "Midiendo el regreso".into(),
        Status::Recovered => format!("Regreso en {}", seconds(r.recovery_seconds.unwrap_or_default())),
        Status::Interrupted => "Seguimiento interrumpido".into(),
        Status::NotRecovered => "Sin regreso confirmado al terminar".into(),
    };
    ui.label(format!("{title} · {} · {result}", r.phase.label()));
    if r.baseline_bytes.is_some() {
        let observed = r.observed_seconds.map_or_else(String::new, |duration| {
            format!(" · Observado hasta {}", seconds(duration))
        });
        ui.small(format!(
            "Nivel previo {} · Hasta {} con margen{observed}",
            mb(r.baseline_bytes),
            mb(r.threshold_bytes),
        ))
        .on_hover_text("Se usa la mediana de tres lecturas previas de la misma actividad, con un margen del 10 % o 5 MB, el mayor de los dos. Dos lecturas seguidas dentro del margen confirman el regreso.");
    }
}

fn summary(ui: &mut egui::Ui, title: &str, s: &Summary) {
    let secs = s.duration.as_secs();
    ui.label(theme::author_text(
        &format!("{title}   ·   {} min {:02} s", secs / 60, secs % 60),
        16.,
    ));
    let stats = &s.stats;
    let r = &stats.resident_private_bytes;
    if r.count > 0 {
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Mín. {}", mb(Some(r.min as u64))));
            ui.label(format!("Media {}", mb(Some(r.mean as u64))));
            ui.label(format!("P95 {}", mb(stats.p95_private_resident_bytes)))
                .on_hover_text("Percentil 95 de las últimas 600 lecturas válidas.");
            ui.strong(format!("Pico {}", mb(Some(r.peak as u64))));
        });
    }
    ui.small(format!(
        "{} de {} lecturas completas · {} sobre 200 MB",
        r.count, stats.attempts, stats.over_target
    ));
    exposure(ui, stats);
    if s.phases.iter().filter(|(_, phase)| phase.attempts > 0).count() > 1 {
        egui::CollapsingHeader::new("Por actividad")
            .id_salt(title)
            .default_open(true)
            .show(ui, |ui| {
                let phases = s.phases.iter().filter(|(_, stats)| stats.attempts > 0);
                if ui.available_width() >= 460. {
                    egui::Grid::new(("performance-by-activity", title))
                        .num_columns(4).spacing(egui::vec2(14., 6.)).striped(true)
                        .show(ui, |ui| {
                            for label in ["Actividad", "P95", "Sobre 200 MB", "Racha máx."] {
                                ui.label(theme::author_text(label, 13.));
                            }
                            ui.end_row();
                            for (phase, stats) in phases {
                                ui.label(phase.label());
                                ui.label(mb(stats.p95_private_resident_bytes))
                                    .on_hover_text("Percentil 95 de las últimas 600 lecturas completas de esta actividad.");
                                for value in [stats.over_target_seconds, stats.longest_over_target_seconds] {
                                    if stats.observed_seconds > 0. {
                                        ui.label(seconds(value)).on_hover_text(format!(
                                            "Duración estimada sobre {} de intervalos válidos.", seconds(stats.observed_seconds)));
                                    } else {
                                        ui.label("—").on_hover_text("Faltan lecturas consecutivas de esta actividad.");
                                    }
                                }
                                ui.end_row();
                            }
                        });
                    return;
                }
                for (phase, stats) in phases {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(phase.label());
                        ui.label(format!("P95 {}", mb(stats.p95_private_resident_bytes)))
                            .on_hover_text("Últimas 600 lecturas completas de esta actividad.");
                        exposure(ui, stats);
                    });
                }
            });
    }
    if let Some(r) = s.recovery {
        if let Some(r) = r.share_stopped {
            recovery_row(ui, "Al dejar de compartir", r);
        }
        if let Some(r) = r.call_ended {
            recovery_row(ui, "Al colgar", r);
        }
    }
    let d = &stats.ui;
    if d.updates > 0 {
        ui.label(format!(
            "Interfaz   {:.2} ms de media · {:.1} ms de pico",
            d.mean_ms, d.peak_ms
        ));
        ui.small(format!("{} de {} actualizaciones tardaron más de 16,7 ms",d.over_16_67_ms,d.updates))
            .on_hover_text("Tiempo de preparación de la interfaz visible. Excluye la espera y la presentación en GPU.");
    }
}

impl NotDiscordUi {
    pub(in crate::ui) fn draw_performance(&mut self, ui: &mut egui::Ui) {
        let panel = &mut self.performance;
        if panel.unavailable {
            ui.label("No se pudo iniciar la medición de Windows.");
            return;
        }
        let now = Instant::now();
        let (current, call, session, monitor, notice, phase) = {
            let state = lock(&panel.shared);
            let summary = |s: &Option<Session>| s.as_ref().map(|s| s.summary(now));
            (
                state.latest,
                summary(&state.call),
                summary(&state.session),
                summary(&state.monitor),
                state.notice,
                state.input.phase,
            )
        };
        ui.spacing_mut().item_spacing.y = 8.;
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::author_text("Uso de NotDiscord", 18.));
            ui.label(format!("{}   ·   Cada 3 s", phase.label()));
        });
        if let Some(s) = current {
            memory_bar(ui, &self.theme, s);
        } else {
            ui.label("Esperando la primera lectura…");
        }
        ui.small("Referencias de RAM privada · 60–90 MB en reposo · 200 MB en llamada con pantalla compartida.");
        let live_call = call.as_ref().filter(|c| !c.finished);
        let recording = session.as_ref().filter(|s| !s.finished);
        if let Some(c) = live_call {
            summary(ui, "Esta llamada", c);
        } else if recording.is_none()
            && let Some(m) = monitor.as_ref()
        {
            summary(ui, "Desde que abriste el panel", m);
        }
        if let Some(s) = recording {
            summary(ui, "Mediendo", s);
        }
        ui.horizontal_wrapped(|ui| {
            let enabled = panel.worker.is_some();
            if recording.is_some() {
                if ui
                    .add(theme::primary(&self.theme, "Detener y guardar"))
                    .clicked()
                {
                    lock(&panel.shared).finish(now);
                    panel.wake();
                }
            } else if ui
                .add_enabled(
                    enabled,
                    theme::primary(&self.theme, "Medir y guardar 30 min"),
                )
                .clicked()
            {
                let mut state = lock(&panel.shared);
                state.notice = None;
                state.session = Some(Session::manual(now));
                state.revision = state.revision.wrapping_add(1);
                drop(state);
                panel.wake();
            }
            if let Some(c) = call.as_ref()
                && c.stats.attempts > 0
                && ui.button("Guardar llamada").clicked()
            {
                let mut state = lock(&panel.shared);
                state.pending_call = state.call.as_ref().map(|c| c.file(CALL_FILE, now));
                state.notice = Some("Guardando llamada…");
                drop(state);
                panel.wake();
            }
            if ui
                .button("Copiar ruta")
                .on_hover_text("Carpeta local de los informes JSON")
                .clicked()
            {
                ui.ctx().copy_text(
                    self.data_dir
                        .to_string_lossy()
                        .trim_start_matches(r"\\?\")
                        .to_owned(),
                );
            }
        });
        if let Some(text) = notice {
            ui.label(text);
        }
        if let Some(c) = call.as_ref().filter(|c| c.finished) {
            egui::CollapsingHeader::new("Última llamada").show(ui, |ui| summary(ui, "Llamada", c));
        }
        if let Some(s) = session.as_ref().filter(|s| s.finished) {
            egui::CollapsingHeader::new("Última medición").show(ui, |ui| {
                summary(ui, "Medición", s);
                if s.stats.attempts > 0 && ui.button("Volver a guardar").clicked() {
                    let mut state = lock(&panel.shared);
                    state.pending_session =
                        state.session.as_ref().map(|s| s.file(SESSION_FILE, now));
                    drop(state);
                    panel.wake();
                }
            });
        }
        theme::toggle_row(
            ui,
            &self.theme,
            "Guardar al terminar cada llamada",
            "Opcional. Pulsa Guardar cambios para activarlo. Sustituye solo el último resumen local de llamada.",
            &mut self.prefs.save_local_call_metrics,
        );
        ui.small("Medir y guardar sigue al cerrar Ajustes. No salgas de la aplicación ni cambies de cuenta hasta terminar. Solo se guardan contadores locales, sin mensajes, nombres ni envíos.");
        ui.collapsing("Archivos y alcance",|ui|{
            ui.label("Cada informe sustituye al anterior de su tipo. El resumen agrupa los cambios de actividad observados por el panel.");
            ui.label(format!("Medición   {SESSION_FILE}"));
            ui.label(format!("Llamada   {CALL_FILE}"));
            ui.small("1 MB = 1.000.000 bytes. Las páginas compartidas y la GPU quedan fuera. Las lecturas cada 3 s pueden omitir picos.");
        });
    }
}
