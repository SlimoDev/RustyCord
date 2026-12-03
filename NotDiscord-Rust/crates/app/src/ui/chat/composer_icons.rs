use super::{egui, theme};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tool {
    Attach,
    Gif,
    Sticker,
    Emoji,
    Send,
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Attach => "Adjuntar archivos",
            Self::Gif => "Buscar GIF",
            Self::Sticker => "Stickers",
            Self::Emoji => "Emojis",
            Self::Send => "Enviar mensaje",
        }
    }
}

pub(super) fn button(
    ui: &mut egui::Ui,
    theme: &theme::Theme,
    tool: Tool,
    size: egui::Vec2,
    enabled: bool,
    discord: bool,
) -> egui::Response {
    ui.add_enabled(enabled, |ui: &mut egui::Ui| {
        let (r, response) = ui.allocate_exact_size(size, egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tool.label())
        });
        if !ui.is_rect_visible(r) {
            return response;
        }
        let paint = ui.painter();
        let active = response.hovered() || response.has_focus();
        let primary = tool == Tool::Send && enabled && (!discord || active);
        if active || primary {
            paint.rect_filled(
                r,
                8.,
                if primary {
                    theme.accent_surface
                } else {
                    theme.selected
                },
            );
        }
        if response.has_focus() || (primary && active) {
            paint.rect_stroke(
                r,
                8.,
                egui::Stroke::new(2_f32, theme.accent),
                egui::StrokeKind::Inside,
            );
        }
        let ink = if primary {
            egui::Color32::WHITE
        } else if active || discord && tool == Tool::Send && enabled {
            theme.ink
        } else {
            theme.muted
        };
        let s = egui::Stroke::new(1.65_f32, ink);
        let pos = |x, y| r.center() + egui::vec2(x, y);
        let line = |path: &[(f32, f32)]| {
            for pair in path.windows(2) {
                paint.line_segment([pos(pair[0].0, pair[0].1), pos(pair[1].0, pair[1].1)], s);
            }
        };
        match tool {
            Tool::Attach => {
                let radius = if discord { 4.5 } else { 9. };
                if discord { paint.circle_stroke(r.center(), 9., s); }
                line(&[(-radius, 0.), (radius, 0.)]);
                line(&[(0., -radius), (0., radius)]);
            }
            Tool::Gif => {
                if discord {
                    paint.rect_stroke(egui::Rect::from_center_size(r.center(), egui::vec2(23., 17.)),
                        4, s, egui::StrokeKind::Inside);
                }
                paint.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    "GIF",
                    theme::author_font_id(if discord { 10. } else { 13. }),
                    ink,
                );
            }
            Tool::Send => {
                line(&[(-8., -8.), (9., 0.), (-8., 8.), (-6., 0.), (-8., -8.)]);
                line(&[(-6., 0.), (3., 0.)]);
            }
            Tool::Emoji | Tool::Sticker => {
                if tool == Tool::Emoji {
                    paint.circle_stroke(r.center(), 9., s);
                } else {
                    line(&[
                        (-8., -8.),
                        (8., -8.),
                        (8., 3.),
                        (3., 8.),
                        (-8., 8.),
                        (-8., -8.),
                    ]);
                    line(&[(8., 3.), (3., 3.), (3., 8.)]);
                }
                for x in [-3., 3.] {
                    paint.circle_filled(pos(x, -2.5), 1., ink);
                }
                line(&[(-3., 1.), (-1.5, 2.5), (0., 2.9), (2., 1.6)]);
            }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    })
}
