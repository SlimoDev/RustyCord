//! User-initiated profile edits. Keep the preview separate from the canonical
//! account, conversation caches and optimistic local appearance settings.
use super::*;
use serde_json::json;

fn rgb(color: u32) -> Color32 {
    let [_, r, g, b] = color.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

impl NotDiscordUi {
    pub(in crate::ui) fn profile_settings(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        let Some(me) = state.current_user.as_ref().filter(|me| !me.id.is_empty()) else {
            ui.label("Inicia sesión para editar tu perfil.");
            return;
        };
        if self
            .profile_editor
            .as_ref()
            .is_none_or(|e| e.owner != me.id)
        {
            if state.demo {
                let mut e = Editor::new(me.id.clone());
                e.update("profile-editor-loaded", &json!({"owner":me.id,"token":e.load_token,
                    "value":{"global_name":me.display_name,"pronouns":"","bio":"","custom_status":null}}));
                self.profile_editor = Some(e);
            } else {
                self.open_profile_editor(&me.id);
            }
        }
        let Some(mut editor) = self.profile_editor.take() else {
            return;
        };
        editor.quick = false;
        ui.push_id(("global-profile", &me.id), |ui| {
            ui.heading("Mi perfil");
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                for (tab, title) in [
                    (Tab::Identity, "Identidad"),
                    (Tab::Avatar, "Avatar"),
                    (Tab::Banner, "Banner"),
                    (Tab::Status, "Estado y bio"),
                ] {
                    ui.selectable_value(&mut editor.tab, tab, title);
                }
            });
            ui.add_space(8.);
            if state.demo {
                ui.small("Vista de ejemplo. Los cambios no se enviarán.");
            }
            let width = ui.available_width();
            if width >= 532. {
                let preview = (width * 0.42).clamp(214., 302.);
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width - preview - 16.);
                        self.profile_form(ui, state, me, &mut editor);
                    });
                    ui.add_space((16. - 2. * ui.spacing().item_spacing.x).max(0.));
                    ui.vertical(|ui| {
                        ui.set_width(preview.min(ui.available_width()));
                        self.profile_preview(ui, state, me, &editor);
                    });
                });
            } else {
                self.profile_preview(ui, state, me, &editor);
                ui.add_space(10.);
                self.profile_form(ui, state, me, &mut editor);
            }
        });
        self.profile_editor = Some(editor);
    }

    fn profile_preview(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, me: &Person, e: &Editor) {
        let width = ui.available_width().min(460.);
        egui::Frame::new()
            .fill(self.theme.panel.to_opaque())
            .corner_radius(12)
            .stroke(egui::Stroke::new(1_f32, self.theme.line))
            .show(ui, |ui| {
                ui.set_width((width - 2.).max(1.));
                let width = ui.available_width();
                let h = (width * 0.4).clamp(64., 120.);
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, h + 32.), egui::Sense::hover());
                let top = egui::Rect::from_min_size(rect.min, egui::vec2(width, h));
                let avatar = egui::Rect::from_center_size(
                    top.left_bottom() + egui::vec2(48., 0.),
                    egui::Vec2::splat(66.),
                );
                if ui.is_rect_visible(rect) {
                    if let Some(color) = e.accent {
                        ui.painter().rect_filled(top, 9, rgb(color));
                    } else {
                        theme::gradient(ui, top, self.theme.accent_surface, self.theme.selected);
                    }
                    if let Some((id, uv)) = e.banner.texture() {
                        egui::Image::new((id, top.size()))
                            .uv(uv)
                            .corner_radius(9)
                            .paint_at(ui, top);
                    } else if let Some(hash) = e.confirmed["banner"].as_str() {
                        let d = ProfileDetails {
                            user: me.clone(),
                            banner_hash: Some(hash.into()),
                            ..Default::default()
                        };
                        if let Some(url) = d.banner_url("", 512)
                            && let Some(image) = self.pictures.texture_sized(&url, 512)
                        {
                            egui::Image::new(&image).corner_radius(9).paint_at(ui, top);
                        }
                    }
                    ui.painter()
                        .circle_filled(avatar.center(), 37., self.theme.panel.to_opaque());
                    if let Some((id, uv)) = e.avatar.texture() {
                        egui::Image::new((id, avatar.size()))
                            .uv(uv)
                            .corner_radius(33)
                            .paint_at(ui, avatar);
                    } else {
                        self.pictures.paint_avatar(ui, avatar, me);
                    }
                    let point = avatar.right_bottom() - egui::vec2(8., 8.);
                    ui.painter()
                        .circle_filled(point, 10., self.theme.panel.to_opaque());
                    ui.painter().circle_filled(
                        point,
                        7.,
                        presence_color(&self.visual_presence(state)),
                    );
                }
                egui::Frame::new().inner_margin(14).show(ui, |ui| {
                    ui.set_width((width - 28.).max(1.));
                    let name = if !e.display.trim().is_empty() {
                        e.display.trim()
                    } else if e.confirmed.get("global_name").is_none()
                        && !me.display_name.is_empty()
                    {
                        &me.display_name
                    } else {
                        &me.username
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(name).size(21.).strong().color(self.theme.ink),
                        )
                        .wrap(),
                    );
                    let handle = if e.pronouns.trim().is_empty() {
                        format!("@{}", me.username)
                    } else {
                        format!("@{}  ·  {}", me.username, e.pronouns.trim())
                    };
                    ui.add(egui::Label::new(RichText::new(handle).color(self.theme.muted)).wrap());
                    if !e.status.is_empty() || !s(&e.emoji, "emoji_name").is_empty() {
                        ui.add_space(4.);
                        ui.add(
                            egui::Label::new(
                                format!("{} {}", s(&e.emoji, "emoji_name"), e.status)
                                    .trim()
                                    .to_owned(),
                            )
                            .wrap(),
                        );
                    }
                    if !e.bio.trim().is_empty() {
                        ui.add_space(6.);
                        ui.separator();
                        ui.small("SOBRE MÍ");
                        ui.add(egui::Label::new(e.bio.trim()).wrap());
                    }
                });
            });
        ui.label(
            RichText::new(if e.dirty() {
                "Vista previa · cambios sin guardar"
            } else {
                "Vista previa"
            })
            .small()
            .color(self.theme.muted),
        );
    }

    fn profile_form(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        me: &Person,
        e: &mut Editor,
    ) {
        if e.ready && !e.loading {
            ui.add_enabled_ui(!e.pending(), |ui| {
                match e.tab {
                    Tab::Identity => {
                        self.identity_field(ui, e, "global_name", "Nombre visible", 32, state.demo);
                        ui.add_space(10.);
                        self.identity_field(ui, e, "pronouns", "Pronombres", 40, state.demo);
                        ui.add_space(12.);
                        ui.separator();
                        ui.strong("Nombre de usuario");
                        ui.label(format!("@{}", me.username));
                        ui.small("Para cambiarlo, abre Ajustes de usuario → Mi cuenta en Discord y confirma allí tu contraseña.");
                        if ui.link("Abrir Discord").clicked() {
                            if let Err(error) = crate::platform::open_link("https://discord.com/app") { e.failure(&error); }
                        }
                        ui.add_space(6.);
                        ui.small("Para cambiar tu apodo en un servidor, ve a sus ajustes → Apodos.");
                    }
                    Tab::Avatar => self.profile_artwork_controls(ui, state, e, false),
                    Tab::Banner => {
                        ui.strong("Color del banner");
                        let color = e.accent.map(rgb).unwrap_or(self.theme.accent_surface).to_srgba_unmultiplied();
                        let mut color = [color[0], color[1], color[2]];
                        ui.horizontal_wrapped(|ui| {
                            if ui.color_edit_button_srgb(&mut color).changed() {
                                e.accent = Some(u32::from_be_bytes([0, color[0], color[1], color[2]]));
                            }
                            if let Some(color) = e.accent { ui.monospace(format!("#{color:06X}")); }
                            if ui.selectable_label(e.accent.is_none(), "Automático").clicked() { e.accent = None; }
                        });
                        let changed = e.accent != e.confirmed["accent_color"].as_u64().map(|n| n as u32);
                        if ui.add_enabled(changed && !state.demo, theme::primary(&self.theme,"Guardar color")).clicked() {
                            self.save_field(e, "accent_color", json!(e.accent));
                        }
                        ui.small("El color aparece cuando no hay una imagen de banner.");
                        ui.add_space(8.);
                        self.profile_artwork_controls(ui, state, e, true);
                    }
                    Tab::Status => self.profile_status_fields(ui, state, e),
                }
            });
        }
        ui.add_space(8.);
        self.editor_feedback(ui, state, e);
    }

    fn identity_field(
        &mut self,
        ui: &mut egui::Ui,
        e: &mut Editor,
        key: &'static str,
        label: &str,
        max: usize,
        demo: bool,
    ) {
        let name = key == "global_name";
        let text = if name {
            &mut e.display
        } else {
            &mut e.pronouns
        };
        ui.strong(label);
        ui.add(
            bordered(
                egui::TextEdit::singleline(text)
                    .id_salt(key)
                    .hint_text(if name {
                        "Tu nombre de usuario"
                    } else {
                        "Opcional"
                    })
                    .char_limit(max)
                    .desired_width(ui.available_width()),
            )
            .focus_salt(key),
        );
        let count = text.chars().count();
        let value = text.trim().to_owned();
        let dirty = value != s(&e.confirmed, key);
        ui.horizontal_wrapped(|ui| {
            let title = if name {
                "Guardar nombre"
            } else {
                "Guardar pronombres"
            };
            if ui
                .add_enabled(
                    !demo && dirty && count <= max,
                    theme::primary(&self.theme, title),
                )
                .clicked()
            {
                self.save_field(
                    e,
                    key,
                    if name && value.is_empty() {
                        Value::Null
                    } else {
                        json!(value)
                    },
                );
            }
            if dirty && ui.small_button("Deshacer").clicked() {
                e.reset(key);
            }
            ui.small(format!("{count} / {max}"));
        });
    }

    fn profile_artwork_controls(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        e: &mut Editor,
        banner: bool,
    ) {
        let demo = state.demo;
        let key = if banner { "banner" } else { "avatar" };
        let image = if banner { &mut e.banner } else { &mut e.avatar };
        ui.strong(if banner {
            "Imagen de banner"
        } else {
            "Foto de perfil"
        });
        // Basic and Classic subscriptions do not include custom banners.
        let tier = state
            .upload_limit
            .premium_type
            .map(i64::from)
            .or_else(|| e.confirmed["premium_type"].as_i64());
        let allowed = !banner || tier == Some(2);
        if !allowed {
            ui.small("Subir un banner requiere Discord Nitro. Puedes probar el recorte aquí.");
        }
        let (save, remove) = ui
            .push_id(key, |ui| {
                image.draw(ui, banner);
                ui.horizontal_wrapped(|ui| {
                    let save = ui
                        .add_enabled(
                            allowed && !demo && image.ready(),
                            theme::primary(
                                &self.theme,
                                if banner {
                                    "Guardar banner"
                                } else {
                                    "Guardar avatar"
                                },
                            ),
                        )
                        .clicked();
                    let remove = !demo
                        && e.confirmed[key].is_string()
                        && ui
                            .button(if banner {
                                "Quitar banner"
                            } else {
                                "Quitar avatar"
                            })
                            .clicked();
                    (save, remove)
                })
                .inner
            })
            .inner;
        if save {
            if let Some(data) = image.take_data() {
                self.save_field(e, key, Value::String(data));
            }
        } else if remove {
            self.save_field(e, key, Value::Null);
        }
    }

    fn save_field(&mut self, e: &mut Editor, field: &'static str, value: Value) {
        if e.pending() || e.loading || !e.ready {
            return;
        }
        let token = uuid::Uuid::new_v4().to_string();
        let body = json!({(field):value}).to_string();
        if self.send_profile_request(
            &e.owner,
            "save-profile-field",
            &token,
            body,
            e.owner.clone(),
        ) {
            e.field_pending = Some((field, token));
            e.note.clear();
        } else {
            e.failure(&self.error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_load_once_and_isolate_each_confirmed_field_from_earlier_edits() {
        let (mut app, _, mut commands) = super::super::super::tests::harness();
        let mut state = super::super::super::tests::signed_in("100");
        state.connection_phase = ConnectionPhase::Synchronized;
        let ctx = app.ctx.clone();
        let draw = |app: &mut NotDiscordUi, width| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 850.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.profile_settings(ui, &state));
                },
            )
        };
        for width in [360., 800., 360.] {
            let _ = draw(&mut app, width);
        }
        let load = commands.try_recv().unwrap();
        assert_eq!(
            (load.kind.as_str(), load.channel_id.as_str()),
            ("profile-editor-load", "100")
        );
        assert!(commands.try_recv().is_err());
        let mut editor = app.profile_editor.take().unwrap();
        let response = json!({"owner":"100","token":load.id,"value":{
            "global_name":"Primero","pronouns":"él","bio":"Mi bio","custom_status":null}});
        editor.update("profile-editor-loaded", &response);
        assert!(editor.ready && !editor.dirty());
        editor.display = "Segundo".into();
        editor.bio = "Otro borrador".into();
        app.save_field(&mut editor, "global_name", json!("Segundo"));
        app.save_field(&mut editor, "global_name", json!("Segundo"));
        let save = commands.try_recv().unwrap();
        assert_eq!(save.extra, "100");
        assert_eq!(
            serde_json::from_str::<Value>(&save.text).unwrap(),
            json!({"global_name":"Segundo"})
        );
        assert!(commands.try_recv().is_err());
        editor.update("profile-editor-loaded", &response);
        for (owner, token) in [("100", "anterior"), ("300", save.id.as_str())] {
            editor.update(
                "profile-edit-result",
                &json!({"owner":owner,"token":token,
                "kind":"global_name","value":{"global_name":"Otra cuenta"}}),
            );
        }
        assert!(editor.pending());
        assert_eq!(editor.display, "Segundo");
        editor.update(
            "profile-edit-result",
            &json!({"owner":"100","token":save.id,
            "kind":"global_name","value":{"global_name":"Segundo"}}),
        );
        assert!(!editor.pending());
        assert_eq!(editor.bio, "Otro borrador");
        assert!(editor.dirty());
        editor.pronouns = "ella".into();
        app.save_field(&mut editor, "pronouns", json!("ella"));
        let request = commands.try_recv().unwrap();
        editor.update(
            "profile-edit-result",
            &json!({"owner":"100","token":request.id,"kind":"field","error":"Sin conexión"}),
        );
        assert!(!editor.pending() && editor.failed);
        assert_eq!(editor.pronouns, "ella");
        app.profile_editor = Some(editor);
        for tab in [Tab::Identity, Tab::Banner, Tab::Avatar, Tab::Status] {
            app.profile_editor.as_mut().unwrap().tab = tab;
            for width in [340., 760.] {
                let out = draw(&mut app, width);
                assert!(out.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(t) if t.galley.job.text=="Segundo")));
            }
        }
        assert!(commands.try_recv().is_err());
    }
}
