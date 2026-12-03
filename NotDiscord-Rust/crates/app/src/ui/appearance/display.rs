use super::*;

pub(super) fn scale_drag_id() -> egui::Id {
    egui::Id::new("settings-interface-scale-drag")
}

impl NotDiscordUi {
    pub(super) fn palette_choices(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["Propio", "Ceniza", "Oscuro", "Ónix", "Claro"].into_iter().enumerate() {
                let id = i as u8;
                let selected = id == self.prefs.palette_id;
                let response = ui.add(egui::Button::new(label).fill(self.theme.surface)
                    .stroke(if selected {egui::Stroke::new(2_f32, self.theme.accent)} else {egui::Stroke::NONE}));
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, label));
                if response.clicked() { self.prefs.palette_id = id; }
            }
        });
    }

    pub(super) fn display_options(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::author_text("Estilo de escritorio", 19.));
        ui.add_space(4.);
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - ui.spacing().item_spacing.x) * 0.5).max(60.);
            for (discord, name) in [(false, "Simplificado"), (true, "Discord")] {
                let active = discord == self.prefs.discord_layout;
                let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 104.), egui::Sense::click());
                response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, active, name));
                if ui.is_rect_visible(rect) {
                    let t = &self.theme;
                    let p = ui.painter();
                    p.rect_filled(rect, 9, if response.hovered() { t.hover } else { t.surface });
                    miniature(p, rect, discord);
                    let at = rect.left_bottom() + egui::vec2(14., -17.);
                    p.text(at, egui::Align2::LEFT_CENTER, name, theme::author_font_id(if width < 130. {12.} else {14.}), t.ink);
                    if width > 140. {
                        let mark = rect.right_bottom() - egui::vec2(18., 17.);
                        p.circle_stroke(mark, 7., egui::Stroke::new(1.5_f32, if active {t.accent} else {t.muted}));
                        if active { p.circle_filled(mark, 4., t.accent); }
                    }
                    let stroke = if active || response.has_focus() {egui::Stroke::new(2_f32, t.accent)}
                        else {egui::Stroke::new(1_f32, t.line)};
                    p.rect_stroke(rect, 9, stroke, egui::StrokeKind::Inside);
                }
                if response.clicked() { self.prefs.discord_layout = discord; }
            }
        });
        ui.label(RichText::new("Los dos estilos comparten estas opciones. Cancelar recupera la vista anterior.").small().color(self.theme.muted));
        ui.add_space(6.);
        self.interface_scale_control(ui);
        ui.add(egui::Slider::new(&mut self.prefs.chat_size, 14.0..=22.0).step_by(1.).text("Texto de mensajes"));
        ui.add_space(6.);
        ui.label(theme::author_text("Tema", 14.));
        self.palette_choices(ui);
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::author_text("Navegación", 14.));
            for (compact, spacious, name) in [(true, false, "Compacta"), (false, false, "Normal"), (false, true, "Amplia")] {
                let active = self.prefs.compact == compact && self.prefs.spacious == spacious;
                if theme::tab(ui, &self.theme, name, active).clicked() {
                    self.prefs.compact = compact;
                    self.prefs.spacious = spacious;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::author_text("Mensajes", 14.));
            for (compact, title) in [(false, "Clásicos con avatar"), (true, "Compactos sin avatar")] {
                if theme::tab(ui, &self.theme, title, self.prefs.compact_messages == compact).clicked() {
                    self.prefs.compact_messages = compact;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::author_text("Separación entre grupos", 14.));
            let spacing = &mut self.prefs.message_spacing;
            egui::ComboBox::from_id_salt("message-spacing")
                .selected_text(spacing.map_or_else(|| "Según el estilo".into(), |v| format!("{v} px")))
                .show_ui(ui, |ui| {
                    ui.selectable_value(spacing, None, "Según el estilo");
                    for value in [0,4,8,16,24] {
                        ui.selectable_value(spacing, Some(value), format!("{value} px"));
                    }
                });
        });
        ui.add_space(8.);
    }

    fn interface_scale_control(&mut self, ui: &mut egui::Ui) {
        let id = scale_drag_id();
        let pending = ui.ctx().data(|data| data.get_temp::<i32>(id));
        let mut extra = pending.unwrap_or_else(|| (self.prefs.zoom * 100.).round() as i32 - 100);
        let label = ui.label("Escala de interfaz");
        let (control, reset) = ui.horizontal_wrapped(|ui| {
            // Keep the track independent of the number of digits in the preview.
            ui.spacing_mut().slider_width = (ui.available_width() - 238.).clamp(110., 340.);
            let track = ui.add(egui::Slider::new(&mut extra, theme::EXTRA_ZOOM_PERCENT)
                .show_value(false)).labelled_by(label.id);
            #[cfg(test)]
            ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("settings-test-slider"), track.rect));
            let number = ui.add(egui::DragValue::new(&mut extra).range(theme::EXTRA_ZOOM_PERCENT)
                .suffix(" % extra").update_while_editing(false)).labelled_by(label.id);
            let reset = ui.button("Escala normal").on_hover_text("Ctrl+0").clicked();
            (track.union(number), reset)
        }).inner;
        ui.label(RichText::new(format!("{} % del tamaño normal · Se aplica al soltar · Ctrl+0 para restablecer", 100 + extra))
            .small().color(self.theme.muted));

        // egui updates global zoom on the next pass, while that pass's pointer
        // input may still use the old scale. Keep the gesture local until release.
        let (focused, down, released) = ui.input(|i| (i.focused, i.pointer.any_down(), i.pointer.any_released()));
        if reset {
            self.prefs.zoom = theme::NORMAL_ZOOM;
        } else if focused && control.enabled() {
            if down && control.is_pointer_button_down_on() {
                ui.ctx().data_mut(|data| data.insert_temp(id, extra));
                return;
            }
            if (pending.is_none() && control.changed())
                || (pending.is_some() && released && (control.drag_stopped() || control.clicked()))
            {
                self.prefs.zoom = theme::zoom_from_extra_percent(extra);
            }
        }
        ui.ctx().data_mut(|data| data.remove::<i32>(id));
    }
}

// Native shapes avoid a texture or an embedded page for each preview.
fn miniature(p: &egui::Painter, card: egui::Rect, discord: bool) {
    let r = egui::Rect::from_min_size(card.min + egui::vec2(6.,6.), egui::vec2(card.width()-12.,62.));
    let background = if discord {Color32::from_rgb(32,32,36)} else {Color32::from_rgb(35,39,51)};
    let rail = background.gamma_multiply(0.64).to_opaque();
    let faint = Color32::from_gray(100);
    let accent = Color32::from_rgb(120,130,246);
    p.rect_filled(r, 6, background);
    let block = |left:f32, top:f32, width:f32, height:f32, rounding:u8, color:Color32| {
        p.rect_filled(egui::Rect::from_min_size(r.min+egui::vec2(left,top),egui::vec2(width,height)),rounding,color);
    };
    let w = r.width();
    let top = if discord { 8. } else {0.};
    if discord {
        block(0.,0.,w,8.,4,rail);
        block(w*0.43,3.,w*0.14,2.,1,faint);
    }
    block(0.,top,w*0.30,62.-top,5,rail);
    for i in 0..3 {
        let y = top + 5. + i as f32 * 11.;
        block(4.,y,8.,8.,if discord {2} else {4},if i==0 {accent} else {faint});
        block(17.,y+2.,(w*0.25-15.).max(3.),3.,2,faint);
    }
    block(4.,50.,w*0.30-8.,8.,3,background);
    for i in 0..2 {
        let y = top+6.+i as f32*17.;
        block(w*0.35,y,9.,9.,5,if i==0 {accent} else {Color32::from_rgb(75,197,154)});
        block(w*0.35+13.,y,w*0.13,3.,1,Color32::LIGHT_GRAY);
        block(w*0.35+13.,y+6.,w*0.28,3.,1,faint);
    }
    block(w*0.34,50.,w*0.60,8.,if discord {3} else {2},Color32::from_gray(65));
}
