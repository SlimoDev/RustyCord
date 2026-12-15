use super::*;

pub(super) struct Editor {
    id: String,
    name: String,
    volume: f64,
    emoji: String,
    delete: bool,
    path: Option<PathBuf>,
    file_error: String,
    submitted: bool,
}

impl Editor {
    pub(super) fn new() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            volume: 1.,
            emoji: String::new(),
            delete: false,
            path: None,
            file_error: String::new(),
            submitted: false,
        }
    }

    pub(super) fn for_sound(sound: &Sound, delete: bool) -> Self {
        Self {
            id: sound.id.clone(),
            name: sound.name.clone(),
            volume: sound.volume.clamp(0., 1.),
            emoji: if sound.emoji_id.is_empty() {
                sound.emoji.clone()
            } else {
                sound.emoji_id.clone()
            },
            delete,
            ..Self::new()
        }
    }

    pub(super) fn completed(&mut self, next: &Catalogue) -> bool {
        if !self.submitted || next.managing {
            return false;
        }
        if !next.error.is_empty() {
            self.submitted = false;
            return false;
        }
        next.loading || !next.status.is_empty()
    }

    fn authorized(&self, data: &Catalogue) -> bool {
        if data.guild_id.is_empty() || !data.source.is_empty() {
            return false;
        }
        if self.id.is_empty() {
            return data.can_create && !self.delete;
        }
        data.items.iter().any(|s| {
            s.id == self.id
                && s.guild_id == data.guild_id
                && s.manageable
                && (!self.delete || s.name == self.name)
        })
    }

    fn choose_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Elige el sonido para el servidor")
            .add_filter("Audio del panel", &["mp3", "ogg"])
            .pick_file()
        else {
            return;
        };
        let valid = path.to_str().is_some()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("mp3") || ext.eq_ignore_ascii_case("ogg")
                })
            && path
                .metadata()
                .is_ok_and(|file| file.is_file() && (1..=512 * 1024).contains(&file.len()));
        if !valid {
            self.path = None;
            self.file_error = "Elige un MP3 u Ogg válido de hasta 512 KiB.".into();
            return;
        }
        self.file_error.clear();
        self.path = Some(path);
    }

    fn payload(&self) -> Option<(&'static str, String)> {
        if !self.delete && !(2..=32).contains(&self.name.trim().chars().count()) {
            return None;
        }
        let mut value = serde_json::json!({
            "name": self.name.trim(), "volume": self.volume, "emoji": self.emoji.trim()
        });
        let kind = if self.id.is_empty() {
            value["path"] = self.path.as_ref()?.to_str()?.into();
            "soundboard-create"
        } else if self.delete {
            "soundboard-delete"
        } else {
            "soundboard-edit"
        };
        Some((kind, value.to_string()))
    }

    pub(super) fn draw(
        &mut self,
        panel: &Panel,
        app: &mut NotDiscordUi,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        local: bool,
    ) -> bool {
        let data = &panel.catalogue;
        let guild = state
            .guilds
            .iter()
            .find(|g| g.id == data.guild_id)
            .map_or("servidor de la llamada", |g| g.name.as_str());
        let create = self.id.is_empty();
        let (title, confirm) = if create {
            ("Añadir sonido", "Subir al servidor")
        } else if self.delete {
            ("Eliminar sonido", "Confirmar eliminación")
        } else {
            ("Editar sonido", "Guardar cambios")
        };
        ui.heading(title);
        ui.weak(guild);
        ui.separator();
        if self.submitted || data.managing {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Esperando la respuesta de Discord…");
            });
            return true;
        }
        if !local || !self.authorized(data) {
            ui.label("El sonido o los permisos cambiaron. Vuelve al panel y recarga el catálogo.");
            return !ui.button("Volver al panel").clicked();
        }
        if self.delete {
            ui.label(format!(
                "¿Quieres eliminar «{}» de «{guild}» para todos sus miembros?",
                self.name
            ));
            ui.strong("Esta acción es permanente.");
        } else {
            if create {
                ui.label("MP3 u Ogg de hasta 512 KiB y 5,2 segundos.");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Elegir archivo…").clicked() {
                        self.choose_file();
                    }
                    if let Some(filename) = self.path.as_ref().and_then(|p| p.file_name()) {
                        ui.label(filename.to_string_lossy().as_ref());
                    }
                });
                if !self.file_error.is_empty() {
                    ui.colored_label(ui.visuals().error_fg_color, &self.file_error);
                }
            }
            ui.label("Nombre del sonido · 2 a 32 caracteres");
            ui.add(bordered(
                egui::TextEdit::singleline(&mut self.name)
                    .char_limit(32)
                    .desired_width(f32::INFINITY),
            ));
            ui.label("Emoji opcional");
            ui.add(bordered(
                egui::TextEdit::singleline(&mut self.emoji)
                    .char_limit(64)
                    .hint_text("Emoji o ID de emoji personalizado")
                    .desired_width(f32::INFINITY),
            ));
            ui.label("Volumen del sonido para todos");
            ui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).fixed_decimals(2));
        }
        if !data.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &data.error);
        }
        ui.separator();
        let mut keep = true;
        ui.horizontal_wrapped(|ui| {
            if ui.button("Cancelar").clicked() {
                keep = false;
            }
            let payload = self.payload();
            let mut button = theme::primary(&app.theme, confirm);
            if self.delete {
                button = button.fill(Color32::from_rgb(172, 45, 64));
            }
            if ui
                .push_id(("confirm-board", self.delete, &self.id), |ui| {
                    ui.add_enabled(!data.loading && !data.sending && payload.is_some(), button)
                })
                .inner
                .clicked()
                && let Some((kind, text)) = payload
            {
                app.send(kind, &self.id, text, &panel.instance, &panel.channel);
                self.submitted = true;
            }
        });
        keep
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn server_management_is_scoped_and_edit_preserves_custom_emoji_without_file() {
        let mut data = Catalogue {
            guild_id: "200".into(),
            can_create: true,
            items: vec![Sound {
                guild_id: "200".into(),
                id: "3".into(),
                name: "Risas".into(),
                emoji_id: "888".into(),
                volume: 0.57,
                manageable: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let create = Editor::new();
        assert!(create.authorized(&data) && create.payload().is_none());
        let edit = Editor::for_sound(&data.items[0], false);
        let delete = Editor::for_sound(&data.items[0], true);
        let (kind, payload) = edit.payload().unwrap();
        let body: Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(kind, "soundboard-edit");
        assert_eq!(body["emoji"], "888");
        assert!(body.get("path").is_none());
        assert!(edit.authorized(&data) && delete.authorized(&data));
        data.items[0].name = "Otro nombre".into();
        assert!(!delete.authorized(&data));
        data.source = "300".into();
        assert!(!create.authorized(&data) && !edit.authorized(&data));
        data.source.clear();
        data.items[0].manageable = false;
        assert!(!edit.authorized(&data));
    }
}
