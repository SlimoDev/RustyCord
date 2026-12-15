use super::*;
use std::collections::BTreeSet;
mod editor;
use editor::Editor;

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Catalogue {
    instance: String,
    channel_id: String,
    guild_id: String,
    source: String,
    loading: bool,
    sending: bool,
    can_send: bool,
    can_external: bool,
    can_create: bool,
    managing: bool,
    error: String,
    status: String,
    volume: u8,
    items: Vec<Sound>,
}

#[derive(Default, serde::Deserialize)]
#[serde(default)]
struct Sound {
    id: String,
    guild_id: String,
    name: String,
    emoji: String,
    emoji_id: String,
    available: bool,
    volume: f64,
    manageable: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Filter {
    #[default]
    All,
    Favorites,
    Discord,
    Server,
}

#[derive(Default)]
pub(super) struct Panel {
    channel: String,
    instance: String,
    source: String,
    catalogue: Catalogue,
    favorites_path: PathBuf,
    favorites: BTreeSet<String>,
    favorite_error: String,
    query: String,
    filter: Filter,
    selected: String,
    preview: bool,
    volume: u8,
    previous_volume: u8,
    dragging_volume: bool,
    editor: Option<Editor>,
}

impl Panel {
    fn current(&self, state: &AppSnapshot) -> bool {
        state.voice_connected
            && self.channel == state.call_channel_id
            && self.instance == state.call_instance_id.to_string()
    }

    fn send(&self, app: &mut NotDiscordUi, kind: &str, id: &str) {
        app.send(kind, id, "", &self.instance, &self.channel);
    }

    fn load(&mut self, app: &mut NotDiscordUi, source: String) {
        self.selected.clear();
        self.source = source;
        self.catalogue = Catalogue {
            loading: true,
            ..Default::default()
        };
        self.send(app, "soundboard-open", &self.source);
    }

    fn toggle_favorite(&mut self, id: String) {
        let result = (|| -> Result<_, String> {
            let mut next: BTreeSet<String> =
                crate::storage::read_json_checked(&self.favorites_path, 32768)?;
            if !next.remove(&id) {
                if next.len() >= 512 {
                    return Err("Ya tienes 512 sonidos favoritos.".into());
                }
                next.insert(id);
            }
            crate::storage::save_json(&self.favorites_path, &next)?;
            Ok(next)
        })();
        match result {
            Ok(next) => {
                self.favorites = next;
                self.favorite_error.clear();
            }
            Err(error) => self.favorite_error = error,
        }
    }

    fn denial(&self, item: &Sound) -> Option<&'static str> {
        let data = &self.catalogue;
        if !item.available {
            Some("Este sonido ya no está disponible.")
        } else if !data.can_send {
            Some("No puedes enviar sonidos en esta llamada.")
        } else if !item.guild_id.is_empty() && item.guild_id != data.guild_id && !data.can_external
        {
            Some("Este canal no permite sonidos de otros servidores.")
        } else {
            None
        }
    }

    fn matches(&self, item: &Sound, query: &str) -> bool {
        let show = match self.filter {
            Filter::All => true,
            Filter::Favorites => self.favorites.contains(&item.id),
            Filter::Discord => item.guild_id.is_empty(),
            Filter::Server => !item.guild_id.is_empty(),
        };
        show && (query.is_empty()
            || item.name.to_lowercase().contains(query)
            || item.emoji.contains(query))
    }

    fn volume_row(&mut self, app: &mut NotDiscordUi, ui: &mut egui::Ui) {
        let mut commit = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Volumen local");
            let slider = ui
                .add(egui::Slider::new(&mut self.volume, 0..=100).suffix(" %"))
                .on_hover_text("Ajusta solo el volumen que escuchas del panel de sonidos.");
            self.dragging_volume = slider.dragged();
            commit = slider.drag_stopped() || slider.changed() && !self.dragging_volume;
            if ui
                .button(if self.volume == 0 {
                    "Reactivar"
                } else {
                    "Silenciar"
                })
                .clicked()
            {
                if self.volume == 0 {
                    self.volume = self.previous_volume;
                } else {
                    self.previous_volume = self.volume;
                    self.volume = 0;
                }
                commit = true;
            }
            if ui
                .button("Detener")
                .on_hover_text("Detener la vista previa local")
                .clicked()
            {
                self.send(app, "soundboard-stop", "");
                self.preview = false;
            }
        });
        if commit {
            self.send(app, "soundboard-volume", &self.volume.to_string());
        }
    }

    fn draw(&mut self, app: &mut NotDiscordUi, ui: &mut egui::Ui, state: &AppSnapshot) {
        let busy = self.catalogue.loading || self.catalogue.sending || self.catalogue.managing;
        let local = !state.call_guild_id.is_empty()
            && self.source.is_empty()
            && state.call_guild_id == self.catalogue.guild_id;
        if let Some(mut editor) = self.editor.take() {
            if editor.draw(self, app, ui, state, local) {
                self.editor = Some(editor);
            }
            return;
        }
        if self.catalogue.managing {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Guardando cambios en el servidor…");
            });
            return;
        }
        let mut source = self.source.clone();
        let label = if source.is_empty() {
            if state.call_guild_id.is_empty() {
                "Discord"
            } else {
                "Servidor de la llamada"
            }
        } else {
            state
                .guilds
                .iter()
                .find(|g| g.id == source)
                .map_or("Otro servidor", |g| g.name.as_str())
        };
        let mut reload = false;
        ui.add_enabled_ui(!busy, |ui| {
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("soundboard-source")
                    .truncate()
                    .width((ui.available_width() - 120.).clamp(96., 310.))
                    .selected_text(label)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut source,
                            String::new(),
                            if state.call_guild_id.is_empty() {
                                "Discord"
                            } else {
                                "Servidor de la llamada"
                            },
                        );
                        for guild in state
                            .guilds
                            .iter()
                            .filter(|g| !g.id.is_empty() && g.id != state.call_guild_id)
                        {
                            ui.selectable_value(&mut source, guild.id.clone(), &guild.name);
                        }
                    });
                reload = ui.button("Recargar").clicked();
                if local && self.catalogue.can_create && ui.button("Añadir sonido").clicked() {
                    self.editor = Some(Editor::new());
                }
            });
        });
        if reload || self.source != source {
            self.load(app, source);
        }
        if self.catalogue.loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Cargando sonidos…");
            });
            return;
        }
        self.volume_row(app, ui);
        ui.separator();
        let search = egui::Id::new(("soundboard-search", &self.instance));
        ui.add(
            bordered(
                egui::TextEdit::singleline(&mut self.query)
                    .id(search)
                    .desired_width(f32::INFINITY)
                    .char_limit(100)
                    .hint_text("Buscar por nombre o emoji"),
            )
            .focus_id(search),
        );
        ui.horizontal_wrapped(|ui| {
            for (filter, label) in [
                (Filter::All, "Todos"),
                (Filter::Favorites, "Favoritos"),
                (Filter::Discord, "Discord"),
                (Filter::Server, "Servidor"),
            ] {
                ui.selectable_value(&mut self.filter, filter, label);
            }
        });
        let data = &self.catalogue;
        let query = self.query.trim().to_lowercase();
        let choices: Vec<_> = data
            .items
            .iter()
            .filter(|item| self.matches(item, &query))
            .collect();
        if !choices.iter().any(|item| item.id == self.selected) {
            self.selected.clear();
        }
        let mut favorite = None;
        let mut preview = None;
        let mut select = None;
        let row_height = ui.spacing().interact_size.y.max(36.);
        let height = (ui.ctx().content_rect().height() - 390.).clamp(100., 256.);
        if choices.is_empty() {
            ui.weak(if self.filter == Filter::Favorites {
                "No hay favoritos en esta selección. Usa la estrella para guardarlos."
            } else {
                "No hay sonidos para esta selección."
            });
        } else {
            theme::vertical_scroll(ui)
                .id_salt(("soundboard-items", &self.source, self.filter, &query))
                .max_height(height)
                .auto_shrink([false, false])
                .show_rows(ui, row_height, choices.len(), |ui, rows| {
                    for index in rows {
                        let item = choices[index];
                        ui.push_id(&item.id, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_height(row_height);
                                let star = self.favorites.contains(&item.id);
                                if ui
                                    .selectable_label(star, if star { "★" } else { "☆" })
                                    .on_hover_text(if star {
                                        "Quitar de favoritos"
                                    } else {
                                        "Guardar en favoritos"
                                    })
                                    .clicked()
                                {
                                    favorite = Some(item.id.clone());
                                }
                                if item.emoji.is_empty() && item.emoji_id.is_empty() {
                                    ui.add_sized([22., 22.], egui::Label::new("♫"));
                                } else {
                                    app.emoji(
                                        ui,
                                        &StatusEmoji {
                                            id: item.emoji_id.clone(),
                                            name: item.emoji.clone(),
                                            animated: false,
                                        },
                                        22.,
                                    );
                                }
                                let width = (ui.available_width() - 94.).max(30.);
                                let title =
                                    egui::Button::selectable(item.id == self.selected, &item.name)
                                        .truncate();
                                if ui
                                    .add_sized([width, row_height - 2.], title)
                                    .on_hover_text(&item.name)
                                    .clicked()
                                {
                                    select = Some(item.id.clone());
                                }
                                let can_preview =
                                    item.available && self.volume > 0 && !state.self_deaf;
                                if ui
                                    .add_enabled(can_preview, egui::Button::new("Escuchar"))
                                    .on_hover_text("Solo tú lo escucharás")
                                    .on_disabled_hover_text(
                                        "Revisa el volumen, el audio y la disponibilidad.",
                                    )
                                    .clicked()
                                {
                                    preview = Some(item.id.clone());
                                }
                            });
                        });
                    }
                });
        }
        if let Some(id) = select {
            self.selected = id;
        }
        if let Some(id) = preview {
            self.send(app, "soundboard-preview", &id);
            self.preview = true;
        }
        ui.separator();
        if !data.error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &data.error);
        } else if !data.status.is_empty() {
            ui.label(&data.status);
        }
        if !self.favorite_error.is_empty() {
            ui.colored_label(ui.visuals().error_fg_color, &self.favorite_error);
        }
        if let Some(item) = choices.iter().find(|item| item.id == self.selected) {
            let reason = self.denial(item);
            if let Some(message) = reason {
                ui.weak(message);
            }
            ui.horizontal_wrapped(|ui| {
                if ui
                    .push_id(("send", &item.id), |ui| {
                        ui.add_enabled(
                            !busy && reason.is_none(),
                            theme::primary(
                                &app.theme,
                                if data.sending {
                                    "Enviando…"
                                } else {
                                    "Enviar a la llamada"
                                },
                            ),
                        )
                    })
                    .inner
                    .clicked()
                {
                    self.send(app, "soundboard-send", &item.id);
                }
                ui.strong(&item.name);
            });
            if local && item.manageable {
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Editar sonido").clicked() {
                            self.editor = Some(Editor::for_sound(item, false));
                        }
                        if ui.button("Eliminar del servidor…").clicked() {
                            self.editor = Some(Editor::for_sound(item, true));
                        }
                    });
                });
            }
        } else {
            ui.weak("Elige un nombre para enviarlo a la llamada. Escuchar es privado.");
        }
        if let Some(id) = favorite {
            self.toggle_favorite(id);
        }
    }
}

impl NotDiscordUi {
    pub(super) fn open_soundboard(&mut self, state: &AppSnapshot) {
        let Some(account) = state
            .current_user
            .as_ref()
            .and_then(|user| user.id.parse::<u64>().ok())
        else {
            return;
        };
        if !state.voice_connected || state.call_channel_id.is_empty() {
            return;
        }
        let path = self
            .data_dir
            .join(format!("soundboard-favorites-{account}.json"));
        let mut panel = Panel {
            channel: state.call_channel_id.clone(),
            instance: state.call_instance_id.to_string(),
            favorites: crate::storage::read_json(&path, 32768),
            favorites_path: path,
            previous_volume: 100,
            ..Default::default()
        };
        panel.load(self, String::new());
        self.soundboard = Some(panel);
        self.dialog = Some(Dialog::Soundboard);
    }

    pub(super) fn receive_soundboard(&mut self, data: Value) {
        let Some(panel) = &mut self.soundboard else {
            return;
        };
        let Ok(next) = serde_json::from_value::<Catalogue>(data) else {
            return;
        };
        if next.instance != panel.instance
            || next.channel_id != panel.channel
            || next.source != panel.source
        {
            return;
        }
        if !panel.dragging_volume {
            panel.volume = next.volume.min(100);
        }
        if let Some(editor) = &mut panel.editor
            && editor.completed(&next)
        {
            panel.editor = None;
            panel.selected.clear();
            panel.query.clear();
            panel.filter = Filter::Server;
        }
        panel.catalogue = next;
    }

    pub(super) fn sync_soundboard(&mut self, minimized: bool) {
        let Some(panel) = self.soundboard.as_ref() else {
            return;
        };
        if matches!(self.dialog, Some(Dialog::Soundboard)) {
            if !minimized && panel.current(&self.state) {
                return;
            }
            self.dialog = None;
        }
        if let Some(panel) = self.soundboard.take()
            && panel.preview
            && panel.current(&self.state)
        {
            panel.send(self, "soundboard-stop", "");
        }
    }

    pub(super) fn draw_soundboard(
        &mut self,
        ctx: &egui::Context,
        state: &AppSnapshot,
        open: &mut bool,
    ) {
        let Some(mut panel) = self.soundboard.take().filter(|p| p.current(state)) else {
            *open = false;
            return;
        };
        dialogs::centered_dialog(
            ctx,
            "Panel de sonidos",
            "soundboard-dialog",
            egui::vec2(568., 590.),
        )
        .open(open)
        .show(ctx, |ui| panel.draw(self, ui, state));
        self.soundboard = Some(panel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn navigating_keeps_soundboard_bound_to_call_and_rejects_late_catalogues() {
        let (mut app, _, mut actions) = super::super::tests::harness();
        app.state = super::super::tests::signed_in("123");
        app.state.voice_connected = true;
        app.state.call_channel_id = "456".into();
        app.state.call_instance_id = 77;
        let state = app.state.clone();
        app.open_soundboard(&state);
        let action = actions.try_recv().unwrap();
        assert_eq!(action.kind, "soundboard-open");
        assert_eq!(
            (action.channel_id.as_str(), action.extra.as_str()),
            ("456", "77")
        );
        app.state.selected_channel_id = "987".into();
        app.sync_soundboard(false);
        for (instance, channel, source) in
            [("76", "456", ""), ("77", "987", ""), ("77", "456", "99")]
        {
            app.receive_soundboard(
                json!({"instance":instance, "channel_id":channel, "source":source}),
            );
            assert!(app.soundboard.as_ref().unwrap().catalogue.loading);
        }
        app.receive_soundboard(json!({"instance":"77", "channel_id":"456", "volume":72}));
        assert_eq!(app.soundboard.as_ref().unwrap().volume, 72);
        app.state.call_instance_id += 1;
        app.sync_soundboard(false);
        assert!(app.soundboard.is_none() && app.dialog.is_none());
        assert!(actions.try_recv().is_err());
    }

    #[test]
    fn favorites_and_permission_checks_keep_external_sounds_separate() {
        let mut panel = Panel::default();
        panel.catalogue.guild_id = "200".into();
        panel.catalogue.can_send = true;
        panel.filter = Filter::Favorites;
        let mut sound = Sound {
            available: true,
            id: "2".into(),
            name: "Saludo".into(),
            ..Default::default()
        };
        assert!(!panel.matches(&sound, ""));
        panel.favorites.insert("2".into());
        assert!(panel.matches(&sound, "sal"));
        assert!(panel.denial(&sound).is_none());
        sound.guild_id = "300".into();
        assert!(panel.denial(&sound).is_some());
        panel.catalogue.can_external = true;
        assert!(panel.denial(&sound).is_none());
        sound.available = false;
        assert!(panel.denial(&sound).is_some());
    }
}
