use super::*;

mod display;
mod slider;

// Keep existing section IDs stable for the download-limit shortcut and the
// performance sampler. Profiles is never opened by a stale or unknown ID.
const PROFILE_PAGE: usize = 5;
const SETTINGS_PAGES: [(usize, &str); 6] = [
    (0, "Interfaz"),
    (PROFILE_PAGE, "Perfiles"),
    (1, "Colores"),
    (2, "Multimedia"),
    (3, "Actividad"),
    (performance::PAGE, "Rendimiento"),
];

fn settings_section_id() -> egui::Id {
    egui::Id::new("appearance-section")
}

fn settings_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("settings-dialog"))
}

fn color_editor_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Foreground, egui::Id::new("color-editor"))
}

fn settings_opening_zoom_id() -> egui::Id {
    egui::Id::new("settings-opening-zoom")
}

type Palette = (Option<Color32>, Option<Color32>, Option<Color32>, u32, bool, bool, bool, u8);

fn settings_palette_id() -> egui::Id {
    egui::Id::new("settings-palette")
}

fn settings_transform(open_zoom: f32, current_zoom: f32) -> egui::emath::TSTransform {
    let scale = if open_zoom.is_finite() && current_zoom.is_finite() && current_zoom > 0. {
        open_zoom / current_zoom
    } else {
        1.
    };
    egui::emath::TSTransform::from_scaling(scale)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ColorField { Background, Separator, Accent }
impl ColorField {
    fn label(self) -> &'static str {
        match self {
            Self::Background => "Color base de toda la interfaz · #RRGGBB",
            Self::Separator => "Color de líneas separadoras · #RRGGBB",
            Self::Accent => "Color de acento · #RRGGBB",
        }
    }
    fn value(self, prefs: &mut Preferences) -> &mut String {
        match self {
            Self::Background => &mut prefs.background,
            Self::Separator => &mut prefs.separator,
            Self::Accent => &mut prefs.accent_color,
        }
    }
}
fn hex_color([red, green, blue]: [u8; 3]) -> String { format!("#{red:02X}{green:02X}{blue:02X}") }
/// Child of the settings transaction: it edits the parent's draft live and
/// keeps only what it needs to give that field back when cancelled.
pub(super) struct ColorEditor {
    field: ColorField,
    original: String,
    applied: String,
    hsva: egui::ecolor::Hsva,
    rgb: [u8; 3],
    hex: String,
}
impl ColorEditor {
    fn new(field: ColorField, value: &str) -> Self {
        let color = theme::parse_color(value).unwrap_or(Color32::GRAY);
        let rgb = [color.r(), color.g(), color.b()];
        Self { field, original: value.to_owned(), applied: value.to_owned(),
            hsva: egui::ecolor::Hsva::from_srgb(rgb), rgb, hex: hex_color(rgb) }
    }
    /// Conversions run only from the control the user touched. Hue and
    /// saturation survive grays and black, where sRGB cannot carry them.
    fn set_rgb(&mut self, rgb: [u8; 3]) {
        let mut next = egui::ecolor::Hsva::from_srgb(rgb);
        if next.s == 0. || next.v == 0. { next.h = self.hsva.h; }
        if next.v == 0. { next.s = self.hsva.s; }
        self.hsva = next;
        self.rgb = rgb;
    }
}
impl NotDiscordUi {
    pub(super) fn handle_interface_zoom_shortcuts(&mut self, ctx: &egui::Context) {
        let settings = matches!(self.dialog, Some(Dialog::Settings));
        let allow_steps = settings || !self.background_blocked();
        let zoom = ctx.input_mut(|input| {
            use egui::{Key, Modifiers};
            // The zoom slider and text field keep their point scale during any
            // active pointer gesture, including when keys are also pressed.
            if input.pointer.any_down() { return None; }
            if input.consume_key(Modifiers::CTRL, Key::Num0) {
                Some(theme::NORMAL_ZOOM)
            } else if allow_steps && (input.consume_key(Modifiers::CTRL, Key::Plus)
                || input.consume_key(Modifiers::CTRL, Key::Equals))
            {
                Some(self.prefs.zoom + 0.1)
            } else if allow_steps && input.consume_key(Modifiers::CTRL, Key::Minus) {
                Some(self.prefs.zoom - 0.1)
            } else {
                None
            }
        });
        if let Some(zoom) = zoom {
            let zoom = theme::normalize_zoom(zoom);
            let changed = zoom != self.prefs.zoom;
            self.prefs.zoom = zoom;
            if !settings {
                if changed && self.settings_backup.is_none() {
                    let _ = self.prefs.save(&self.data_dir);
                }
                ctx.set_zoom_factor(zoom);
            }
        }
    }

    pub(super) fn clear_appearance_preview(ctx: &egui::Context) {
        ctx.data_mut(|data| {
            if data.get_temp::<usize>(settings_section_id()) == Some(PROFILE_PAGE) {
                data.remove::<usize>(settings_section_id());
            }
            data.remove::<f32>(settings_opening_zoom_id());
            data.remove::<Palette>(settings_palette_id());
            slider::Setting::clear(data);
        });
        ctx.set_transform_layer(settings_layer(), egui::emath::TSTransform::IDENTITY);
        ctx.set_transform_layer(color_editor_layer(), egui::emath::TSTransform::IDENTITY);
    }

    fn color_row(&mut self, ui: &mut egui::Ui, field: ColorField) {
        ui.label(field.label());
        ui.horizontal(|ui| {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(28., 22.), egui::Sense::click());
            if let Some(color) = theme::parse_color(field.value(&mut self.prefs)) { ui.painter().rect_filled(rect, 4., color); }
            ui.painter().rect_stroke(rect, 4., egui::Stroke::new(1_f32, self.theme.line), egui::StrokeKind::Inside);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Cambiar color"));
            if response.on_hover_text("Cambiar color").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.color_editor = Some(ColorEditor::new(field, field.value(&mut self.prefs)));
            }
            ui.add(bordered(egui::TextEdit::singleline(field.value(&mut self.prefs))).submit_action("appearance-save"));
        });
    }
    /// Restores only the field being edited; the parent keeps its other changes.
    pub(super) fn cancel_color_editor(&mut self) {
        if let Some(editor) = self.color_editor.take() { *editor.field.value(&mut self.prefs) = editor.original; }
    }
    fn draw_color_editor(&mut self, ctx: &egui::Context, bounds: egui::Rect, transform: egui::emath::TSTransform) {
        let layer = color_editor_layer();
        let Some(mut editor) = self.color_editor.take() else {
            ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
            return;
        };
        // Reset and presets rewrite the draft: this opening no longer owns it.
        if *editor.field.value(&mut self.prefs) != editor.applied {
            ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
            return;
        }
        ctx.set_transform_layer(layer, transform);
        ctx.memory_mut(|memory| memory.set_modal_layer(layer));
        let (mut open, mut accept, mut cancel, mut changed) = (true, false, false, false);
        egui::Window::new("Cambiar color").id(egui::Id::new("color-editor")).order(egui::Order::Foreground)
            .open(&mut open).collapsible(false).resizable(false)
            .pivot(egui::Align2::CENTER_CENTER).default_pos(bounds.center()).constrain_to(bounds.shrink(8.))
            .show(ctx, |ui| {
                ui.label(RichText::new(editor.field.label()).small().color(self.theme.muted));
                if egui::color_picker::color_picker_hsva_2d(ui, &mut editor.hsva, egui::color_picker::Alpha::Opaque) {
                    editor.rgb = editor.hsva.to_srgb();
                    editor.hex = hex_color(editor.rgb);
                    changed = true;
                }
                ui.add_space(4.);
                ui.horizontal(|ui| {
                    let mut rgb = editor.rgb;
                    let mut touched = false;
                    for (channel, prefix) in rgb.iter_mut().zip(["R ", "G ", "B "]) {
                        touched |= ui.add(egui::DragValue::new(channel).range(0..=255).prefix(prefix)).changed();
                    }
                    if touched {
                        editor.set_rgb(rgb);
                        editor.hex = hex_color(rgb);
                        changed = true;
                    }
                });
                let hex = ui.add(bordered(egui::TextEdit::singleline(&mut editor.hex).desired_width(96.)).submit_action("color-apply"));
                let valid = theme::parse_color(&editor.hex);
                if hex.changed() && let Some(color) = valid {
                    // Keep the typed buffer as is; only the draft takes the new color.
                    editor.set_rgb([color.r(), color.g(), color.b()]);
                    changed = true;
                }
                if valid.is_none() { ui.colored_label(ui.visuals().error_fg_color, "Usa el formato #RRGGBB."); }
                ui.separator();
                ui.horizontal(|ui| {
                    let submitted = super::input_ownership::take_action(ctx, "color-apply");
                    accept = (ui.add_enabled(valid.is_some(), egui::Button::new("Aplicar")).clicked() || submitted) && valid.is_some();
                    cancel = ui.button("Cancelar").clicked();
                });
            });
        if changed {
            let value = hex_color(editor.rgb);
            editor.applied = value.clone();
            *editor.field.value(&mut self.prefs) = value;
        }
        if accept { ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY); return; }
        self.color_editor = Some(editor);
        if cancel || !open {
            self.cancel_color_editor();
            ctx.set_transform_layer(layer, egui::emath::TSTransform::IDENTITY);
        }
    }
    pub(super) fn media_error_link(&mut self, ui: &mut egui::Ui, error: &str) -> bool {
        if super::media_limit::is_limit_error(error) {
            let response = ui.link(error).on_hover_text("Cambiar el límite de descarga de imágenes y GIFs");
            #[cfg(test)]
            ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("image-limit-warning-link"), response.rect));
            if response.clicked() {
                if !matches!(self.dialog, Some(Dialog::Settings)) {
                    self.settings_backup = Some(self.prefs.clone());
                    self.dialog = Some(Dialog::Settings);
                }
                ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("settings-focus-image-limit"), true));
                ui.ctx().send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
                return true;
            }
        } else {
            ui.label(RichText::new(error).small().color(self.theme.muted));
        }
        false
    }
    pub(super) fn open_profile_settings(&mut self) {
        if self.settings_backup.is_none() {
            self.settings_backup = Some(self.prefs.clone());
        }
        self.ctx.data_mut(|data| {
            data.remove::<bool>(egui::Id::new("settings-focus-image-limit"));
            data.insert_temp(settings_section_id(), PROFILE_PAGE);
        });
        self.dialog = Some(Dialog::Settings);
    }

    pub(super) fn draw_appearance_settings(
        &mut self,
        ctx: &egui::Context,
        state: &AppSnapshot,
        open: &mut bool,
    ) {
        // Avoid cloning and reinstalling the global style for unchanged controls.
        let palette = |p: &Preferences| (
            theme::parse_color(&p.background), theme::parse_color(&p.separator),
            theme::parse_color(&p.accent_color), p.opacity.to_bits(),
            p.compact, p.reduce_motion, p.discord_layout, p.palette_id,
        );
        let paint_key = settings_palette_id();
        let current_zoom = ctx.zoom_factor();
        let opening_zoom =
            ctx.data_mut(|data| *data.get_temp_mut_or_insert_with(settings_opening_zoom_id(), || current_zoom));
        let screen = ctx.content_rect();
        // Keep room for the settings controls and footer if the main window
        // is already zoomed in too far for the settings window to fit.
        let unzoomed = screen.size() * current_zoom;
        let fit_zoom = (unzoomed.x / 440.).min(unzoomed.y / 420.).max(0.1);
        let transform = settings_transform(opening_zoom.min(fit_zoom), current_zoom);
        // Transform both paint and hit testing. The window keeps the physical
        // geometry it had when opened; the shell uses the current global zoom.
        ctx.set_transform_layer(settings_layer(), transform);
        let bounds = transform.inverse() * screen;
        let available = bounds.size();
        let maximum = (available - egui::vec2(64., 128.)).max(egui::vec2(264., 160.));
        let initial = egui::vec2(712., 616.).min(maximum);
        let mut close = false;
        egui::Window::new(format!("Ajustes  ·  {}", crate::updates::installed_label()))
            .order(egui::Order::Foreground)
            .id(egui::Id::new("settings-dialog"))
            .open(open).default_size(initial).max_size(maximum)
            .default_pos(bounds.center() - (initial + egui::vec2(32., 80.)) * 0.5)
            .constrain_to(bounds.shrink(8.)).resizable(true).collapsible(false)
            .show(ctx, |ui| {
                let section_id = settings_section_id();
                let mut page = ctx.data(|d| {
                    if d.get_temp::<bool>(egui::Id::new("settings-focus-image-limit")).unwrap_or(false) {
                        2
                    } else {
                        d.get_temp::<usize>(section_id)
                            .filter(|id| SETTINGS_PAGES.iter().any(|(page, _)| id == page)).unwrap_or(0)
                    }
                });
                let sidebar = self.prefs.discord_layout && ui.available_width() >= 630. && ui.available_height() >= 412.;
                if !sidebar { ui.horizontal_wrapped(|ui| {
                    for (i, title) in SETTINGS_PAGES {
                        let response = theme::tab(ui, &self.theme, title, page == i);
                        #[cfg(test)]
                        if i == PROFILE_PAGE { ctx.data_mut(|d| d.insert_temp(egui::Id::new("settings-profiles-tab"), response.rect)); }
                        if response.clicked() { page = i; }
                    }
                    self.draw_voice_settings_shortcut(ui);
                }); }
                let area_height = (ui.available_height() - 68.).clamp(36., 548.);
                ui.horizontal_top(|ui| {
                if sidebar {
                    egui::Frame::new().fill(self.theme.panel.to_opaque()).inner_margin(10).corner_radius(10).show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(138.);
                            ui.set_min_height((area_height - 20.).max(0.));
                            ui.label(theme::author_text("APLICACIÓN", 12.).color(self.theme.muted));
                            ui.add_space(8.);
                            for (i, name) in SETTINGS_PAGES {
                                let (rect, response) = ui.allocate_exact_size(egui::vec2(138., 34.), egui::Sense::click());
                                #[cfg(test)]
                                if i == PROFILE_PAGE { ctx.data_mut(|d| d.insert_temp(egui::Id::new("settings-profiles-tab"), rect)); }
                                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, page == i, name));
                                if response.clicked() { page = i; }
                                if page == i || response.hovered() || response.has_focus() {
                                    ui.painter().rect_filled(rect, 6, if page == i { self.theme.selected } else { self.theme.hover });
                                }
                                ui.painter().text(rect.left_center() + egui::vec2(10., 0.), egui::Align2::LEFT_CENTER,
                                    name, egui::FontId::proportional(15.), if page == i { self.theme.ink } else { self.theme.muted });
                            }
                            self.draw_voice_settings_shortcut(ui);
                        });
                    });
                    ui.add_space(8.);
                }
                ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ctx.data_mut(|d| d.insert_temp(section_id, page));
                ui.add_space(8.);
                let footer = if page != PROFILE_PAGE && ui.available_width() < 380. { 104. } else { 60. };
                // Account for wrapped tabs and the window title in the same logical
                // coordinate space as the opening zoom.
                let body_height = (area_height + 60. - footer).clamp(36., if sidebar { 540. } else { 516. });
                theme::vertical_scroll(ui).id_salt(("appearance-settings-scroll",page))
                    .auto_shrink([false,false]).max_height(body_height).show(ui, |ui| {
                    match page {
                    0 => {
                        self.display_options(ui);

                        ui.add_space(4.);
                        theme::toggle_row(ui, &self.theme, "Cerrar a la bandeja de Windows",
                            "Al cerrar con X o Alt+F4 siguen activos la llamada, el micrófono, la cámara y la pantalla que compartas. Para terminar, elige Salir de NotDiscord.", &mut self.prefs.close_to_tray);
                        theme::toggle_row(ui, &self.theme, "Emojis en color",
                            "Usa los emojis de Windows en nombres y estados.", &mut self.prefs.color_name_emojis);
                        theme::toggle_row(ui, &self.theme, "Emojis ligeros durante llamadas",
                            "Prepara los emojis nuevos de las listas y del historial en hasta 64 píxeles. El cursor y las vistas previas conservan la nitidez habitual.",
                            &mut self.prefs.lightweight_call_emojis);
                        theme::toggle_row(ui, &self.theme, "Etiquetas de servidor",
                            "Muestra la etiqueta junto al nombre cuando hay espacio.", &mut self.prefs.show_server_tags);
                        theme::toggle_row(ui, &self.theme, "Resaltar perfiles",
                            "Destaca la fila al pasar el cursor.", &mut self.prefs.highlight_profiles);
                        theme::toggle_row(ui, &self.theme, "Modo ligero",
                            "Omite emblemas, fondos de nombre y portadas de juegos.", &mut self.prefs.lightweight_appearance);
                        theme::toggle_row(ui, &self.theme, "Reducir movimiento",
                            "Detiene las animaciones automáticas. Puedes reproducir GIF manualmente.", &mut self.prefs.reduce_motion);
                    }
                    1 => {
                        ui.label(RichText::new("Vista previa de colores").strong());
                        self.palette_choices(ui);
                        ui.label("Propio conserva tus colores. Cancelar recupera el tema anterior.");
                        for field in [ColorField::Background, ColorField::Separator, ColorField::Accent] {
                            ui.add_enabled_ui(self.prefs.palette_id == 0 || field == ColorField::Accent, |ui| self.color_row(ui, field));
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (name, bg, line, accent) in [("NotDiscord", "#232733", "#393F50", "#5865F2"), ("Discord", "#313338", "#45474D", "#5865F2"), ("Noche azul", "#13263A", "#36516A", "#54BDFF"), ("Bosque", "#142B25", "#386652", "#60D49A"), ("Claro", "#F1F3F6", "#ABB4C1", "#4055CB")] {
                                if ui.button(name).clicked() { self.prefs.palette_id = 0; self.prefs.background = bg.into(); self.prefs.separator = line.into(); self.prefs.accent_color = accent.into(); }
                            }
                        });
                        ui.add(egui::Slider::new(&mut self.prefs.opacity, 0.2..=1.).step_by(0.01).text("Opacidad de fondos"));
                        ui.label(RichText::new("La transparencia de los fondos permite ver las ventanas de detrás. El texto, los iconos y los medios conservan su opacidad.").small().color(self.theme.muted));
                        let mut blur = self.prefs.blur_fraction();
                        if ui.add(egui::Slider::new(&mut blur, 0.0..=1.0).step_by(0.01).fixed_decimals(2).text("Intensidad de desenfoque")).changed() { self.prefs.set_blur_fraction(blur); }
                        ui.label(RichText::new("Mezcla gradualmente el fondo original con el desenfoque de Windows. El texto, las líneas y los medios permanecen nítidos. Con fondos opacos el efecto no se activa.").small().color(self.theme.muted));
                        if let Some(error) = &self.backdrop.error { ui.colored_label(ui.visuals().error_fg_color, error); }
                        ui.separator();
                    }
                    2 => {
                        ui.horizontal_wrapped(|ui| {
                            if ui.button("Dispositivos de voz y vídeo…").clicked() { self.open_media(super::voice::MediaTarget::Audio); }
                            if ui.button("Sonidos de eventos").clicked() { self.dialog = Some(Dialog::Sounds); }
                        });
                        ui.separator();
                        theme::toggle_row(ui, &self.theme, "Permitir animaciones GIF y emojis personalizados",
                            "Un solo GIF se reproduce a la vez. Los emojis animados se activan al pasar el cursor.", &mut self.prefs.allow_gif_playback);
                        theme::toggle_row(ui, &self.theme, "Previsualizar GIF al pasar el cursor",
                            "Anima la tarjeta del selector mientras la señalas. Requiere permitir animaciones y desactivar Reducir movimiento.", &mut self.prefs.gif_hover_preview);
                        let limit_setting = ui.group(|ui| {
                            ui.label("Descarga de imágenes y GIFs");
                            ui.add(egui::Slider::new(&mut self.prefs.image_download_limit_mib, 1..=super::media_limit::MAX_MIB).suffix(" MiB").text("Límite por archivo"));
                            ui.label(RichText::new("Se aplica a vistas previas, reproducción, visor, copia y guardado de originales. Los límites de resolución y fotogramas siguen vigentes. No cambia el tamaño permitido al enviar adjuntos.").small().color(self.theme.muted));
                        }).response;
                        #[cfg(test)]
                        ctx.data_mut(|data| data.insert_temp(egui::Id::new("settings-image-limit-rect"), limit_setting.rect.intersect(ui.clip_rect())));
                        if ctx.data_mut(|data| data.remove_temp::<bool>(egui::Id::new("settings-focus-image-limit"))).unwrap_or(false) {
                            ui.scroll_to_rect_animation(limit_setting.rect, Some(egui::Align::Center), egui::style::ScrollAnimation::none());
                        }
                        ui.separator();
                    }
                    PROFILE_PAGE => self.profile_settings(ui, state),
                    performance::PAGE => self.draw_performance(ui),
                    _ => {
                        theme::toggle_row(ui,&self.theme,"Notificaciones de Windows",
                            "Respeta No molestar y los chats silenciados. Abrir un aviso no responde la llamada.",&mut self.prefs.windows_notifications);
                        theme::toggle_row(ui,&self.theme,"Indicador de escritura",
                            "Permite que los participantes vean cuándo escribes.",&mut self.prefs.send_typing);
                        ui.label(RichText::new("Actividad de juegos y Discord RPC").strong());
                        if ui.button(if state.game_activity_enabled { "Ocultar actividad de juego en Discord" } else { "Mostrar actividad de juego en Discord" }).clicked() { self.simple("toggle-game-activity"); }
                        ui.checkbox(&mut self.prefs.detect_games, "Detectar juegos y recibir Discord RPC en este equipo");
                        if !state.game_detection_note.is_empty() { ui.label(RichText::new(&state.game_detection_note).small().color(self.theme.muted)); }
                        ui.label(RichText::new("Se reconocen ejecutables y ventanas de juegos compatibles y se recibe su actividad por Discord RPC local. No se lee la memoria de los juegos ni se guarda la lista de procesos. Sólo se comparte actividad cuando es visible en Discord y tu estado permite mostrarla.").small().color(self.theme.muted));
                        if !state.custom_activity_label.is_empty() { ui.label(format!("Actividad actual: {}", state.custom_activity_label)); }
                        if ui.button("Publicar actividad personalizada…").clicked() { self.prompt_for("Actividad personalizada", "Nombre que se publicará como «Jugando a…». Tiene prioridad sobre la detección automática.", "custom-activity", "", "", "", false); }
                        if ui.button("Quitar actividad personalizada").clicked() { self.simple("custom-activity"); }
                    }
                    }
                });
                });
                });
                ui.separator();
                // Discord edits have their own confirmation. The local settings
                // transaction remains untouched when navigating back and forth.
                if page == PROFILE_PAGE {
                    let back = ui.button("Volver a Interfaz");
                    #[cfg(test)]
                    ctx.data_mut(|d| d.insert_temp(egui::Id::new("settings-profiles-back"), back.rect));
                    if back.clicked() {
                        ctx.data_mut(|d| d.insert_temp(section_id, 0usize));
                    }
                    return;
                }
                ui.horizontal_wrapped(|ui| {
                    let reset = ui.button("Restablecer");
                    if reset.clicked() {
                        self.prefs = Preferences::default();
                    }
                    let spare = ui.max_rect().right() - ui.cursor().left() - 220.;
                    if spare > 0. { ui.add_space(spare); }
                    let cancel = ui.button("Cancelar");
                    if cancel.clicked() {
                        if let Some(prefs) = self.settings_backup.take() {
                            self.prefs = prefs;
                        }
                        close = true;
                    }
                    let save = ui.add(theme::primary(&self.theme,"Guardar cambios"));
                    #[cfg(test)]
                    ctx.data_mut(|data| data.insert_temp(egui::Id::new("settings-test-footer"), [reset.rect, cancel.rect, save.rect]));
                    if save.clicked() || super::input_ownership::take_action(ctx,"appearance-save") {
                        if [&self.prefs.background, &self.prefs.separator, &self.prefs.accent_color]
                            .into_iter().any(|color| theme::parse_color(color).is_none())
                        {
                            self.error = "Usa colores como #10151C.".into();
                        } else {
                            match self.prefs.save(&self.data_dir) {
                                Ok(()) => {
                                    self.settings_backup = None;
                                    self.send("ui-settings", "", serde_json::to_string(&self.prefs).unwrap_or_default(), "", "");
                                    close = true;
                                }
                                Err(error) => self.error = error,
                            }
                        }
                    }
                });
            });
        self.draw_color_editor(ctx, bounds, transform);
        let current = palette(&self.prefs);
        if current.0.is_some() && ctx.data(|data| data.get_temp::<Palette>(paint_key)) != Some(current) {
            ctx.data_mut(|data| data.insert_temp(paint_key, current));
            self.theme = Theme::from_preferences(&self.prefs);
            self.theme.apply_style(ctx, &self.prefs);
        }
        if *open {
            ctx.set_zoom_factor(theme::normalize_zoom(self.prefs.zoom));
        }
        if close {
            self.dialog = None;
        }
        if close || !*open || !matches!(self.dialog, Some(Dialog::Settings)) {
            self.cancel_color_editor();
            Self::clear_appearance_preview(ctx);
        }
    }

    fn draw_voice_settings_shortcut(&mut self, ui: &mut egui::Ui) {
        let response = theme::tab(ui, &self.theme, "Voz y vídeo…", false);
        #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("settings-voice-shortcut"), response.rect));
        if response.clicked() { self.open_media(super::voice::MediaTarget::Audio); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn color_editor_keeps_hue_through_gray_and_restores_only_its_own_field() {
        let mut editor = ColorEditor::new(ColorField::Accent, "#FF0000");
        let hue = editor.hsva.h;
        editor.set_rgb([128, 128, 128]);
        assert_eq!(editor.hsva.h, hue);
        editor.set_rgb([0, 0, 0]);
        assert_eq!(editor.hsva.h, hue);
        assert_eq!(hex_color([0x12, 0xAB, 0x05]), "#12AB05");
        let (mut app, _, _) = super::super::tests::harness();
        app.prefs.separator = "#111111".into();
        app.prefs.accent_color = "#222222".into();
        app.color_editor = Some(ColorEditor::new(ColorField::Accent, "#222222"));
        app.prefs.accent_color = "#333333".into();
        app.cancel_color_editor();
        assert_eq!((app.prefs.accent_color.as_str(), app.prefs.separator.as_str()), ("#222222", "#111111"));
    }
    #[test]
    fn orderly_close_never_saves_an_unaccepted_preview_or_an_invalid_color() {
        let (mut app, _, _) = super::super::tests::harness();
        app.settings_backup = Some(app.prefs.clone());
        app.prefs.background = "#12".into();
        assert!(app.prepare_orderly_close().is_err());
        assert!(app.settings_backup.is_some());
    }
    #[test]
    fn size_warning_uses_link_cursor_and_opens_settings_scrolled_to_its_exact_control() {
        let (mut app,_,_)=super::super::tests::harness();
        let ctx=app.ctx.clone();
        let screen=egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1100.,620.));
        let warning="La imagen supera el límite local de 25 MiB.";
        let frame=|app:&mut NotDiscordUi,events|ctx.run(egui::RawInput {screen_rect:Some(screen),events,..Default::default()},|ctx| {
            egui::CentralPanel::default().show(ctx,|ui| {app.media_error_link(ui,warning);});
        });
        frame(&mut app,vec![]);
        let link=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new("image-limit-warning-link"))).unwrap();
        let output=frame(&mut app,vec![egui::Event::PointerMoved(link.center())]);
        assert_eq!(output.platform_output.cursor_icon,egui::CursorIcon::PointingHand);
        for pressed in [true,false] {
            frame(&mut app,vec![egui::Event::PointerButton {pos:link.center(),button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);
        }
        assert!(matches!(app.dialog,Some(Dialog::Settings)));
        assert!(app.settings_backup.is_some());
        for _ in 0..5 {
            let _ = ctx.run(egui::RawInput {screen_rect:Some(screen),..Default::default()},|ctx| {
                egui::CentralPanel::default().show(ctx,|_|{});
                app.draw_dialog(ctx,&AppSnapshot::welcome());
            });
        }
        let visible=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new("settings-image-limit-rect"))).unwrap();
        assert!(visible.is_positive() && visible.height()>60.,"The setting must be in the settings viewport after clicking its warning: {visible:?}");
        assert!(ctx.data(|data|data.get_temp::<bool>(egui::Id::new("settings-focus-image-limit"))).is_none(),"The one-shot deep link must not override subsequent manual settings scrolling");
    }
    #[test]
    fn settings_footer_remains_visible_at_minimum_size_and_high_zoom() {
        let sizes = [(1280.,800.,1.), (760.,650.,1.), (760.,650.,1.25), (760.,650.,1.5), (760.,650.,4.)];
        for (desktop, (width,height,zoom)) in [false, true].into_iter().flat_map(|d| sizes.map(|s| (d,s))) {
            let (mut app,_,_commands) = super::super::tests::harness();
            let ctx = app.ctx.clone();
            app.prefs.zoom = zoom;
            app.prefs.discord_layout = desktop;
            app.theme = Theme::from_preferences(&app.prefs);
            app.theme.apply(&ctx,&app.prefs);
            let state = AppSnapshot::welcome();
            app.dialog = Some(Dialog::Settings);
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(width,height)/zoom);
            for page in 0usize..5 {
                ctx.data_mut(|d|d.insert_temp(egui::Id::new("appearance-section"), page));
                let mut frame = None;
                for _ in 0..6 {
                    frame = Some(ctx.run(egui::RawInput{screen_rect:Some(bounds),..Default::default()},|ctx| {
                        app.draw_modal_barrier(ctx);
                        app.draw_dialog(ctx, &state);
                    }));
                }
                let frame=frame.unwrap();
                for label in ["Restablecer","Cancelar","Guardar cambios"] {
                    assert!(frame.shapes.iter().any(|item| match &item.shape {
                        egui::Shape::Text(t) if t.galley.job.text==label => bounds.intersect(item.clip_rect).expand(1.)
                            .contains_rect(t.galley.mesh_bounds.translate(t.pos.to_vec2())),
                        _ => false
                    }), "{label} clipped on page {page} at {width}x{height} zoom {zoom}");
                }
            }
        }
    }
    #[test]
    fn open_settings_cancel_the_global_zoom_in_physical_coordinates() {
        for opening in [0.8, 1., 1.5, 4.] {
            for current in [0.8, 1., 1.5, 4.] {
                let point = egui::pos2(240., 360.);
                let transformed = settings_transform(opening, current) * point;
                assert!((transformed.x * current - point.x * opening).abs() < 0.001);
                assert!((transformed.y * current - point.y * opening).abs() < 0.001);
            }
        }
    }
    fn settings_frame(app: &mut NotDiscordUi, events: Vec<egui::Event>) {
        let ctx = app.ctx.clone();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 1200.) / ctx.zoom_factor(),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                app.handle_interface_zoom_shortcuts(ctx);
                app.dismiss_outside_overlays(ctx);
                app.draw_modal_barrier(ctx);
                app.draw_dialog(ctx, &AppSnapshot::welcome());
            },
        );
    }

    fn pointer_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn settings_to_global(ctx: &egui::Context) -> egui::emath::TSTransform {
        ctx.layer_transform_to_global(settings_layer()).unwrap_or_default()
    }

    #[test]
    fn profiles_tab_needs_a_click_and_preserves_interface_drafts_in_both_layouts() {
        for desktop in [false, true] {
            for (width, height, zoom) in [(1280., 800., 1.), (760., 650., 4.)] {
                let (mut app, _, mut commands) = super::super::tests::harness();
                let ctx = app.ctx.clone();
                let mut state = super::super::tests::signed_in("100");
                state.connection_phase = ConnectionPhase::Synchronized;
                app.state = state.clone();
                app.prefs.discord_layout = desktop;
                app.prefs.zoom = zoom;
                app.theme = Theme::from_preferences(&app.prefs);
                app.theme.apply(&ctx, &app.prefs);
                app.settings_backup = Some(app.prefs.clone());
                let edited = !app.prefs.reduce_motion;
                app.prefs.reduce_motion = edited;
                app.dialog = Some(Dialog::Settings);
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height) / zoom);
                let frame = |app: &mut NotDiscordUi, events| {
                    let _ = ctx.run(egui::RawInput { screen_rect: Some(bounds), events, ..Default::default() }, |ctx| {
                        app.draw_modal_barrier(ctx);
                        app.draw_dialog(ctx, &state);
                    });
                };
                let click = |app: &mut NotDiscordUi, key: &str| {
                    let rect = ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new(key))).unwrap();
                    let target = settings_to_global(&ctx) * rect;
                    assert!(bounds.expand(1.).contains_rect(target), "{key} clipped at zoom {zoom}: {target:?}");
                    let pos = target.center();
                    frame(app, vec![egui::Event::PointerMoved(pos)]);
                    for pressed in [true, false] { frame(app, vec![pointer_button(pos, pressed)]); }
                    for _ in 0..4 { frame(app, vec![]); }
                };
                for _ in 0..6 { frame(&mut app, vec![]); }
                assert!(app.profile_editor.is_none());
                click(&mut app, "settings-profiles-tab");
                assert_eq!(ctx.data(|d| d.get_temp::<usize>(settings_section_id())), Some(PROFILE_PAGE));
                click(&mut app, "settings-profiles-back");
                assert_eq!(ctx.data(|d| d.get_temp::<usize>(settings_section_id())), Some(0));
                assert_eq!(app.prefs.reduce_motion, edited);
                assert_eq!(app.settings_backup.as_ref().unwrap().reduce_motion, !edited);
                assert!(!std::iter::from_fn(|| commands.try_recv().ok()).any(|a| a.kind == "ui-settings" || a.kind.starts_with("save-")));
                app.open_profile_settings();
                assert_eq!(ctx.data(|d| d.get_temp::<usize>(settings_section_id())), Some(PROFILE_PAGE));
                NotDiscordUi::clear_appearance_preview(&ctx);
                assert_ne!(ctx.data(|d| d.get_temp::<usize>(settings_section_id())), Some(PROFILE_PAGE));
            }
        }
    }

    include!("appearance/slider_tests.rs");
    #[test]
    fn scale_slider_keeps_pointer_geometry_until_release_in_both_layouts() {
        for desktop in [false, true] {
            let (mut app, _, _) = super::super::tests::harness();
            let ctx = app.ctx.clone();
            app.prefs.discord_layout = desktop;
            app.settings_backup = Some(app.prefs.clone());
            app.dialog = Some(Dialog::Settings);
            for _ in 0..5 { settings_frame(&mut app, vec![]); }

            let slider = || ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new("settings-test-slider"))).unwrap();
            let physical_slider = || {
                let rect = settings_to_global(&ctx) * slider();
                egui::Rect::from_min_max(rect.min * ctx.zoom_factor(), rect.max * ctx.zoom_factor())
            };
            let pending = || slider::Setting::Zoom.pending(&ctx);
            let initial = physical_slider();
            let start = initial.center();
            settings_frame(&mut app, vec![egui::Event::PointerMoved(start), pointer_button(start, true)]);
            assert!(pending().is_some());

            for (target, extra) in [(initial.right_center(), 300), (initial.left_center(), -20), (initial.right_center(), 300)] {
                settings_frame(&mut app, vec![egui::Event::PointerMoved(target)]);
                assert_eq!(pending(), Some(extra));
                assert_eq!(ctx.zoom_factor(), 1.);
                assert_eq!(app.prefs.zoom, 1.);
                assert_eq!(physical_slider(), initial);
            }
            settings_frame(&mut app, vec![pointer_button(initial.right_center(), false)]);
            assert_eq!(pending(), None);
            assert_eq!(app.prefs.zoom, 4.);
            assert_eq!(ctx.zoom_factor(), 1.);
            for _ in 0..3 { settings_frame(&mut app, vec![]); }
            assert_eq!(ctx.zoom_factor(), 4.);
            assert!((physical_slider().center() - initial.center()).length() < 2.);

            // A second gesture uses the transformed settings layer at 400%.
            let start = settings_to_global(&ctx) * slider().left_center();
            let start = start + egui::vec2(0.5, 0.);
            settings_frame(&mut app, vec![egui::Event::PointerMoved(start), pointer_button(start, true)]);
            assert_eq!(pending(), Some(-20));
            assert_eq!(ctx.zoom_factor(), 4.);
            settings_frame(&mut app, vec![pointer_button(start, false)]);
            assert_eq!(app.prefs.zoom, 0.8);
        }
    }

    #[test]
    fn scale_settings_keep_preview_save_cancel_and_reset_transactional() {
        let (mut app, _, _commands) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let open = |app: &mut NotDiscordUi| {
            app.settings_backup = Some(app.prefs.clone());
            app.dialog = Some(Dialog::Settings);
            for _ in 0..5 { settings_frame(app, vec![]); }
        };
        let footer = |app: &mut NotDiscordUi, index: usize| {
            let buttons = ctx.data(|data| data.get_temp::<[egui::Rect; 3]>(egui::Id::new("settings-test-footer"))).unwrap();
            let pos = settings_to_global(&ctx) * buttons[index].center();
            for pressed in [true, false] {
                settings_frame(app, vec![egui::Event::PointerMoved(pos), pointer_button(pos, pressed)]);
            }
            settings_frame(app, vec![]);
        };

        open(&mut app);
        app.prefs.zoom = 4.;
        for _ in 0..3 { settings_frame(&mut app, vec![]); }
        assert_eq!(ctx.zoom_factor(), 4.);
        footer(&mut app, 2);
        assert!(app.dialog.is_none());
        assert_eq!(Preferences::load(&app.data_dir).zoom, 4.);

        open(&mut app);
        footer(&mut app, 0);
        assert_eq!(app.prefs.zoom, 1.);
        assert_eq!(ctx.zoom_factor(), 1.);
        assert_eq!(Preferences::load(&app.data_dir).zoom, 4.);
        footer(&mut app, 1);
        assert!(app.dialog.is_none());
        assert_eq!(app.prefs.zoom, 4.);
        assert_eq!(ctx.zoom_factor(), 4.);
        assert!(ctx.layer_transform_to_global(settings_layer()).is_none());
        std::fs::remove_dir_all(&app.data_dir).unwrap();
    }

    #[test]
    fn ctrl_zero_recovers_scale_even_with_a_modal_and_persists_it() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        assert!(!ctx.options(|options| options.zoom_with_keyboard));
        app.prefs.zoom = 4.;
        app.prefs.save(&app.data_dir).unwrap();
        ctx.set_zoom_factor(4.);
        app.dialog = Some(Dialog::Invite(String::new()));
        for _ in 0..5 { settings_frame(&mut app, vec![]); }
        assert!(app.background_blocked());

        let reset = egui::Event::Key {
            key: egui::Key::Num0,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
        };
        settings_frame(&mut app, vec![reset]);
        settings_frame(&mut app, vec![]);
        assert_eq!(ctx.zoom_factor(), 1.);
        assert_eq!(app.prefs.zoom, 1.);
        assert_eq!(Preferences::load(&app.data_dir).zoom, 1.);
        std::fs::remove_dir_all(&app.data_dir).unwrap();
    }
}
