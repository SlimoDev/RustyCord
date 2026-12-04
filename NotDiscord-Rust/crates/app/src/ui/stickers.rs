use super::*;
use crate::controller::stickers::{Scope, Sources};
use notdiscord_core::stickers::StickerChoice;
use std::ops::Range;

pub(super) const ID: &str = "sticker-picker";
const ROW_HEIGHT: f32 = 56.;
const GAP: f32 = 8.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Loading,
    Ready,
    Reload,
    Sending,
    Unknown,
    Checking,
    Sent,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    CurrentServer,
    Discord,
    OtherServers,
    Recent,
}

pub(super) struct Picker {
    scope: Scope,
    phase: Phase,
    sources: Sources,
    recents: Vec<String>,
    message: String,
    query: String,
    filter: Filter,
    selected: Option<String>,
    initial_focus: bool,
    visible_rows: Range<usize>,
    #[cfg(any(test, feature = "offline-probes"))]
    fixture_textures: HashMap<String, egui::TextureHandle>,
}

impl Picker {
    fn new(scope: Scope) -> Self {
        Self {
            scope,
            phase: Phase::Loading,
            sources: Sources::default(),
            recents: Vec::new(),
            message: String::new(),
            query: String::new(),
            filter: Filter::All,
            selected: None,
            initial_focus: true,
            visible_rows: 0..0,
            #[cfg(any(test, feature = "offline-probes"))]
            fixture_textures: HashMap::new(),
        }
    }

    fn choices(&self) -> Vec<&StickerChoice> {
        let query = self.query.trim().to_lowercase();
        let matches = |choice: &&StickerChoice| {
            query.is_empty()
                || [&choice.sticker.name, &choice.pack, &choice.keywords]
                    .into_iter()
                    .any(|field| field.to_lowercase().contains(&query))
        };
        match self.filter {
            Filter::All => self.sources.iter().filter(matches).collect(),
            Filter::CurrentServer => self.sources.guild.iter().filter(matches).collect(),
            Filter::Discord => self.sources.official.iter().filter(matches).collect(),
            Filter::OtherServers => self.sources.external.iter().filter(matches).collect(),
            Filter::Recent => self
                .recents
                .iter()
                .filter_map(|id| {
                    self.sources
                        .iter()
                        .find(|choice| choice.sendable && choice.sticker.id == *id)
                })
                .filter(matches)
                .collect(),
        }
    }

    fn search_id(&self) -> egui::Id {
        egui::Id::new(("sticker-search", &self.scope.opening))
    }

    fn choice_id(&self, id: &str) -> egui::Id {
        egui::Id::new(("sticker-choice", &self.scope.opening, id))
    }
}

impl NotDiscordUi {
    pub(super) fn sticker_picker_keyboard_scope(&self) -> Option<&str> {
        self.sticker_picker
            .as_ref()
            .map(|picker| picker.scope.opening.as_str())
    }

    pub(super) fn can_open_sticker_picker(&self, state: &AppSnapshot) -> bool {
        state.signed_in
            && !state.demo
            && !state.busy
            && state.view == "chat"
            && state.channel_access.allows("send")
            && !state.connection_phase.suspended()
            && state.network_safety == notdiscord_core::safety::SafetyState::Allowed
            && notdiscord_core::parsing::valid_id(&state.selected_channel_id)
    }

    pub(super) fn open_sticker_picker(&mut self, state: &AppSnapshot) {
        if !self.can_open_sticker_picker(state) {
            return;
        }
        let Some(user) = &state.current_user else {
            return;
        };
        self.close_content_picker();
        self.time_picker = None;
        self.close_sticker_picker();
        self.mention_closed = true;
        let scope = Scope {
            owner: user.id.clone(),
            generation: state.notification_generation,
            channel: state.selected_channel_id.clone(),
            opening: uuid::Uuid::new_v4().simple().to_string(),
        };
        let picker = Picker::new(scope);
        self.sticker_command("sticker-catalogue", &picker.scope, "");
        self.sticker_picker = Some(picker);
        self.ctx.request_repaint();
    }

    fn sticker_command(&mut self, kind: &str, scope: &Scope, id: &str) {
        if let Ok(wire) = serde_json::to_string(scope) {
            self.send(kind, id, "", wire, &scope.channel);
        }
    }

    pub(super) fn close_sticker_picker(&mut self) {
        if let Some(picker) = self.sticker_picker.take() {
            self.sticker_command("sticker-close", &picker.scope, "");
            self.ctx.memory_mut(|memory| {
                if let Some(focused) = memory.focused().filter(|id| {
                    *id == picker.search_id()
                        || picker
                            .sources
                            .iter()
                            .any(|choice| *id == picker.choice_id(&choice.sticker.id))
                }) {
                    memory.surrender_focus(focused);
                }
            });
        }
    }

    pub(super) fn sync_sticker_picker(&mut self) {
        if self.sticker_picker.as_ref().is_some_and(|picker| {
            !picker.scope.matches(&self.state) || !self.state.channel_access.allows("send")
        }) {
            self.close_sticker_picker();
        }
    }

    pub(super) fn receive_sticker_picker(&mut self, data: Value) {
        let Ok(scope) = serde_json::from_value::<Scope>(data["scope"].clone()) else {
            return;
        };
        let Some(picker) = self
            .sticker_picker
            .as_mut()
            .filter(|picker| picker.scope == scope && scope.matches(&self.state))
        else {
            return;
        };
        picker.message = s(&data, "message").to_owned();
        picker.phase = match data["phase"].as_str() {
            Some("ready") => {
                let Ok(sources) = serde_json::from_value(data["sources"].clone()) else {
                    return;
                };
                picker.sources = sources;
                picker.recents =
                    serde_json::from_value(data["recents"].clone()).unwrap_or_default();
                picker.initial_focus = true;
                Phase::Ready
            }
            Some("reload") => Phase::Reload,
            Some("sending") => Phase::Sending,
            Some("checking") => Phase::Checking,
            Some("unknown") => Phase::Unknown,
            Some("sent") => Phase::Sent,
            _ => return,
        };
        if picker.phase != Phase::Ready {
            picker.sources = Sources::default();
            picker.selected = None;
        }
    }

    pub(super) fn draw_sticker_picker(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        let Some(mut picker) = self.sticker_picker.take() else {
            return;
        };
        if !picker.scope.matches(state) || !state.channel_access.allows("send") {
            self.sticker_command("sticker-close", &picker.scope, "");
            return;
        }
        let can_request = !state.connection_phase.suspended()
            && state.network_safety == notdiscord_core::safety::SafetyState::Allowed
            && !state.busy;
        let mut open = true;
        let mut action = None;
        super::dialogs::centered_dialog(ctx, "Stickers", ID, egui::vec2(624., 528.))
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(GAP, GAP);
                let (stripe, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 4.),
                    egui::Sense::hover(),
                );
                theme::gradient(ui, stripe, self.theme.accent, self.theme.surface);
                match picker.phase {
                    Phase::Ready => {
                        if !picker.sources.warning.is_empty() {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(&picker.sources.warning);
                                if ui
                                    .add_enabled(can_request, egui::Button::new("Volver a cargar"))
                                    .clicked()
                                {
                                    action = Some("sticker-catalogue");
                                }
                            });
                        }
                        self.draw_sticker_choices(ui, &mut picker);
                        if self.draw_sticker_selection(ui, &picker, can_request) {
                            action = Some("sticker-send");
                        }
                    }
                    Phase::Loading => {
                        ui.label("Cargando el catálogo de stickers…");
                    }
                    Phase::Sending => {
                        ui.label("Enviando sticker…");
                    }
                    Phase::Checking => {
                        ui.label("Comprobando los mensajes recientes…");
                    }
                    Phase::Unknown => {
                        ui.label(&picker.message);
                        if ui
                            .add_enabled(
                                can_request && state.channel_access.allows("history"),
                                theme::primary(&self.theme, "Comprobar envío"),
                            )
                            .clicked()
                        {
                            action = Some("sticker-check");
                        }
                    }
                    Phase::Reload | Phase::Sent => {
                        ui.label(&picker.message);
                        let label = if picker.phase == Phase::Sent {
                            "Elegir otro sticker"
                        } else {
                            "Volver a cargar"
                        };
                        if ui
                            .add_enabled(can_request, theme::primary(&self.theme, label))
                            .clicked()
                        {
                            action = Some("sticker-catalogue");
                        }
                    }
                }
            });
        if !open {
            self.sticker_command("sticker-close", &picker.scope, "");
            return;
        }
        match action {
            Some("sticker-catalogue") => {
                self.sticker_command("sticker-close", &picker.scope, "");
                picker.scope.opening = uuid::Uuid::new_v4().simple().to_string();
                picker.phase = Phase::Loading;
                picker.sources = Sources::default();
                picker.selected = None;
                self.sticker_command("sticker-catalogue", &picker.scope, "");
            }
            Some("sticker-send") => {
                if let Some(id) = picker.selected.as_deref() {
                    self.sticker_command("sticker-send", &picker.scope, id);
                    picker.phase = Phase::Sending;
                    picker.sources = Sources::default();
                }
            }
            Some("sticker-check") => {
                self.sticker_command("sticker-check", &picker.scope, "");
                picker.phase = Phase::Checking;
            }
            _ => {}
        }
        self.sticker_picker = Some(picker);
    }

    fn draw_sticker_choices(&mut self, ui: &mut egui::Ui, picker: &mut Picker) {
        let search_id = picker.search_id();
        let columns = ((ui.available_width() + GAP) / (152. + GAP))
            .floor()
            .clamp(1., 3.) as usize;
        let focused = ui.memory(|memory| memory.focused());
        let (focused_choice, count) = {
            let choices = picker.choices();
            (
                choices
                    .iter()
                    .position(|choice| Some(picker.choice_id(&choice.sticker.id)) == focused),
                choices.len(),
            )
        };
        let search_owns = focused == Some(search_id);
        let advance = (focused_choice.is_some() || search_owns)
            .then(|| {
                ui.input_mut(|input| {
                    let keys = [
                        (egui::Key::ArrowDown, columns as isize),
                        (egui::Key::ArrowUp, -(columns as isize)),
                        (egui::Key::ArrowRight, 1),
                        (egui::Key::ArrowLeft, -1),
                    ];
                    keys.into_iter().find_map(|(key, step)| {
                        let active = focused_choice.is_some()
                            || search_owns && key == egui::Key::ArrowDown && count > 0;
                        (active && input.consume_key(egui::Modifiers::NONE, key)).then_some(step)
                    })
                })
            })
            .flatten();
        if advance.is_some() {
            ui.memory_mut(|memory| memory.move_focus(egui::FocusDirection::None));
        }
        let search = ui.add(
            bordered(
                egui::TextEdit::singleline(&mut picker.query)
                    .id(search_id)
                    .hint_text("Buscar por nombre o pack")
                    .desired_width(f32::INFINITY)
                    .char_limit(96),
            )
            .focus_id(search_id),
        );
        search.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, "Buscar stickers")
        });
        if std::mem::take(&mut picker.initial_focus) {
            search.request_focus();
        }
        let before = picker.filter;
        ui.horizontal_wrapped(|ui| {
            for (filter, label) in [
                (Filter::All, "Todos"),
                (Filter::CurrentServer, "Este servidor"),
                (Filter::Discord, "Packs de Discord"),
                (Filter::OtherServers, "Otros servidores"),
                (Filter::Recent, "Recientes"),
            ] {
                if theme::tab(ui, &self.theme, label, picker.filter == filter).clicked() {
                    picker.filter = filter;
                }
            }
        });
        if picker.filter == Filter::OtherServers {
            ui.label("Aquí aparecen catálogos que Discord ya compartió durante la conexión.");
        }

        let reset_scroll = search.changed() || picker.filter != before;
        let choices = picker.choices();
        if choices.is_empty() {
            picker.selected = None;
            ui.add_space(GAP);
            let message = if !picker.query.trim().is_empty() {
                "No hay stickers que coincidan con la búsqueda."
            } else if picker.filter == Filter::Recent {
                "Aquí aparecerán los stickers enviados que puedas volver a usar."
            } else {
                "Discord no proporcionó stickers para mostrar."
            };
            ui.label(message);
            return;
        }
        let keyboard_selection = advance.map(|step| {
            focused_choice.map_or(0, |index| {
                index.saturating_add_signed(step).min(choices.len() - 1)
            })
        });
        let target_row = keyboard_selection.map(|index| index / columns);
        let mut scroll = theme::vertical_scroll(ui)
            .id_salt(("sticker-choices", &picker.scope.opening))
            .max_height((ui.available_height() - 100.).clamp(100., 240.))
            .auto_shrink([false, true]);
        if reset_scroll {
            scroll = scroll.vertical_scroll_offset(0.);
        } else if let Some(row) = target_row.filter(|row| !picker.visible_rows.contains(row)) {
            scroll = scroll.vertical_scroll_offset(row as f32 * (ROW_HEIGHT + GAP));
        }
        let mut selected = keyboard_selection
            .map(|index| choices[index].sticker.id.clone())
            .or_else(|| {
                picker
                    .selected
                    .clone()
                    .filter(|id| choices.iter().any(|choice| choice.sticker.id == *id))
            });
        let mut visible_rows = 0..0;
        scroll.show_rows(
            ui,
            ROW_HEIGHT,
            choices.len().div_ceil(columns),
            |ui, rows| {
                visible_rows = rows.clone();
                let width =
                    ((ui.available_width() - GAP * (columns - 1) as f32) / columns as f32).max(1.);
                for row in rows {
                    ui.horizontal(|ui| {
                        for (index, choice) in
                            choices.iter().enumerate().skip(row * columns).take(columns)
                        {
                            let active = selected.as_deref() == Some(choice.sticker.id.as_str());
                            #[cfg(not(any(test, feature = "offline-probes")))]
                            let preview = None;
                            #[cfg(any(test, feature = "offline-probes"))]
                            let preview = picker.fixture_textures.get(&choice.sticker.id).cloned();
                            let response = draw_choice(
                                ui,
                                &self.theme,
                                &mut self.pictures,
                                choice,
                                picker.choice_id(&choice.sticker.id),
                                width,
                                active,
                                preview,
                            );
                            if keyboard_selection == Some(index) {
                                response.request_focus();
                            }
                            if response.clicked() || response.gained_focus() {
                                selected = Some(choice.sticker.id.clone());
                            }
                        }
                    });
                }
            },
        );
        picker.visible_rows = visible_rows;
        picker.selected = selected;
    }

    fn draw_sticker_selection(
        &mut self,
        ui: &mut egui::Ui,
        picker: &Picker,
        can_request: bool,
    ) -> bool {
        ui.separator();
        let selected = picker.selected.as_ref().and_then(|id| {
            picker
                .sources
                .iter()
                .find(|choice| choice.sticker.id == *id)
        });
        let Some(choice) = selected else {
            ui.add_enabled(false, theme::primary(&self.theme, "Enviar sticker"));
            return false;
        };
        let mut send = false;
        ui.horizontal_wrapped(|ui| {
            send = ui
                .add_enabled(
                    can_request && choice.sendable,
                    theme::primary(&self.theme, "Enviar sticker"),
                )
                .clicked();
            ui.label(egui::RichText::new(&choice.sticker.name).strong());
            if !choice.sendable {
                ui.label("Envío no disponible en este chat.");
            }
            if let Some(error) = self.pictures.sticker_preview_error(&choice.sticker) {
                if ui.button("Reintentar miniatura").on_hover_text(error).clicked() {
                    self.pictures.retry_sticker_preview(&choice.sticker);
                    ui.ctx().request_repaint();
                }
            } else if let Some(note) = sticker_preview_note(choice) {
                ui.label(note);
            }
        });
        send
    }
}

fn sticker_preview_note(choice: &StickerChoice) -> Option<&'static str> {
    match choice.sticker.format_type {
        1 | 2 | 4 => None,
        3 => Some("Vista estática de Lottie."),
        _ => Some("Formato sin miniatura."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppSnapshot {
        let mut state = super::super::tests::signed_in("24");
        state.selected_channel_id = "10".into();
        state.selected_guild_id = "20".into();
        state.channel_access = ChannelAccess::private();
        state
    }

    #[test]
    fn opening_sends_only_a_contextual_read_and_stale_replies_leave_the_picker_alone() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = state();
        app.state = state.clone();
        app.drafts.insert(
            "10".into(),
            Draft {
                text: "borrador intacto".into(),
                revision: 9,
                ..Default::default()
            },
        );
        app.open_sticker_picker(&state);
        let request = commands.try_recv().unwrap();
        assert_eq!(
            (request.kind.as_str(), request.channel_id.as_str()),
            ("sticker-catalogue", "10")
        );
        let scope: Scope = serde_json::from_str(&request.extra).unwrap();
        let old = Scope {
            generation: scope.generation.wrapping_add(1),
            ..scope.clone()
        };
        app.receive_sticker_picker(
            serde_json::json!({"scope":old,"phase":"sent","message":"otro contexto"}),
        );
        assert!(app.sticker_picker.as_ref().unwrap().phase == Phase::Loading);
        let mut next = state;
        next.selected_channel_id = "11".into();
        app.state = next;
        app.sync_sticker_picker();
        assert!(app.sticker_picker.is_none());
        assert_eq!(commands.try_recv().unwrap().kind, "sticker-close");
        assert!(commands.try_recv().is_err());
        assert_eq!(
            (&*app.drafts["10"].text, app.drafts["10"].revision),
            ("borrador intacto", 9)
        );
    }

    #[test]
    fn search_and_recents_only_show_choices_allowed_in_this_opening() {
        let (mut app, _, _) = super::super::tests::harness();
        app.set_fixture_sticker_picker(&state());
        let picker = app.sticker_picker.as_mut().unwrap();
        picker.recents.insert(0, "999".into());
        picker.filter = Filter::Recent;
        assert_eq!(
            picker
                .choices()
                .iter()
                .map(|item| item.sticker.id.as_str())
                .collect::<Vec<_>>(),
            ["401", "403"]
        );
        picker.query = "HOla".into();
        assert_eq!(picker.choices().len(), 1);
        assert_eq!(picker.choices()[0].sticker.name, "Saludos");
        picker.query = "Fiesta".into();
        assert!(picker.choices().is_empty());
        picker.filter = Filter::All;
        assert_eq!(picker.choices()[0].sticker.name, "Celebración");
    }

    #[test]
    fn direct_chat_can_browse_without_nitro_and_official_cards_stay_out_of_recents() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let mut state = state();
        state.selected_guild_id.clear();
        state.upload_limit.premium_type = None;
        app.state = state.clone();
        app.open_sticker_picker(&state);
        assert_eq!(commands.try_recv().unwrap().kind, "sticker-catalogue");

        let picker = app.sticker_picker.as_mut().unwrap();
        picker.sources.official = notdiscord_core::stickers::official_choices(
            &serde_json::json!({"sticker_packs":[{"id":"20","name":"Pack de pruebas","stickers":[
                {"id":"401","name":"Despedida","type":1,"pack_id":"20","format_type":3}
            ]}]}),
            false,
        )
        .unwrap();
        picker.recents.push("401".into());
        picker.filter = Filter::Discord;
        picker.query = "pruebas".into();
        assert_eq!(picker.choices().len(), 1);
        let choice = picker.choices()[0];
        assert!(!choice.sendable);
        assert_eq!(sticker_preview_note(choice), Some("Vista estática de Lottie."));
        picker.filter = Filter::Recent;
        assert!(picker.choices().is_empty());
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn arrow_navigation_moves_the_selection_without_sending_a_sticker() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = state();
        app.set_fixture_sticker_picker(&state);
        let ctx = app.ctx.clone();
        for key in [
            None,
            None,
            Some(egui::Key::ArrowDown),
            Some(egui::Key::ArrowRight),
        ] {
            let events = key
                .into_iter()
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect();
            let _ = ctx.run(
                egui::RawInput {
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080., 720.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    super::super::input_ownership::begin(&app, ctx, &state);
                    app.draw_sticker_picker(ctx, &state);
                },
            );
        }
        assert_eq!(
            app.sticker_picker.as_ref().unwrap().selected.as_deref(),
            Some("402")
        );
        assert!(commands.try_recv().is_err());
    }
}

fn draw_choice(
    ui: &mut egui::Ui,
    theme: &Theme,
    pictures: &mut resources::Pictures,
    choice: &StickerChoice,
    id: egui::Id,
    width: f32,
    selected: bool,
    preview: Option<egui::TextureHandle>,
) -> egui::Response {
    let (_, rect) = ui.allocate_space(egui::vec2(width, ROW_HEIGHT));
    let response = ui.interact(rect, id, egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let mut description = format!("{} · {}", choice.sticker.name, choice.pack);
    if !choice.sendable {
        description.push_str(" · Envío no disponible");
    }
    if let Some(note) = sticker_preview_note(choice) {
        description.push_str(" · ");
        description.push_str(note);
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            selected,
            description.clone(),
        )
    });
    let fill = if selected {
        theme.selected
    } else if response.hovered() {
        theme.hover
    } else {
        theme.surface
    };
    ui.painter().rect(
        rect,
        8.,
        fill,
        egui::Stroke::new(
            1_f32,
            if selected || response.has_focus() {
                theme.accent
            } else {
                theme.line
            },
        ),
        egui::StrokeKind::Inside,
    );
    let image_bounds =
        egui::Rect::from_min_size(rect.min + egui::vec2(8., 8.), egui::Vec2::splat(40.));
    let mut label_left = 12.;
    if width >= 108. {
        label_left = 56.;
        ui.painter().rect_filled(image_bounds, 8., theme.header);
        if let Some(texture) = preview.or_else(|| pictures.sticker_preview(&choice.sticker)) {
            let size = texture.size_vec2();
            egui::Image::new(&texture).paint_at(
                ui,
                egui::Rect::from_center_size(image_bounds.center(), size * (40. / size.max_elem())),
            );
        } else {
            let mark = image_bounds.shrink(12.);
            ui.painter().rect_stroke(
                mark,
                4.,
                egui::Stroke::new(1_f32, theme.muted),
                egui::StrokeKind::Inside,
            );
            ui.painter().line_segment(
                [
                    mark.center_bottom() - egui::vec2(0., 1.),
                    mark.right_center() - egui::vec2(1., 0.),
                ],
                egui::Stroke::new(1_f32, theme.muted),
            );
        }
    }
    let name = egui::Rect::from_min_max(
        rect.min + egui::vec2(label_left, 8.),
        egui::pos2(rect.right() - 12., rect.top() + 28.),
    );
    let source = egui::Rect::from_min_max(name.left_bottom(), rect.max - egui::vec2(12., 8.));
    super::shell::fitted_text(ui, name, &choice.sticker.name, 15., theme.ink);
    super::shell::fitted_text(ui, source, &choice.pack, 12., theme.muted);
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(description)
}

#[cfg(any(test, feature = "offline-probes"))]
impl NotDiscordUi {
    pub fn set_fixture_sticker_picker(&mut self, state: &AppSnapshot) {
        let Some(user) = &state.current_user else {
            return;
        };
        let mut picker = Picker::new(Scope {
            owner: user.id.clone(),
            generation: state.notification_generation,
            channel: state.selected_channel_id.clone(),
            opening: "0123456789abcdef0123456789abcdef".into(),
        });
        picker.phase = Phase::Ready;
        picker.sources.guild = [
            ("Saludos", "hola saludo"),
            ("Aplauso", "bien genial"),
            ("Abrazo", "gracias"),
            ("Buen trabajo", "aplausos"),
            ("Nos vemos", "adiós"),
            ("Celebración", "fiesta"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (name, keywords))| StickerChoice {
            sticker: notdiscord_core::models::ChatSticker {
                id: (401 + index).to_string(),
                name: name.into(),
                format_type: 0, // Synthetic rows must never contact the CDN.
            },
            pack: "Este servidor".into(),
            keywords: keywords.into(),
            sendable: true,
        })
        .collect();
        picker.recents = vec!["401".into(), "403".into()];
        picker.selected = Some("401".into());
        let pixels = (0..64)
            .flat_map(|y| {
                (0..64).map(move |x| {
                    let d = (x as f32 - 31.5).hypot(y as f32 - 31.5);
                    if d > 28. {
                        Color32::TRANSPARENT
                    } else if d > 24. {
                        Color32::from_rgb(236, 130, 68)
                    } else if (20..25).contains(&x) && (24..31).contains(&y)
                        || (38..43).contains(&x) && (24..31).contains(&y)
                        || (25..39).contains(&x) && (38..42).contains(&y)
                    {
                        Color32::from_rgb(45, 25, 33)
                    } else {
                        Color32::from_rgb(255, 194, 99)
                    }
                })
            })
            .collect();
        picker.fixture_textures.insert(
            "401".into(),
            self.ctx.load_texture(
                "offline sticker",
                egui::ColorImage::new([64, 64], pixels),
                egui::TextureOptions::LINEAR,
            ),
        );
        self.sticker_picker = Some(picker);
    }

    pub fn set_fixture_sticker_previews(&mut self, previews: Vec<egui::TextureHandle>) {
        if let Some(picker) = &mut self.sticker_picker {
            picker.fixture_textures = picker
                .sources
                .guild
                .iter()
                .map(|choice| choice.sticker.id.clone())
                .zip(previews)
                .collect();
        }
    }
}
