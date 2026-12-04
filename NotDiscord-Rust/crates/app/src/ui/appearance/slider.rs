use super::{egui, theme};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Setting {
    Zoom,
    Text,
}

#[derive(Clone, Copy, Default)]
struct Gesture {
    value: i32,
    track: bool,
}

impl Setting {
    fn id(self) -> egui::Id {
        egui::Id::new(("appearance-slider", self))
    }

    pub(super) fn clear(data: &mut egui::util::IdTypeMap) {
        for setting in [Self::Zoom, Self::Text] {
            data.remove::<Gesture>(setting.id());
        }
    }

    #[cfg(test)]
    pub(super) fn pending(self, ctx: &egui::Context) -> Option<i32> {
        ctx.data(|d| d.get_temp::<Gesture>(self.id()))
            .map(|g| g.value)
    }

    pub(super) fn show(self, ui: &mut egui::Ui, current: i32, muted: egui::Color32) -> Option<i32> {
        let (name, range, suffix) = match self {
            Self::Zoom => ("Escala de interfaz", theme::EXTRA_ZOOM_PERCENT, " % extra"),
            Self::Text => ("Texto de mensajes", 14..=22, " pt"),
        };
        let id = self.id();
        let previous = ui.ctx().data_mut(|data| data.remove_temp::<Gesture>(id));
        let mut value = previous.map_or(current, |g| g.value);
        let label = ui.label(name);
        let (track, number, reset) = ui
            .push_id(id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 238.).clamp(110., 340.);
                    let track = ui
                        .add(
                            egui::Slider::new(&mut value, range.clone())
                                .show_value(false)
                                .smart_aim(false)
                                .handle_shape(egui::style::HandleShape::Circle),
                        )
                        .labelled_by(label.id);
                    let number = ui
                        .add(
                            egui::DragValue::new(&mut value)
                                .range(range.clone())
                                .suffix(suffix)
                                .update_while_editing(false),
                        )
                        .labelled_by(label.id);
                    let reset = self == Self::Zoom
                        && ui.button("Escala normal").on_hover_text("Ctrl+0").clicked();
                    (track, number, reset)
                })
                .inner
            })
            .inner;
        #[cfg(test)]
        ui.ctx().data_mut(|data| {
            data.insert_temp(
                egui::Id::new(if self == Self::Zoom {
                    "settings-test-slider"
                } else {
                    "settings-test-text-slider"
                }),
                track.rect,
            )
        });

        let (active, press, position, down, released) = ui.input(|i| {
            // On Windows the viewport can regain focus before RawInput.focused.
            // Still cancel an actual blur instead of applying a stale preview.
            let active = i.viewport().focused.unwrap_or(i.focused)
                && !i
                    .raw
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(false)));
            let press = i.raw.events.iter().rev().find_map(|e| match e {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    pos,
                    ..
                } => Some(*pos),
                _ => None,
            });
            (
                active,
                press,
                i.pointer.interact_pos(),
                i.pointer.primary_down(),
                i.pointer.primary_released(),
            )
        });
        let layer = ui.layer_id();
        let local = ui
            .ctx()
            .layer_transform_from_global(layer)
            .unwrap_or_default();
        let enabled = active && track.enabled() && ui.ctx().memory(|m| m.allows_interaction(layer));
        // A drag-only response can disappear on intermediate passes. Capture
        // the *press*, never a pointer that entered while already held down.
        let on_track = press.is_some_and(|p| {
            track.interact_rect.is_positive()
                && track.interact_rect.expand(0.01).contains(local * p)
                && ui.ctx().layer_id_at(p) == Some(layer)
        });
        let captured = on_track || (press.is_none() && previous.is_some_and(|g| g.track));
        let mut next = None;
        if reset {
            value = 0;
            next = Some(value);
        } else if !enabled {
            value = current;
        } else if captured && (down || released) {
            if down && ui.ctx().dragged_id() != Some(track.id) {
                ui.ctx().set_dragged_id(track.id);
            }
            if let Some(p) = position {
                // Match the circular egui thumb's travel, including both endpoints.
                let inset = track.rect.height() / 2.5;
                let x = (local * p).x;
                let t = ((x - track.rect.left() - inset)
                    / (track.rect.width() - 2. * inset).max(1.))
                .clamp(0., 1.);
                let target =
                    *range.start() + (t * (*range.end() - *range.start()) as f32).round() as i32;
                if target != value {
                    ui.ctx().request_repaint();
                }
                value = target;
            }
            if down {
                ui.ctx()
                    .data_mut(|d| d.insert_temp(id, Gesture { value, track: true }));
            }
            if !down || self == Self::Text {
                next = Some(value);
            }
        } else if down && number.is_pointer_button_down_on() {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    id,
                    Gesture {
                        value,
                        track: false,
                    },
                )
            });
        } else if number.changed()
            || (released && previous.is_some_and(|g| !g.track))
            || (track.changed() && !down && !released && previous.is_none())
        {
            // Numeric input, keyboard arrows and accessibility actions.
            next = Some(value);
        } else {
            value = current;
        }
        if self == Self::Zoom {
            ui.label(
                egui::RichText::new(format!(
                    "{} % del tamaño normal · Se aplica al soltar · Ctrl+0 para restablecer",
                    100 + value
                ))
                .small()
                .color(muted),
            );
        }
        next
    }
}
