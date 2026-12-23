use super::*;

mod crop;
mod page;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Identity,
    Avatar,
    Banner,
    Status,
}

pub(super) struct Editor {
    owner: String,
    load_token: String,
    loading: bool,
    ready: bool,
    quick: bool,
    tab: Tab,
    confirmed: Value,
    display: String,
    pronouns: String,
    accent: Option<u32>,
    avatar: crop::Crop,
    banner: crop::Crop,
    field_pending: Option<(&'static str, String)>,
    bio: String,
    status: String,
    emoji: Value,
    bio_pending: Option<String>,
    status_pending: Option<String>,
    note: String,
    failed: bool,
}
impl Editor {
    fn new(owner: String) -> Self {
        Self {
            owner,
            load_token: uuid::Uuid::new_v4().to_string(),
            loading: true,
            ready: false,
            quick: true,
            tab: Tab::default(),
            confirmed: Value::Null,
            display: String::new(),
            pronouns: String::new(),
            accent: None,
            avatar: Default::default(),
            banner: Default::default(),
            field_pending: None,
            bio: String::new(),
            status: String::new(),
            emoji: Value::Null,
            bio_pending: None,
            status_pending: None,
            note: String::new(),
            failed: false,
        }
    }
    fn pending(&self) -> bool {
        self.field_pending.is_some() || self.bio_pending.is_some() || self.status_pending.is_some()
    }
    fn dirty(&self) -> bool {
        self.avatar.has_draft()
            || self.banner.has_draft()
            || self.display != s(&self.confirmed, "global_name")
            || self.pronouns != s(&self.confirmed, "pronouns")
            || self.accent != self.confirmed["accent_color"].as_u64().map(|v| v as u32)
            || self.bio != s(&self.confirmed, "bio")
            || self.status != s(&self.confirmed["custom_status"], "text")
            || self.emoji != self.confirmed["custom_status"]
    }
    fn reset(&mut self, key: &str) {
        let v = &self.confirmed;
        match key {
            "global_name" => self.display = s(v, key).into(),
            "pronouns" => self.pronouns = s(v, key).into(),
            "accent_color" => self.accent = v[key].as_u64().map(|v| v as u32),
            "avatar" => self.avatar = Default::default(),
            "banner" => self.banner = Default::default(),
            "bio" => self.bio = s(v, key).into(),
            "custom_status" => {
                self.status = s(&v[key], "text").into();
                self.emoji = v[key].clone();
            }
            _ => {}
        }
    }
    fn failure(&mut self, error: &str) {
        self.note = error.into();
        self.failed = true;
    }
    fn update(&mut self, kind: &str, data: &Value) {
        if s(data, "owner") != self.owner {
            return;
        }
        let token = s(data, "token");
        let error = data["error"].as_str();
        let value = &data["value"];
        if kind == "profile-editor-loaded" {
            if !self.loading || token != self.load_token {
                return;
            }
            self.loading = false;
            if let Some(message) = error {
                return self.failure(message);
            }
            if !value.is_object() {
                return self.failure("Discord no devolvió el perfil.");
            }
            self.confirmed = value.clone();
            for key in [
                "global_name",
                "pronouns",
                "accent_color",
                "avatar",
                "banner",
                "bio",
                "custom_status",
            ] {
                self.reset(key);
            }
            self.ready = true;
            self.note.clear();
            self.failed = false;
            return;
        }
        let (field, label) = match s(data, "kind") {
            "bio" if self.bio_pending.as_deref() == Some(token) => {
                self.bio_pending = None;
                ("bio", "Biografía guardada")
            }
            "status" if self.status_pending.as_deref() == Some(token) => {
                self.status_pending = None;
                ("custom_status", "Estado guardado")
            }
            other => {
                let Some((field, id)) = &self.field_pending else {
                    return;
                };
                if id != token || (*field != other && !(other == "field" && error.is_some())) {
                    return;
                }
                let key = *field;
                self.field_pending = None;
                (
                    key,
                    match key {
                        "global_name" => "Nombre guardado",
                        "pronouns" => "Pronombres guardados",
                        "avatar" => "Avatar actualizado",
                        "banner" => "Banner actualizado",
                        _ => "Color actualizado",
                    },
                )
            }
        };
        if let Some(message) = error {
            return self.failure(message);
        }
        let Some(saved) = value.get(field) else {
            return self.failure("No se pudo confirmar el cambio. Recarga antes de reintentar.");
        };
        self.confirmed[field] = saved.clone();
        self.reset(field);
        self.note = format!("{label} en Discord.");
        self.failed = false;
    }
}

impl NotDiscordUi {
    fn send_profile_request(
        &mut self,
        owner: &str,
        kind: &str,
        token: &str,
        text: String,
        extra: String,
    ) -> bool {
        if self
            .command
            .send(UiAction {
                kind: kind.into(),
                id: token.into(),
                channel_id: owner.into(),
                text,
                extra,
            })
            .is_ok()
        {
            true
        } else {
            self.error = "El servicio de la aplicación se cerró. El borrador se conserva.".into();
            false
        }
    }
    pub(super) fn profile_editor_update(&mut self, kind: &str, data: &Value) {
        if let Some(editor) = &mut self.profile_editor {
            editor.update(kind, data);
        }
    }
    fn reload_editor(&mut self, editor: &mut Editor) {
        if editor.pending() {
            return;
        }
        editor.load_token = uuid::Uuid::new_v4().to_string();
        editor.loading = true;
        editor.note.clear();
        if !self.send_profile_request(
            &editor.owner,
            "profile-editor-load",
            &editor.load_token,
            String::new(),
            String::new(),
        ) {
            editor.loading = false;
            editor.failure(&self.error);
        }
    }
    fn open_profile_editor(&mut self, owner: &str) {
        let mut editor = Editor::new(owner.into());
        self.reload_editor(&mut editor);
        self.profile_editor = Some(editor);
    }
    pub(super) fn draw_profile_editor(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        person: &Person,
    ) {
        if state
            .current_user
            .as_ref()
            .is_none_or(|me| me.id != person.id)
        {
            return;
        }
        let active = self
            .profile_editor
            .as_ref()
            .is_some_and(|editor| editor.owner == person.id && editor.quick);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(theme::primary(&self.theme, "Editar perfil"))
                .clicked()
            {
                self.open_profile_settings();
            }
            if !state.demo
                && ui
                    .button(if active {
                        "Ocultar edición rápida"
                    } else {
                        "Editar estado y biografía"
                    })
                    .clicked()
            {
                if let Some(editor) = self
                    .profile_editor
                    .as_mut()
                    .filter(|e| e.owner == person.id)
                {
                    editor.quick = !active;
                } else {
                    self.open_profile_editor(&person.id);
                }
            }
        });
        if !active || matches!(self.dialog, Some(Dialog::Settings)) {
            return;
        }
        if let Some(mut editor) = self.profile_editor.take() {
            egui::Frame::new()
                .fill(self.theme.surface)
                .corner_radius(8)
                .inner_margin(14)
                .show(ui, |ui| {
                    self.profile_status_fields(ui, state, &mut editor);
                    self.editor_feedback(ui, state, &mut editor);
                });
            self.profile_editor = Some(editor);
        }
    }
    fn editor_feedback(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, editor: &mut Editor) {
        if editor.loading {
            ui.label("Cargando perfil…");
            return;
        }
        if editor.pending() {
            ui.label("Guardando en Discord…");
            return;
        }
        if !editor.note.is_empty() {
            ui.colored_label(
                if editor.failed {
                    ui.visuals().error_fg_color
                } else {
                    self.theme.ink
                },
                &editor.note,
            );
        }
        if !state.demo
            && ui
                .small_button(if editor.dirty() {
                    "Descartar borradores y recargar"
                } else {
                    "Recargar perfil"
                })
                .clicked()
        {
            self.reload_editor(editor);
        }
    }
    fn profile_status_fields(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        editor: &mut Editor,
    ) {
        let display_presence = self.visual_presence(state);
        ui.horizontal_wrapped(|ui| {
            ui.label("Disponibilidad");
            ui.add_enabled_ui(!state.demo, |ui| {
                egui::ComboBox::from_id_salt("profile-presence")
                    .selected_text(if display_presence == "invisible" {
                        "Invisible"
                    } else {
                        presence_label(&display_presence)
                    })
                    .show_ui(ui, |ui| {
                        for (value, label) in [
                            ("online", "En línea"),
                            ("idle", "Ausente"),
                            ("dnd", "No molestar"),
                            ("invisible", "Invisible"),
                        ] {
                            if ui
                                .selectable_label(display_presence == value, label)
                                .clicked()
                            {
                                self.choose_presence(state, value);
                            }
                        }
                    });
            });
        });
        self.presence_note(ui, state);

        ui.add_enabled_ui(editor.ready && !editor.loading && !editor.pending(), |ui| {
            ui.label("Estado personalizado");
            if let Some(error) = editor.confirmed["status_error"].as_str() {
                ui.small(error);
            }
            ui.add_enabled_ui(editor.confirmed.get("custom_status").is_some(), |ui| {
                ui.add(
                    bordered(
                        egui::TextEdit::singleline(&mut editor.status)
                            .id_salt("profile-status")
                            .char_limit(128)
                            .desired_width(ui.available_width()),
                    )
                    .focus_salt("profile-status")
                    .submit_action("profile-status"),
                );
                if !s(&editor.emoji, "emoji_id").is_empty()
                    || !s(&editor.emoji, "emoji_name").is_empty()
                {
                    let name = if s(&editor.emoji, "emoji_name").is_empty() {
                        "Emoji personalizado".to_string()
                    } else {
                        s(&editor.emoji, "emoji_name").to_string()
                    };
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("Emoji actual: {name}"));
                        if ui.small_button("Quitar emoji").clicked() {
                            editor.emoji = Value::Null;
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!("{} / 128", editor.status.chars().count()));
                    if ui
                        .add_enabled(!state.demo, theme::primary(&self.theme, "Guardar estado"))
                        .clicked()
                        || ui.is_enabled()
                            && !state.demo
                            && super::input_ownership::take_action(ui.ctx(), "profile-status")
                    {
                        let token = uuid::Uuid::new_v4().to_string();
                        if self.send_profile_request(
                            &editor.owner,
                            "custom-status",
                            &token,
                            editor.status.clone(),
                            editor.emoji.to_string(),
                        ) {
                            editor.status_pending = Some(token);
                            editor.note.clear();
                        } else {
                            editor.note = self.error.clone();
                            editor.failed = true;
                        }
                    }
                    if ui
                        .add_enabled(!state.demo, egui::Button::new("Borrar estado"))
                        .clicked()
                    {
                        let token = uuid::Uuid::new_v4().to_string();
                        if self.send_profile_request(
                            &editor.owner,
                            "custom-status",
                            &token,
                            String::new(),
                            String::new(),
                        ) {
                            editor.status_pending = Some(token);
                            editor.note.clear();
                        } else {
                            editor.note = self.error.clone();
                            editor.failed = true;
                        }
                    }
                });
            });
            ui.add_space(8.);
            ui.label("Biografía");
            if editor.ready && editor.confirmed.get("bio").is_none() {
                ui.small("Discord no devolvió tu biografía.");
            }
            ui.add_enabled_ui(editor.confirmed.get("bio").is_some(), |ui| {
                ui.add(
                    bordered(
                        egui::TextEdit::multiline(&mut editor.bio)
                            .id_salt("profile-bio")
                            .char_limit(190)
                            .desired_rows(4)
                            .desired_width(ui.available_width()),
                    )
                    .focus_salt("profile-bio"),
                );
                let length = editor.bio.encode_utf16().count();
                ui.horizontal_wrapped(|ui| {
                    ui.small(format!("{length} / 190"));
                    if ui
                        .add_enabled(
                            !state.demo && length <= 190,
                            theme::primary(&self.theme, "Guardar biografía"),
                        )
                        .clicked()
                    {
                        let token = uuid::Uuid::new_v4().to_string();
                        if self.send_profile_request(
                            &editor.owner,
                            "save-profile-bio",
                            &token,
                            editor.bio.clone(),
                            String::new(),
                        ) {
                            editor.bio_pending = Some(token);
                            editor.note.clear();
                        } else {
                            editor.note = self.error.clone();
                            editor.failed = true;
                        }
                    }
                });
            });
        });
    }
    pub(super) fn open_profile_avatar(&mut self, person: &Person) {
        if let Some(url) = self.pictures.avatar_viewer_url(&self.ctx, person) {
            self.viewer = Some(Viewer {
                url,
                local_path: None,
                zoom: 1.,
                pan: egui::Vec2::ZERO,
            });
        }
    }
    pub(super) fn profile_avatar_button(
        &mut self,
        ui: &mut egui::Ui,
        person: &Person,
        presence: &str,
        size: f32,
    ) -> egui::Response {
        let response = self.pictures.profile_avatar(ui, person, size);
        if !presence.is_empty() {
            let pos = response.rect.right_bottom() - egui::vec2(size * 0.12, size * 0.12);
            ui.painter()
                .circle_filled(pos, size * 0.14, self.theme.panel);
            ui.painter()
                .circle_filled(pos, size * 0.105, presence_color(presence));
        }
        response.on_hover_text("Ampliar foto de perfil")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn availability_clicked_in_the_profile_projects_immediately_with_the_real_frame_owner() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let me = Person {
            id: "100".into(),
            name: "Profile owner".into(),
            ..Default::default()
        };
        let state = AppSnapshot {
            signed_in: true,
            current_user: Some(me.clone()),
            notification_generation: 7,
            self_presence: "online".into(),
            view: "profile".into(),
            selected_channel_id: "200".into(),
            ..Default::default()
        };
        let mut editor = Editor::new(me.id.clone());
        editor.loading = false;
        editor.ready = true;
        editor.bio = "Unsaved bio".into();
        editor.status = "Unsaved custom status".into();
        app.profile_editor = Some(editor);
        app.state = AppSnapshot::welcome();
        let ctx = app.ctx.clone();
        ctx.style_mut(|style| style.animation_time = 0.);
        let draw = |app: &mut NotDiscordUi, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800., 750.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.draw_profile_editor(ui, &state, &me));
                },
            )
        };
        let text = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.pos + text.galley.size() / 2.)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing profile text {label}"))
        };
        let pointer = |point, pressed| {
            vec![
                egui::Event::PointerMoved(point),
                egui::Event::PointerButton {
                    pos: point,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let mut output = draw(&mut app, vec![]);
        for _ in 0..3 {
            output = draw(&mut app, vec![]);
        }
        let combo = text(&output, "En línea");
        for pressed in [true, false] {
            draw(&mut app, pointer(combo, pressed));
        }
        for _ in 0..3 {
            output = draw(&mut app, vec![]);
        }
        let dnd = text(&output, "No molestar");
        for pressed in [true, false] {
            draw(&mut app, pointer(dnd, pressed));
        }
        let action = commands.try_recv().unwrap();
        assert_eq!(
            (action.kind.as_str(), action.text.as_str()),
            ("status", "dnd")
        );
        assert!(!action.id.is_empty());
        assert_eq!(
            serde_json::from_str::<Value>(&action.extra).unwrap(),
            serde_json::json!({"account_id":"100","generation":7})
        );
        assert_eq!(app.visual_presence(&state), "dnd");
        assert_eq!(state.self_presence, "online");
        assert!(
            !app.state.signed_in,
            "drawing still owns the extracted frame snapshot"
        );
        output = draw(&mut app, vec![]);
        text(&output, "No molestar");
        text(&output, "Cambiando estado…");
        let editor = app.profile_editor.as_ref().unwrap();
        assert_eq!(editor.bio, "Unsaved bio");
        assert_eq!(editor.status, "Unsaved custom status");
        app.choose_presence(&state, "dnd");
        assert!(
            commands.try_recv().is_err(),
            "an identical pending choice is coalesced"
        );
    }
    #[test]
    fn only_own_profile_exposes_editing_and_drafts_survive_failed_saves() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let me = Person {
            id: "10".into(),
            name: "Self".into(),
            ..Default::default()
        };
        let state = AppSnapshot {
            signed_in: true,
            current_user: Some(me.clone()),
            ..Default::default()
        };
        let ctx = app.ctx.clone();
        let other = Person {
            id: "20".into(),
            ..Default::default()
        };
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default()
                .show(ctx, |ui| app.draw_profile_editor(ui, &state, &other));
        });
        assert!(output.shapes.iter().all(|_| app.profile_editor.is_none()));
        assert!(commands.try_recv().is_err());
        app.open_profile_editor(&me.id);
        let action = commands.try_recv().unwrap();
        assert_eq!(action.kind, "profile-editor-load");
        app.profile_editor_update("profile-editor-loaded",&serde_json::json!({"owner":"10","token":action.id,"value":{"bio":"Current","custom_status":{"text":"Hello"}}}));
        let editor = app.profile_editor.as_mut().unwrap();
        assert!(editor.ready);
        editor.bio = "Unsaved".into();
        editor.bio_pending = Some("save".into());
        app.profile_editor_update(
            "profile-edit-result",
            &serde_json::json!({"owner":"10","token":"stale","kind":"bio","value":{"bio":"Old"}}),
        );
        assert_eq!(app.profile_editor.as_ref().unwrap().bio, "Unsaved");
        app.profile_editor_update(
            "profile-edit-result",
            &serde_json::json!({"owner":"10","token":"save","kind":"bio","error":"Offline"}),
        );
        let editor = app.profile_editor.as_ref().unwrap();
        assert_eq!(editor.bio, "Unsaved");
        assert!(editor.bio_pending.is_none());
        assert!(editor.failed);
    }
    #[test]
    fn profile_avatar_opens_same_remote_viewer_without_sending_account_actions() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        app.open_profile_avatar(&Person {
            id: "20".into(),
            avatar_url: Some(
                "https://cdn.discordapp.com/avatars/20/avatar.webp?size=128&hm=keep".into(),
            ),
            ..Default::default()
        });
        let viewer = app.viewer.as_ref().unwrap();
        assert!(viewer.local_path.is_none());
        assert!(viewer.url.contains("size=2048"));
        assert!(viewer.url.contains("hm=keep"));
        assert_eq!(viewer.zoom, 1.);
        assert!(commands.try_recv().is_err());
    }
}
