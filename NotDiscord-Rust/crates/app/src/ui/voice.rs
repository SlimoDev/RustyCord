use super::*;
use super::shell::{Icon, paint_icon};
use eframe::egui::{self, Color32, RichText};
use serde_json::json;

const CALL_HANG_UP_FILL: Color32 = Color32::from_rgb(177, 46, 70);

fn is_full_screen_source(source: &str) -> bool {
    source.starts_with("screen:") || source.starts_with("screen-handle:")
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum MediaTarget { Audio, Input, Output, Video }

pub(super) struct MediaSettingsEditor {
    draft: Value,
    video: bool,
    reset_scroll: bool,
    focus_device: Option<&'static str>,
    return_to_settings: bool,
    pending: Option<String>,
}

impl MediaSettingsEditor {
    fn new(draft: Value, return_to_settings: bool) -> Self {
        Self {
            draft: if draft.is_object() { draft } else { json!({}) },
            video: false,
            reset_scroll: true,
            focus_device: None,
            return_to_settings,
            pending: None,
        }
    }
}

pub(super) fn participant_speaking(
    state: &AppSnapshot,
    participant: &CallParticipant,
    channel: &str,
    attempt: u64,
    incoming: bool,
) -> bool {
    let own = state.current_user.as_ref().is_some_and(|user| user.id == participant.user.id);
    // The host reports eligible local microphone activity while waiting for
    // an encrypted peer. Remote activity is meaningful on the encrypted call.
    let activity_allowed = if own {
        !state.self_mute && !state.self_deaf
    } else {
        state.voice_encryption_ready
    };
    !incoming
        && state.signed_in
        && state.voice_connected
        && !channel.is_empty()
        && state.call_channel_id == channel
        && attempt != 0
        && state.call_instance_id == attempt
        && participant.speaking
        && !participant.self_mute
        && !participant.self_deaf
        && !participant.server_mute
        && !participant.server_deaf
        && participant.is_self == own
        && activity_allowed
}
pub(super) fn self_speaking(state:&AppSnapshot)->bool {
    state.call_participants.iter().any(|participant|participant.is_self
        && participant_speaking(state,participant,&state.call_channel_id,state.call_instance_id,false))
}
fn speaking_stroke() -> egui::Stroke {
    egui::Stroke::new(3., presence_color("online"))
}
pub(super) fn speaking_ring(avatar:egui::Rect)->egui::Shape {
    egui::Shape::circle_stroke(avatar.center(), avatar.width() / 2. + 2., speaking_stroke())
}
pub(super) fn call_panel_visible(state:&AppSnapshot)->bool {
    if !(state.voice_connected||state.voice_connecting) || state.call_channel_id.is_empty() {return false;}
    if state.call_guild_id.is_empty() {
        state.selected_guild_id.is_empty() && state.selected_channel_id==state.call_channel_id
    } else { state.selected_guild_id==state.call_guild_id }
}
fn call_chat_scope(state:&AppSnapshot)->Option<egui::Id> {
    let channel_has_call_chat=if state.call_guild_id.is_empty() {
        state.selected_guild_id.is_empty() && matches!(state.selected_channel_kind.as_str(),"dm"|"group")
    } else {
        state.selected_channel_kind=="voice" && state.selected_guild_id==state.call_guild_id
    };
    (state.view=="chat" && channel_has_call_chat && state.selected_channel_id==state.call_channel_id
        && call_panel_visible(state)).then(||egui::Id::new(("call-chat",state.notification_generation,
            state.current_user.as_ref().map(|user|user.id.as_str()),&state.call_guild_id,&state.call_channel_id,state.call_instance_id)))
}
pub(super) fn call_chat_hidden(ctx:&egui::Context,state:&AppSnapshot,directory:&std::path::Path)->bool {
    call_chat_scope(state).is_some() && !super::call_preferences::shown(ctx,directory,
        state.current_user.as_ref().map(|user|user.id.as_str()).unwrap_or(""),!state.call_guild_id.is_empty())
}
fn media_selector_window<'a>(ctx:&egui::Context,title:&str,id:&str)->dialogs::DialogWindow<'a> {
    let width=(ctx.content_rect().width()-40.).clamp(1.,604.);
    // Both selectors use the same width and shrink to their actual contents.
    // Keep the viewport height limit and scrolling for small windows/large text.
    dialogs::centered_dialog(ctx,title,id,egui::vec2(620.,650.))
        .auto_sized().min_width(width).max_width(width).vscroll(true)
}
fn media_selector_footer(ui:&mut egui::Ui,label:&str,enabled:bool)->(bool,bool) {
    ui.separator();
    let mut confirm=false;let mut cancel=false;
    ui.horizontal_wrapped(|ui| {
        confirm=ui.add_enabled(enabled,egui::Button::new(label)).clicked();
        cancel=ui.button("Cancelar").clicked();
    });
    (confirm,cancel)
}
pub(super) fn incoming_action_pending(ctx: &egui::Context, channel: &str) -> bool {
    ctx.data(|data| data.get_temp::<(String, Instant)>(egui::Id::new("incoming-call-pending")))
        .is_some_and(|(pending, since)| pending == channel && since.elapsed() < Duration::from_secs(30))
}
impl NotDiscordUi {
    pub(super) fn dispatch_incoming_action(&mut self, call: &IncomingCall, action: &str) {
        self.ctx.data_mut(|data| {
            data.insert_temp(egui::Id::new("incoming-call-pending"), (call.channel_id.clone(), Instant::now()));
        });
        self.send(action, &call.channel_id, "", json!({"instanceId":call.instance_id}).to_string(), &call.channel_id);
    }
    pub(super) fn draw_call(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        self.draw_call_in_height(ui, state, (ui.available_height() * 0.52).max(112.));
    }
    pub(super) fn draw_call_in_height(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        max_height: f32,
    ) {
        crate::diagnostics::call_sources(ui.ctx(), state, true);
        let mic = ui
            .ctx()
            .data(|data| data.get_temp::<Value>(egui::Id::new("mic-test-state")))
            .unwrap_or(Value::Null);
        let testing = mic["active"] == true || mic["pending"] == true;
        let discord = self.prefs.discord_layout;
        let background = if discord { Color32::from_rgb(15,15,17) } else { call_background(self.theme.base) };
        let ink = call_ink(background);
        let budget = max_height.max(28.);
        let compact = budget < 230.;
        let single_header = compact || discord;
        egui::Frame::new().fill(background).corner_radius(12).inner_margin(egui::Margin::same(14)).show(ui,|ui| {
            ui.set_width(ui.available_width());
            let width=ui.available_width();
            // Preserve participant actions above the larger icon targets.
            // Narrow tiles need more lines, so reclaim space between rows.
            if width < 560. && budget <= 360. {
                ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.y.min(4.);
                ui.spacing_mut().button_padding.y = 3.;
            } else {
                ui.spacing_mut().button_padding.y = 5.;
            }
            let gap=ui.spacing().item_spacing.y;
            let controls = call_controls(ui, state, testing);
            let control_height = CallControlsLayout::new(width, controls.len(), 48.).height();
            let expanded=ui.ctx().data(|data|data.get_temp::<CallExpansion>(egui::Id::new("call-expanded-video")))
                .filter(|expanded|state.call_videos.iter().any(|video|expanded.matches(state,video))
                    && self.video_textures.contains_key(&expanded.id))
                .map(|expanded|expanded.id);
            let chat_scope=call_chat_scope(state);
            let title_height=(if compact {ui.fonts_mut(|fonts|fonts.row_height(&egui::FontId::proportional(14.)))}
                else {ui.text_style_height(&egui::TextStyle::Heading)}).max(if chat_scope.is_some(){26.}else{0.});
            let mut header_height=title_height+gap;
            if !single_header {header_height+=ui.text_style_height(&egui::TextStyle::Body)+gap;}
            if expanded.is_none() && state.call_guild_id.is_empty()&&!state.call_invite_candidates.is_empty() {
                header_height+=call_tile_button_height(ui,width,"Miembros de la conversación")+gap;
            }
            let testing_notice="Prueba local de micrófono · la llamada está ensordecida y no recibe tu audio de prueba.";
            let preparing_notice="Selección en espera de cifrado · vista previa local, no se envía hasta tener cifrado. Puedes cancelarla.";
            if testing {header_height+=call_tile_text_height(ui,width,testing_notice,&egui::TextStyle::Body)+gap;}
            let preparing=!state.voice_encryption_ready&&(state.camera_preparing||state.screen_preparing);
            if preparing {header_height+=call_tile_text_height(ui,width,preparing_notice,&egui::TextStyle::Body)+gap;}
            let tile_count=call_gallery_tile_count(state);
            let minimum_height=header_height+control_height+gap+if tile_count==0 {0.}else{12.};
            let inner_height=if tile_count==0 {minimum_height}else{(budget-28.).max(minimum_height)};
            let (panel_rect,_)=ui.allocate_exact_size(egui::vec2(width,inner_height),egui::Sense::hover());
            let footer_rect=egui::Rect::from_min_max(egui::pos2(panel_rect.left(),panel_rect.bottom()-control_height),panel_rect.max);
            let content_rect=egui::Rect::from_min_max(panel_rect.min,egui::pos2(panel_rect.right(),(footer_rect.top()-gap).max(panel_rect.top())));
            // The footer has its own allocated rectangle and never belongs to
            // a scroll area. Participant rows cannot move or paint over it.
            let mut content=ui.new_child(egui::UiBuilder::new().id_salt("call-content").max_rect(content_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)));
            content.set_clip_rect(content_rect.intersect(ui.clip_rect()));
            {
                let ui=&mut content;
                let duration=state.call_started_at.map(|start| {
                    let duration=chrono::Utc::now().signed_duration_since(start);
                    ui.ctx().request_repaint_after(Duration::from_secs(1));
                    format!(" · {:02}:{:02}",duration.num_minutes().max(0),duration.num_seconds().max(0)%60)
                }).unwrap_or_default();
                let title=if discord {
                    let status = if state.call_status_label.is_empty() { "Llamada" } else { &state.call_status_label };
                    theme::author_text(format!("{status}{duration}"), 14.).color(ink)
                } else {RichText::new(format!("Llamada · {}{}",state.call_channel_name,if compact {duration.as_str()}else{""})).color(ink)};
                let title=if single_header {title.size(14.).strong()}else{title.heading()};
                ui.horizontal(|ui| {
                    let label_width=(ui.available_width()-if chat_scope.is_some(){26.+ui.spacing().item_spacing.x}else{0.}).max(1.);
                    ui.add_sized([label_width,title_height],egui::Label::new(title).truncate()).on_hover_text(format!("{}{duration}",state.call_status_label));
                    if chat_scope.is_some() {
                        let hidden=call_chat_hidden(ui.ctx(),state,&self.data_dir);
                        let label=if hidden {"Mostrar chat"}else{"Ocultar chat"};
                        let toggle=super::shell::icon_button(ui,super::shell::Icon::Chat,26.,false,hidden).on_hover_text(label);
                        toggle.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,true,label));
                        if toggle.clicked() {
                            let account=state.current_user.as_ref().map(|user|user.id.as_str()).unwrap_or("");
                            match super::call_preferences::set_shown(ui.ctx(),&self.data_dir,account,!state.call_guild_id.is_empty(),hidden) {
                                Ok(()) => if !hidden {super::chat::suspend_interactions(ui.ctx());},
                                Err(error) => self.error=error,
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                });
                if !single_header {ui.add(egui::Label::new(RichText::new(format!("{}{duration}",state.call_status_label)).color(ink)).truncate());}
                if expanded.is_none() { self.draw_call_invite_menu(ui, state); }
                if testing {ui.add(egui::Label::new(RichText::new(testing_notice).color(ink)).wrap());}
                if preparing {ui.add(egui::Label::new(RichText::new(preparing_notice).color(ink)).wrap());}
                let body_height=ui.available_height().max(0.);
                let columns=call_gallery_columns(width,ui.spacing().item_spacing.x,tile_count,false);
                let rows=tile_count.div_ceil(columns);
                let account=state.current_user.as_ref().map(|user|user.id.as_str()).unwrap_or("");
                let gallery_salt=("call-gallery",account,state.call_channel_id.as_str(),state.call_instance_id);
                let layout_scope=egui::Id::new((gallery_salt,columns,rows,expanded));
                let reset_scroll=ui.ctx().data_mut(|data| {
                    let key=egui::Id::new("call-gallery-layout-scope");
                    let previous=data.get_temp::<egui::Id>(key);
                    data.insert_temp(key,layout_scope);
                    previous!=Some(layout_scope)
                });
                if reset_scroll {
                    // Clear targets and momentum too: a previous call or row
                    // count must not animate this gallery back to an old offset.
                    let id=ui.make_persistent_id(egui::Id::new(gallery_salt));
                    egui::scroll_area::State::default().store(ui.ctx(),id);
                }
                let gallery=theme::vertical_scroll(ui).id_salt(gallery_salt).auto_shrink([false,true]).stick_to_bottom(false)
                    .min_scrolled_height(0.).max_height(body_height).show(ui,|ui| {
                    if !self.draw_expanded_call_video(ui,state,ink,body_height) {
                        let row_height=(body_height-if state.screen_paused {ui.text_style_height(&egui::TextStyle::Body)+ui.spacing().item_spacing.y}else{0.}).max(4.);
                        self.draw_participant_tiles_in_height(ui,state,ink,240.,compact,Some(row_height));
                    }
                    if state.screen_paused {ui.colored_label(ink,"Pantalla en pausa por conexión cifrada");}
                });
                #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new("call-gallery-layout"),
                    (columns,tile_count,gallery.content_size.y>gallery.inner_rect.height()+0.5,gallery.inner_rect,gallery.content_size,gallery.state.offset)));
                #[cfg(not(test))] let _=(columns,gallery);
            }
            let mut footer=ui.new_child(egui::UiBuilder::new().id_salt("call-footer").max_rect(footer_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)));
            footer.set_clip_rect(footer_rect.intersect(ui.clip_rect()));
            self.draw_call_controls(&mut footer, state, &controls, 48.);
            #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new("call-panel-overflow-layout"),
                (panel_rect,panel_rect.size(),egui::Vec2::ZERO)));
        });
        ui.add_space(8.);
    }
    fn draw_expanded_call_video(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, ink: Color32, height: f32) -> bool {
        let key = egui::Id::new("call-expanded-video");
        let Some(mut expanded) = ui.ctx().data(|data|data.get_temp::<CallExpansion>(key)) else { return false; };
        let Some(video) = state.call_videos.iter().find(|video| expanded.matches(state, video)) else {
            ui.ctx().data_mut(|data|data.remove::<CallExpansion>(key));
            return false;
        };
        let Some(texture) = self.video_texture(video.id,ui.ctx()) else {
            ui.ctx().data_mut(|data|data.remove::<CallExpansion>(key));
            return false;
        };
        let mut leave = false;
        let mut fit = false;
        let toolbar_popup_was_open=egui::Popup::is_any_open(ui.ctx());
        let toolbar_top=ui.cursor().top();
        let toolbar_width=ui.available_width();
        // Keep these related controls in one row. At small widths/text zoom
        // the bar scrolls horizontally; the source name yields space first.
        egui::ScrollArea::horizontal()
            .id_salt(("expanded-call-toolbar",&state.call_channel_id,state.call_instance_id))
            .auto_shrink([false,true]).show(ui,|ui| {
                ui.horizontal(|ui| {
                    let left=ui.cursor().left();
                    self.draw_call_invite_icon(ui,state);
                    leave = ui.button("Volver a participantes").on_hover_text("Volver a la galería de participantes").clicked();
                    fit = ui.button("Ajustar").on_hover_text("Restablecer ampliación y desplazamiento").clicked();
                    let name_width=(toolbar_width-(ui.cursor().left()-left)).max(0.);
                    if name_width>=24. {
                        ui.add_sized([name_width,call_button_height(ui)],egui::Label::new(RichText::new(format!("{} · {}",video.label,if video.kind=="screen" {"Pantalla"} else {"Cámara"})).color(ink)).truncate())
                            .on_hover_text(&video.label);
                    }
                });
            });
        let toolbar_height=(ui.cursor().top()-toolbar_top).max(0.);
        if leave || ui.is_enabled() && !toolbar_popup_was_open && !egui::Popup::is_any_open(ui.ctx()) && ui.input(|input|input.key_pressed(egui::Key::Escape)) {
            ui.ctx().data_mut(|data|data.remove::<CallExpansion>(key));
            self.send("video-quality",video.id.to_string(),"false","","");
            return false;
        }
        let extent = egui::vec2(ui.available_width().max(1.), (height-toolbar_height).max(1.));
        let (canvas,response) = ui.allocate_exact_size(extent,egui::Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(canvas.intersect(ui.clip_rect()));
        painter.rect_filled(canvas,4.,call_background(self.theme.base));
        let natural = texture.size_vec2();
        let mut viewer = Viewer { url:String::new(),local_path:None,zoom:expanded.zoom,pan:expanded.pan };
        if fit {viewer.zoom=1.;viewer.pan=egui::Vec2::ZERO;}
        let popup_was_open=egui::Popup::is_any_open(ui.ctx());
        if response.hovered() && !popup_was_open {
            let scroll = ui.input_mut(|input| {
                let scroll = input.raw_scroll_delta.y;
                // The gallery's outer scroll must not also consume a zoom gesture.
                input.raw_scroll_delta=egui::Vec2::ZERO;
                input.smooth_scroll_delta=egui::Vec2::ZERO;
                scroll
            });
            if scroll!=0. {
                let anchor=ui.input(|input|input.pointer.hover_pos()).unwrap_or(canvas.center())-canvas.center();
                let requested=viewer.zoom*(scroll*0.002).exp();
                dialogs::zoom_viewer(&mut viewer,natural,canvas.size(),requested,anchor);
            }
        }
        if response.dragged_by(egui::PointerButton::Primary) && !popup_was_open {viewer.pan+=ui.input(|input|input.pointer.delta());}
        dialogs::clamp_viewer_pan(&mut viewer,natural,canvas.size());
        let scale=dialogs::viewer_fit(natural,canvas.size())*viewer.zoom;
        painter.image(texture.id(),egui::Rect::from_center_size(canvas.center()+viewer.pan,natural*scale),
            egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),Color32::WHITE);
        if state.call_participants.iter().any(|participant| participant.user.id == video.user_id
            && participant_speaking(state, participant, &state.call_channel_id, state.call_instance_id, false))
        {
            painter.rect_stroke(canvas, 4, speaking_stroke(), egui::StrokeKind::Inside);
        }
        painter.text(canvas.left_bottom()+egui::vec2(8.,-8.),egui::Align2::LEFT_BOTTOM,
            format!("{:.0} % · rueda para ampliar · arrastra para desplazar",scale*100.),egui::FontId::proportional(12.),ink);
        if video.kind=="screen" {
            let popup_id=egui::Id::new(("call-expanded-context",&state.call_channel_id,state.call_instance_id,&video.user_id,video.id));
            if response.secondary_clicked() {super::menus::requested(ui.ctx(),popup_id);}
            egui::Popup::context_menu(&response).id(popup_id).show(|ui| {
                if let Some(participant)=state.call_participants.iter().find(|participant|participant.user.id==video.user_id) {
                    self.draw_call_participant_menu(ui,participant,state,&state.call_channel_id,state.call_instance_id,false);
                } else if !video.local && !video.preview && video.view_requested {
                    self.draw_stream_volume_control(ui,state);
                }
            });
        }
        let collapse = response.clicked_by(egui::PointerButton::Primary) && !popup_was_open && !egui::Popup::is_any_open(ui.ctx());
        response.on_hover_cursor(if viewer.zoom>1. {egui::CursorIcon::Grab}else{egui::CursorIcon::ZoomIn});
        expanded.zoom=viewer.zoom; expanded.pan=viewer.pan;
        #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new("call-expanded-canvas"),canvas));
        if collapse {
            ui.ctx().data_mut(|data|data.remove::<CallExpansion>(key));
            self.send("video-quality",video.id.to_string(),"false","","");
            ui.ctx().request_repaint();
        } else { ui.ctx().data_mut(|data|data.insert_temp(key,expanded)); }
        true
    }
    pub(super) fn draw_call_controls(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        controls: &[CallControl],
        max_size: f32,
    ) {
        let width = ui.available_width().max(1.);
        let layout = CallControlsLayout::new(width, controls.len(), max_size);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, layout.height()), egui::Sense::hover());
        let scope = ui.make_persistent_id(("call-controls", state.notification_generation,
            &state.call_guild_id, &state.call_channel_id, state.call_instance_id));
        for (row, controls) in controls.chunks(layout.columns).enumerate() {
            let wide = self.prefs.discord_layout && controls.len() == 6
                && matches!(controls[5].icon, Icon::HangUp)
                && rect.width() >= layout.span(controls.len()) + 48.;
            let span = layout.span(controls.len()) + if wide { 36. } else { 0. };
            let left = rect.center().x - span / 2.;
            let top = rect.top() + row as f32 * (layout.size + CallControlsLayout::GAP);
            for (index, control) in controls.iter().enumerate() {
                let x = left + index as f32 * (layout.size + CallControlsLayout::GAP);
                let target = if wide && matches!(control.icon, Icon::HangUp) {
                    egui::Rect::from_min_size(egui::pos2(x+8.,top),egui::vec2(layout.size+28.,layout.size))
                } else {egui::Rect::from_min_size(egui::pos2(x, top), egui::Vec2::splat(layout.size))};
                if control.icon_button(ui, target, scope.with(control.action), &self.theme, self.prefs.discord_layout).clicked() {
                    if matches!(control.icon, Icon::Soundboard) {
                        self.open_soundboard(state);
                    } else {
                        self.simple(control.action);
                    }
                }
            }
        }
    }
    pub(super) fn open_media(&mut self, target: MediaTarget) {
        let return_to_settings = matches!(self.dialog, Some(Dialog::Settings));
        let mut editor = MediaSettingsEditor::new(self.media_settings.clone(), return_to_settings);
        editor.video = target == MediaTarget::Video;
        editor.focus_device = match target {
            MediaTarget::Input => Some("InputId"),
            MediaTarget::Output => Some("OutputId"),
            _ => None,
        };
        self.media_editor = Some(editor);
        self.dialog_error.clear();
        self.dialog = Some(Dialog::Media);
        self.simple("media-settings");
    }

    pub(super) fn close_media_settings(&mut self) {
        let return_to_settings = self.media_editor.take().is_some_and(|editor| editor.return_to_settings);
        self.dialog = return_to_settings.then_some(Dialog::Settings);
        self.dialog_error.clear();
        self.stop_selection_preview();
        self.check_mic_test_dialog_closed();
        self.ctx.data_mut(|data| {
            data.remove::<String>(egui::Id::new("settings-screen-source"));
            data.remove::<PttCapture>(egui::Id::new("ptt-key-capture"));
        });
    }

    pub(super) fn media_settings_result(&mut self, data: &Value) {
        let Some(editor) = self.media_editor.as_mut() else { return; };
        if !matches!(self.dialog, Some(Dialog::Media)) || editor.pending.is_none()
            || editor.pending.as_deref() != data["request"].as_str() {
            return;
        }
        editor.pending = None;
        if data["ok"] == true {
            self.close_media_settings();
        } else {
            self.dialog_error = data["error"].as_str().unwrap_or("No se pudieron guardar los ajustes de audio.").into();
        }
    }

    pub(super) fn media_settings_session_changed(&mut self) {
        if let Some(editor) = &mut self.media_editor && editor.pending.take().is_some() {
            self.dialog_error = "Cambió la sesión antes de confirmar los ajustes de audio.".into();
        }
    }

    pub(super) fn draw_media_settings(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("mic-test-dialog-visible"), true));
        let mic = ctx
            .data(|data| data.get_temp::<Value>(egui::Id::new("mic-test-state")))
            .unwrap_or(Value::Null);
        let loading = ctx.data(|data| data.get_temp::<bool>(egui::Id::new("devices-loading"))).unwrap_or(false);
        let mut editor = self.media_editor.take().unwrap_or_else(|| MediaSettingsEditor::new(self.media_settings.clone(), false));
        let saving = editor.pending.is_some();
        let mic_test = mic["active"] == true || mic["pending"] == true;
        let mut open = true;
        let mut close = false;
        dialogs::centered_dialog(ctx, "Voz y vídeo", "media-settings", egui::vec2(680., 650.))
            .open(&mut open).resizable(false).vscroll(false).show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (video, label) in [(false, "Audio"), (true, "Cámara y pantalla")] {
                    if theme::tab(ui, &self.theme, label, editor.video == video).clicked() && editor.video != video {
                        editor.video = video;
                        editor.reset_scroll = true;
                        if video { ctx.data_mut(|data| data.remove::<PttCapture>(egui::Id::new("ptt-key-capture"))); }
                    }
                }
            });
            let height = dialogs::dialog_action_height(ui);
            let (mut content, mut footer) = dialogs::dialog_content_and_footer(ui, height);
            let body_height = content.available_height().max(1.);
            let scroll = theme::vertical_scroll(&mut content).id_salt(("media-settings-body", editor.video))
                .max_height(body_height).min_scrolled_height(0.).auto_shrink([false, false]);
            let scroll = if std::mem::take(&mut editor.reset_scroll) { scroll.vertical_scroll_offset(0.) } else { scroll };
            scroll.show(&mut content, |ui| {
                if !self.dialog_error.is_empty() { ui.colored_label(ui.visuals().error_fg_color, &self.dialog_error); }
                ui.horizontal_wrapped(|ui| {
                    if ui.add_enabled(!loading && !saving, egui::Button::new("Actualizar dispositivos y fuentes")).clicked() {
                        self.simple("list-devices");
                    }
                    if loading { ui.spinner(); ui.label("Cargando dispositivos…"); }
                });
                ui.separator();
                ui.add_enabled_ui(!saving, |ui| {
                    if editor.video {
                        self.draw_media_video_settings(ui, state, &mut editor.draft, loading);
                    } else {
                        self.draw_media_audio_settings(ui, &mut editor.draft, &mic, loading, editor.focus_device.take());
                    }
                });
            });
            dialogs::dialog_action_row(&mut footer, |ui| {
                let cancel = ui.button(if saving { "Cerrar" } else { "Cancelar" });
                let save = ui.add_enabled(!saving && !loading && !mic_test,
                    theme::primary(&self.theme, if saving { "Guardando…" } else { "Guardar cambios" }));
                let save = if mic_test { save.on_disabled_hover_text("Detén la prueba del micrófono para guardar.") } else { save };
                #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("media-settings-buttons"), [cancel.rect, save.rect]));
                close = cancel.clicked();
                if save.clicked() {
                    self.dialog_error.clear();
                    ctx.data_mut(|data| data.remove::<PttCapture>(egui::Id::new("ptt-key-capture")));
                    let request = uuid::Uuid::new_v4().simple().to_string();
                    let mut action = UiAction::id("save-media-settings", &request);
                    action.text = editor.draft.to_string();
                    if self.command.send(action).is_ok() {
                        editor.pending = Some(request);
                    } else {
                        self.dialog_error = "El servicio de la aplicación se cerró.".into();
                    }
                }
            });
        });
        self.media_editor = Some(editor);
        if !open || close { self.close_media_settings(); }
    }

    fn draw_media_audio_settings(&mut self, ui: &mut egui::Ui, settings: &mut Value, mic: &Value, loading: bool, focus_device: Option<&str>) {
        let active = mic["active"] == true;
        let pending = mic["pending"] == true;
        ui.strong("Dispositivos de audio");
        for (key, label, inventory) in [("InputId", "Micrófono", "input"), ("OutputId", "Altavoces y auriculares", "output")] {
            ui.label(label);
            let current = s(settings, key);
            let mut chosen = current.to_owned();
            let list = self.devices[inventory].as_array().map(Vec::as_slice).unwrap_or_default();
            let default = "Windows predeterminado";
            let name = list.iter().find(|device| s(device, "id") == current).map(|device| s(device, "name"))
                .unwrap_or(if current.is_empty() || current == "default" { default } else { "Dispositivo guardado" });
            let device = egui::ComboBox::from_id_salt(("media-device", key)).selected_text(name).truncate()
                .width(ui.available_width().min(500.)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut chosen, "default".into(), default);
                    for device in list {
                        let id = s(device, "id");
                        let option = ui.selectable_value(&mut chosen, id.into(), s(device, "name"));
                        #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("media-device-option", key, id)), option.rect));
                        #[cfg(not(test))] let _ = option;
                    }
                }).response;
            #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("media-device-rect", key)), device.rect));
            if focus_device == Some(key) {
                ui.scroll_to_rect_animation(device.rect, Some(egui::Align::Min), egui::style::ScrollAnimation::none());
                device.request_focus();
                #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("media-device-focus"), key.to_owned()));
            }
            if chosen != current { settings[key] = Value::String(chosen); }
            self.draw_inventory_status(ui, inventory, loading);
        }
            ui.separator();
            ui.strong("Volumen");
            ui.spacing_mut().slider_width = (ui.available_width() - 90.).clamp(24., 320.);
            for (key,label,max) in [("InputVolume","Volumen del micrófono",200),("OutputVolume","Volumen de salida",400)] {
                let label = ui.label(label);
                let mut volume=field(settings,key).and_then(Value::as_i64).unwrap_or(100) as i32;
                let slider = ui.add(egui::Slider::new(&mut volume,0..=max).suffix(" %")).labelled_by(label.id);
                #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("media-slider-rect", key)), slider.rect));
                if slider.changed() {settings[key]=Value::from(volume);}
            }
            ui.separator();ui.strong("Sensibilidad de entrada · manual");
            let mut threshold=field(settings,"InputSensitivityDb").and_then(Value::as_i64).unwrap_or(-40).clamp(-100,0) as i32;
            let label = ui.label("Umbral mínimo");
            let response = ui.add(egui::Slider::new(&mut threshold,-100..=0).suffix(" dB")).labelled_by(label.id);
            if response.changed() {settings["InputSensitivityDb"]=Value::from(threshold);}
            let db=mic["db"].as_f64().filter(|value|value.is_finite()).unwrap_or(-100.).clamp(-100.,0.) as f32;
            let meter=ui.add(egui::ProgressBar::new((db+100.)/100.).fill(Color32::from_rgb(35,165,90)).text(format!("Entrada: {db:.0} dB · umbral: {threshold} dB")));
            ui.painter().rect_stroke(meter.rect, meter.rect.height()/2., egui::Stroke::new(1.0_f32,ui.visuals().window_stroke.color), egui::StrokeKind::Inside);
            let threshold_x=meter.rect.left()+meter.rect.width()*(threshold as f32+100.)/100.;
            ui.painter().line_segment([egui::pos2(threshold_x,meter.rect.top()),egui::pos2(threshold_x,meter.rect.bottom())],egui::Stroke::new(2.0_f32,Color32::from_rgb(250,190,70)));
            ui.small("Más cerca de 0 dB exige más volumen. El medidor usa la señal real; en reposo pulsa Probar para abrir el micrófono.");
            ui.separator();ui.strong("Prueba local de micrófono");
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!active&&!pending&&!loading,egui::Button::new("Probar micrófono (30 s máximo)")).clicked() {self.send("test-mic","settings-draft",settings.to_string(),"","");}
                if ui.add_enabled(active||pending,egui::Button::new("Detener prueba")).clicked() {self.simple("stop-mic-test");}
            });
            if active||pending {ui.colored_label(self.theme.accent,if pending {"Preparando prueba local…"} else {"Escucha tu micrófono en el dispositivo de salida seleccionado"});}
            if let Some(error) = mic["error"].as_str().filter(|error| !error.is_empty()) {
                ui.colored_label(Color32::from_rgb(242,63,67), error);
            }
            ui.small("La prueba es local. En llamada se fuerza silencio y ensordecimiento temporal; se detiene la pantalla para no reenviar el loopback. Al detener o cerrar se restaura tu estado anterior.");
            ui.separator();ui.strong("Procesamiento de audio");
            for (key,label) in [
                ("NoiseSuppression","Supresión de ruido estándar"),
                ("EchoCancellation","Cancelación de eco"),
                ("AutomaticGainControl","Ajustar automáticamente la ganancia del micrófono"),
            ] {
                let mut value=field(settings,key).and_then(Value::as_bool).unwrap_or(true);if ui.checkbox(&mut value,label).changed() {settings[key]=Value::Bool(value);}
            }
            ui.separator();ui.strong("Activación de voz");
            let mut push_to_talk=field(settings,"PushToTalk").and_then(Value::as_bool).unwrap_or(false);
            if ui.checkbox(&mut push_to_talk,"Pulsar para hablar").changed() {settings["PushToTalk"]=Value::Bool(push_to_talk);}
            ui.small(if push_to_talk {"Pulsar para hablar: la tecla controla la transmisión; el medidor sigue mostrando la señal captada."} else {"Detección manual: el umbral configurado decide cuándo se activa la voz. El ajuste automático de umbral está desactivado."});
            let mut key=field(settings,"PttVirtualKey").and_then(Value::as_i64).unwrap_or(163);
            draw_ptt_binding(ui, &mut key);
            settings["PttVirtualKey"]=Value::from(key);
    }

    fn draw_media_video_settings(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, settings: &mut Value, loading: bool) {
            ui.label("La vista previa local sólo abre el dispositivo que elijas y no transmite. La cámara y pantalla salientes esperan la conexión cifrada.");
            ui.strong("Cámara");
            let cameras = self.devices["cameras"].as_array().cloned().unwrap_or_default();
            let current = s(settings,"CameraId").to_owned();
            let mut camera = current.clone();
            egui::ComboBox::from_id_salt("settings-camera").selected_text(cameras.iter().find(|device|s(device,"id")==camera).map(|device|s(device,"name")).unwrap_or("Seleccionar cámara")).truncate().width(ui.available_width().min(500.)).show_ui(ui,|ui| {
                ui.selectable_value(&mut camera, String::new(), "Ninguna cámara seleccionada");
                for device in &cameras { ui.selectable_value(&mut camera,s(device,"id").into(),s(device,"name")); }
            });
            if camera != current {
                settings["CameraId"] = json!(camera);
                if camera.is_empty() { self.stop_selection_preview(); } else { self.select_media_preview("camera", &camera); }
            }
            self.draw_inventory_status(ui, "cameras", loading);
            ui.separator();ui.strong("Pantalla o ventana");
            let sources = self.devices["sources"].as_array().cloned().unwrap_or_default();
            let mut source = ui.ctx().data(|data| data.get_temp::<String>(egui::Id::new("settings-screen-source"))).unwrap_or_default();
            let previous = source.clone();
            egui::ComboBox::from_id_salt("settings-screen").selected_text(sources.iter().find(|device|s(device,"id")==source).map(|device|s(device,"name")).unwrap_or("Seleccionar pantalla o ventana")).truncate().width(ui.available_width().min(500.)).show_ui(ui,|ui| {
                ui.selectable_value(&mut source, String::new(), "Ninguna pantalla seleccionada");
                for device in &sources { ui.selectable_value(&mut source,s(device,"id").into(),format!("{} {}",if s(device,"type")=="screen" {"Pantalla ·"}else{"Ventana ·"},s(device,"name"))); }
            });
            if source != previous {
                ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("settings-screen-source"), source.clone()));
                if source.is_empty() { self.stop_selection_preview(); } else { self.select_media_preview("screen", &source); }
            }
            self.draw_inventory_status(ui, "sources", loading);
            ui.separator();ui.strong("Vista previa local");
            if let Some((kind, source)) = ui.ctx().data(|data|data.get_temp::<(String,String)>(egui::Id::new("selected-media-preview"))) {
                let list = if kind=="camera" {&cameras} else {&sources};
                if list.iter().any(|item|s(item,"id")==source) { self.draw_selection_preview(ui,state,&kind,&source,200.,None); }
                else if !loading { self.stop_selection_preview(); ui.label("La fuente seleccionada dejó de estar disponible."); }
            } else { ui.label("Selecciona una cámara, pantalla o ventana para ver su vista previa."); }
            if ui.add_enabled(state.voice_connected,egui::Button::new("Seleccionar cámara para la llamada")).clicked() {self.simple("toggle-camera");}
    }
    fn draw_inventory_status(&self, ui: &mut egui::Ui, part: &str, loading: bool) {
        match s(&self.devices["states"][part], "state") {
            "permission_denied" => { ui.colored_label(Color32::from_rgb(242,63,67),"Windows o el dispositivo no concedieron permiso. Revisa los permisos de privacidad y vuelve a actualizar."); }
            "error" => { ui.colored_label(Color32::from_rgb(242,63,67),format!("No se pudo enumerar: {}",s(&self.devices["states"][part],"error"))); }
            "empty" => { ui.label(if part=="cameras" {"No se encontraron cámaras."}else if part=="sources" {"No se encontraron pantallas ni ventanas disponibles."}else {"No se encontraron dispositivos de audio."}); }
            "ready" => (),
            _ if !loading => { ui.label("Inventario pendiente. Pulsa Actualizar dispositivos y fuentes."); }
            _ => (),
        }
    }
    pub(super) fn check_mic_test_dialog_closed(&mut self) {
        let visible = self
            .ctx
            .data(|data| data.get_temp::<bool>(egui::Id::new("mic-test-dialog-visible")))
            .unwrap_or(false);
        if visible && !matches!(self.dialog, Some(Dialog::Media)) {
            self.simple("stop-mic-test");
            self.ctx
                .data_mut(|data| data.insert_temp(egui::Id::new("mic-test-dialog-visible"), false));
        }
    }
    pub(super) fn select_media_preview(&mut self, kind: &str, source: &str) {
        if source.is_empty() {
            return;
        }
        let choice = (kind.to_owned(), source.to_owned());
        let old = self.ctx.data(|data| {
            data.get_temp::<(String, String)>(egui::Id::new("selected-media-preview"))
        });
        if old.as_ref() == Some(&choice) {
            return;
        }
        self.stop_selection_preview();
        self.ctx
            .data_mut(|data| data.insert_temp(egui::Id::new("selected-media-preview"), choice));
        self.send(
            if kind == "screen" {
                "start-screen-preview"
            } else {
                "start-camera-preview"
            },
            source,
            "",
            "",
            "",
        );
    }
    pub(super) fn stop_selection_preview(&mut self) {
        let had = self.ctx.data_mut(|data| {
            data.remove::<(String, u64, String, String)>(egui::Id::new("suspended-media-preview"));
            let key = egui::Id::new("selected-media-preview");
            let had = data.get_temp::<(String, String)>(key).is_some();
            data.remove::<(String, String)>(key);
            had
        });
        if had {
            self.simple("stop-media-preview");
        }
    }
    pub(super) fn set_selection_preview_suspended(&mut self, suspended: bool) {
        let key = egui::Id::new("suspended-media-preview");
        let selection = self.ctx.data(|data| data.get_temp::<(String, String)>(
            egui::Id::new("selected-media-preview")));
        let account = self.state.current_user.as_ref().map(|user|user.id.as_str()).unwrap_or("");
        if suspended {
            if let Some((kind, source)) = selection {
                let newly_suspended = self.ctx.data_mut(|data| {
                    if data.get_temp::<(String, u64, String, String)>(key).is_some() { return false; }
                    data.insert_temp(key, (account.to_owned(), self.state.notification_generation, kind, source));
                    true
                });
                if newly_suspended { self.simple("stop-media-preview"); }
            }
        } else {
            let pending = self.ctx.data_mut(|data|data.remove_temp::<(String, u64, String, String)>(key));
            if let Some((owner, generation, kind, source)) = pending
                && self.state.signed_in && owner == account
                && generation == self.state.notification_generation
                && selection.as_ref().is_some_and(|choice| choice.0 == kind && choice.1 == source)
                && matches!(self.dialog, Some(Dialog::CamerasPreview | Dialog::Media))
            {
                // Resume only the already selected local preview. Publication
                // remains owned by the call and is never toggled here.
                self.send(if kind == "screen" {"start-screen-preview"} else {"start-camera-preview"},
                    source, "", "", "");
            }
        }
    }
    pub(super) fn check_selection_preview_closed(&mut self) {
        if !matches!(
            self.dialog,
            Some(Dialog::CamerasPreview | Dialog::Media)
        ) {
            self.stop_selection_preview();
        }
    }
    pub(super) fn sync_call_source_picker(&mut self) {
        let current = self.state.call_source_picker.as_ref().map(|picker| &picker.scope).filter(|scope| {
            self.state.signed_in && self.state.voice_connected
                && self.state.current_user.as_ref().is_some_and(|user| user.id == scope.account)
                && self.state.notification_generation == scope.generation
                && self.state.call_channel_id == scope.channel && self.state.call_instance_id == scope.attempt
        }).cloned();
        if current == self.call_picker_seen {
            if self.call_picker_choice.is_some()
                && !matches!(self.dialog, Some(Dialog::Sources | Dialog::Cameras))
                && let Some(scope) = current.as_ref()
            {
                self.cancel_call_picker(scope);
            }
            return;
        }
        self.call_picker_seen = current.clone();
        self.call_picker_preview_paused = false;
        self.call_picker_choice = None;
        match current.map(|scope| scope.kind) {
            Some(kind) => {
                self.stop_selection_preview();
                self.call_picker_choice = Some(String::new());
                self.dialog = Some(match kind {
                    CallSourceKind::Camera => Dialog::Cameras,
                    CallSourceKind::Screen => {
                        self.share_height = 720;
                        self.share_fps = 30;
                        self.share_audio = false;
                        self.share_loopback = false;
                        Dialog::Sources
                    }
                });
            }
            None if matches!(self.dialog, Some(Dialog::Sources | Dialog::Cameras)) => self.dialog = None,
            None => {}
        }
    }
    fn send_call_picker_action(&mut self, kind: &str, scope: &CallSourceScope, source: &str, options: String) {
        self.send(kind, source, options, serde_json::to_string(scope).unwrap(), &scope.channel);
    }
    fn cancel_call_picker(&mut self, scope: &CallSourceScope) {
        self.send_call_picker_action("call-source-cancel", scope, "", String::new());
        self.call_picker_choice = None;
    }
    pub(super) fn set_call_picker_preview_suspended(&mut self, suspended: bool) {
        if self.call_picker_preview_paused == suspended { return; }
        self.call_picker_preview_paused = suspended;
        if let (Some(scope), Some(choice)) = (self.call_picker_seen.clone(), self.call_picker_choice.clone())
            && !choice.is_empty()
        {
            self.send_call_picker_action(
                if suspended { "call-source-preview-stop" } else { "call-source-preview" },
                &scope, &choice, String::new(),
            );
        }
    }
    pub(super) fn draw_selection_preview(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        kind: &str,
        source: &str,
        max_height: f32,
        picker: Option<&CallSourcePicker>,
    ) -> egui::Rect {
        let video = state
            .call_videos
            .iter()
            .filter(|video| video.preview && video.kind == kind && video.source_id == source
                && picker.is_none_or(|picker| picker.preview_token.is_some() && picker.preview_token == video.preview_token))
            .max_by_key(|video| video.id);
        let width = ui.available_width().max(1.);
        let size = egui::vec2(width, (width * 9. / 16.).min(max_height).max(32.));
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(rect, 6, self.theme.input);
        if let Some(texture) = video.and_then(|video| self.video_texture(video.id, ui.ctx())) {
            let natural = texture.size_vec2();
            let scale = (size.x / natural.x).min(size.y / natural.y);
            painter.image(texture.id(), egui::Rect::from_center_size(rect.center(), natural * scale),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)), Color32::WHITE);
        } else {
            let selected = picker.is_some() && !source.is_empty() || self
                .ctx
                .data(|data| {
                    data.get_temp::<(String, String)>(egui::Id::new("selected-media-preview"))
                })
                .is_some_and(|selection| selection.0 == kind && selection.1 == source);
            let text = video
                .filter(|video| video.status == "error")
                .map(|video| {
                    if video.error.is_empty() {
                        "No se pudo preparar esta vista previa"
                    } else {
                        video.error.as_str()
                    }
                })
                .unwrap_or(if selected {
                    "Preparando vista previa…"
                } else {
                    "Selecciona una fuente para ver su vista previa"
                });
            let galley = ui.painter().layout(
                text.into(),
                egui::FontId::proportional(13.),
                self.theme.ink,
                (width - 20.).max(1.),
            );
            painter.with_clip_rect(rect.shrink(8.)).galley(
                rect.center() - galley.size() / 2.,
                galley,
                self.theme.ink,
            );
        }
        ui.small("Vista previa de la selección. Todavía no se está transmitiendo.");
        if video.is_some_and(|video| video.status == "error")
            && ui.button("Reintentar vista previa").clicked()
        {
            self.preview_picker_choice(kind, source, picker);
        }
        rect
    }
    fn preview_picker_choice(&mut self, kind: &str, source: &str, picker: Option<&CallSourcePicker>) {
        if let Some(picker) = picker {
            self.send_call_picker_action("call-source-preview", &picker.scope, source, String::new());
        } else {
            self.stop_selection_preview();
            self.select_media_preview(kind, source);
        }
    }
    fn draw_media_source_choices(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, kind: &str, sources: &[Value], picker: Option<&CallSourcePicker>) {
        let list_height = if ui.available_width() >= 520. { 220. } else { 136. };
        let draw_list = |app: &mut Self, ui: &mut egui::Ui| {
            theme::vertical_scroll(ui).id_salt(("media-source-list", kind))
                .min_scrolled_height(0.).max_height(list_height).auto_shrink([false, true])
                .show(ui, |ui| {
                    for source in sources {
                        let id = s(source, "id");
                        let label = if kind == "screen" {
                            format!("{} {}", if s(source, "type") == "screen" { "▣" } else { "□" }, s(source, "name"))
                        } else { s(source, "name").to_owned() };
                        let choice = if picker.is_some() { app.call_picker_choice.as_mut().unwrap() } else { &mut app.prompt };
                        let response = ui.add_sized([ui.available_width(), 32.],
                            egui::Button::new(label).selected(*choice == id).truncate());
                        if response.on_hover_text(s(source, "name")).clicked() { *choice = id.to_owned(); }
                    }
                }).inner_rect
        };
        let choice = |app: &Self| if picker.is_some() { app.call_picker_choice.clone().unwrap() } else { app.prompt.clone() };
        let old = choice(self);
        let draw_preview = |app: &mut Self, ui: &mut egui::Ui| {
            let choice = choice(app);
            if choice != old { app.preview_picker_choice(kind, &choice, picker); }
            ui.strong("Vista previa");
            app.draw_selection_preview(ui, state, kind, &choice, 180., picker)
        };
        let (list, preview) = if ui.available_width() >= 520. {
            let mut rectangles = (egui::Rect::NOTHING, egui::Rect::NOTHING);
            ui.columns(2, |columns| {
                columns[0].strong(if kind=="camera" {"Cámaras"}else{"Pantallas y ventanas"});
                rectangles.0 = draw_list(self, &mut columns[0]);
                rectangles.1 = draw_preview(self, &mut columns[1]);
            });
            rectangles
        } else {
            ui.strong(if kind=="camera" {"Cámaras"}else{"Pantallas y ventanas"});
            let list = draw_list(self, ui);
            ui.add_space(8.);
            let preview = draw_preview(self, ui);
            (list, preview)
        };
        #[cfg(test)]
        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("media-source-layout", kind)), (list, preview)));
        #[cfg(not(test))]
        let _ = (list, preview);
    }
    pub(super) fn draw_source_selector(&mut self, ctx: &egui::Context, state: &AppSnapshot) -> bool {
        self.draw_call_source_picker(ctx, state, CallSourceKind::Screen)
    }
    pub(super) fn draw_camera_selector(
        &mut self,
        ctx: &egui::Context,
        state: &AppSnapshot,
        settings_only: bool,
    ) -> bool {
        if !settings_only {
            return self.draw_call_source_picker(ctx, state, CallSourceKind::Camera);
        }
        let mut open = true;
        let cameras = self.dialog_data.as_array().cloned().unwrap_or_default();
        media_selector_window(ctx, "Seleccionar cámara", "camera-picker-dialog")
            .order(egui::Order::Foreground).open(&mut open).show(ctx, |ui| {
                ui.label("Selecciona una cámara para ver su vista previa.");
                self.draw_media_source_choices(ui, state, "camera", &cameras, None);
                if cameras.is_empty() { ui.label("No se encontraron cámaras disponibles."); }
                if !self.dialog_error.is_empty() { ui.add(egui::Label::new(&self.dialog_error).wrap()); }
                let (confirm, cancel) = media_selector_footer(ui, "Usar cámara seleccionada",
                    cameras.iter().any(|camera| s(camera, "id") == self.prompt));
                if confirm {
                    self.stop_selection_preview();
                    self.media_settings["CameraId"] = Value::String(self.prompt.clone());
                    self.send("save-media-settings", "", self.media_settings.to_string(), "", "");
                    self.open_media(MediaTarget::Video);
                }
                if cancel {
                    self.stop_selection_preview();
                    self.dialog = None;
                }
            });
        if !open { self.stop_selection_preview(); }
        open
    }

    fn draw_call_source_picker(&mut self, ctx: &egui::Context, state: &AppSnapshot, kind: CallSourceKind) -> bool {
        let Some(picker) = state.call_source_picker.as_ref().filter(|picker| {
            picker.scope.kind == kind && self.call_picker_seen.as_ref() == Some(&picker.scope)
        }) else { return false };
        if self.call_picker_choice.is_none() { return false; }
        let (title, id, instruction, confirm_text, action, empty) = match kind {
            CallSourceKind::Camera => ("Seleccionar cámara", "camera-picker-dialog",
                "Selecciona una cámara para ver su vista previa.",
                "Encender la cámara seleccionada", "start-camera", "No se encontraron cámaras disponibles."),
            CallSourceKind::Screen => ("Compartir pantalla", "share-source-selector",
                "Elige la pantalla o ventana que quieres compartir.",
                "Compartir la fuente seleccionada", "start-share", "No se encontraron pantallas ni ventanas disponibles."),
        };
        let mut open = true;
        let mut confirmation = None;
        let mut cancelled = false;
        media_selector_window(ctx, title, id).order(egui::Order::Foreground).open(&mut open).show(ctx, |ui| {
            let mut can_confirm = false;
            match &picker.inventory {
                CallSourceInventory::Loading => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Buscando fuentes disponibles…");
                    });
                }
                CallSourceInventory::Ready(sources) if sources.is_empty() => { ui.label(empty); }
                CallSourceInventory::Ready(sources) => {
                    ui.label(instruction);
                    self.draw_media_source_choices(ui, state, kind.as_str(), sources, Some(picker));
                    can_confirm = self.call_picker_choice.as_ref().is_some_and(|choice| {
                        !choice.is_empty() && sources.iter().any(|source| s(source, "id") == choice.as_str())
                    });
                    if kind == CallSourceKind::Screen {
                        ui.separator();
                        ui.horizontal_wrapped(|ui| {
                            egui::ComboBox::from_label("Resolución").selected_text(format!("{}p", self.share_height)).show_ui(ui, |ui| {
                                for height in [480, 720, 1080, 1440] { ui.selectable_value(&mut self.share_height, height, format!("{height}p")); }
                            });
                            egui::ComboBox::from_label("Fotogramas").selected_text(format!("{} FPS", self.share_fps)).show_ui(ui, |ui| {
                                for fps in [15, 30, 60] { ui.selectable_value(&mut self.share_fps, fps, format!("{fps} FPS")); }
                            });
                        });
                        let screen = self.call_picker_choice.as_deref().is_some_and(is_full_screen_source);
                        ui.checkbox(&mut self.share_audio, if screen { "Compartir audio del sistema completo" } else { "Compartir audio" });
                        if self.share_audio && !screen { ui.checkbox(&mut self.share_loopback, "Incluir audio del sistema completo"); }
                    }
                }
                CallSourceInventory::Denied => { ui.label("El sistema o el canal denegó el acceso a estas fuentes."); }
                CallSourceInventory::Failed => { ui.label("No se pudo obtener la lista de fuentes. Cierra el selector y vuelve a abrirlo para reintentar."); }
            }
            let (confirm, cancel) = media_selector_footer(ui, confirm_text, can_confirm);
            cancelled = cancel || ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            if confirm && !cancelled { confirmation = self.call_picker_choice.clone(); }
        });
        if let Some(source) = confirmation {
            let options = if kind == CallSourceKind::Screen {
                serde_json::json!({"height":self.share_height,"fps":self.share_fps,"audio":self.share_audio,"loopback":self.share_audio && (is_full_screen_source(&source) || self.share_loopback)}).to_string()
            } else { String::new() };
            self.send_call_picker_action(action, &picker.scope, &source, options);
            self.call_picker_choice = None;
            self.dialog = None;
        } else if cancelled || !open {
            self.cancel_call_picker(&picker.scope);
            self.dialog = None;
        }
        open
    }
    pub(super) fn draw_incoming_call_in_chat(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
    ) -> bool {
        if state.view != "chat" {
            return false;
        }
        let ctx = ui.ctx().clone();
        prune_participant_media_selections(&ctx, state);
        let calls: Vec<_> = state
            .incoming_calls
            .iter()
            .filter(|call| {
                call.channel_id == state.selected_channel_id
                    && call.is_joinable()
                    && !(state.call_channel_id == call.channel_id
                        && (state.voice_connected || state.voice_connecting))
            })
            .take(1)
            .cloned()
            .collect();
        if calls.is_empty() {
            ctx.data_mut(|data| {
                let key = egui::Id::new("incoming-call-pending");
                if data
                    .get_temp::<(String, Instant)>(key)
                    .is_some_and(|pending| {
                        !state
                            .incoming_calls
                            .iter()
                            .any(|call| call.channel_id == pending.0)
                    })
                {
                    data.remove::<(String, Instant)>(key);
                }
            });
            if state.call_discovery_uncertain && state.incoming_calls.iter().any(|call|
                call.channel_id == state.selected_channel_id && call.observation_stale
                    && (call.ringing || !call.participants.is_empty() || !call.call_participants.is_empty()))
            {
                ui.small("Estado de llamada sin confirmar");
            }
            return false;
        }
        let style = ctx.style();
        let spacing = style.spacing.item_spacing;
        let is_pending = |channel: &str| incoming_action_pending(&ctx, channel);
        let (body_height, small_height, action_width, button_height) = ctx.fonts_mut(|fonts| {
            let button = egui::TextStyle::Button.resolve(&style);
            let buttons = ["Aceptar", "Rechazar"].map(|label| {
                fonts
                    .layout_no_wrap(label.into(), button.clone(), self.theme.ink)
                    .size()
                    .x
                    + style.spacing.button_padding.x * 2.
                    + 2.
            });
            (
                fonts.row_height(&egui::TextStyle::Body.resolve(&style)),
                fonts.row_height(&egui::TextStyle::Small.resolve(&style)),
                buttons,
                style
                    .spacing
                    .interact_size
                    .y
                    .max(fonts.row_height(&button) + style.spacing.button_padding.y * 2. + 1.)
                    .max(24.),
            )
        });
        let actions_width = action_width[0] + action_width[1] + spacing.x;
        // Reserve the actions before laying out text. A vertical child that
        // takes the entire available width used to wrap both buttons out of view.
        let inner_width = (ui.available_width() - 38.).max(1.);
        let narrow = inner_width < 42. + spacing.x * 2. + actions_width + 140.;
        let stacked_actions = inner_width < actions_width;
        let action_rows_height = if stacked_actions {
            button_height * 2. + spacing.y
        } else {
            button_height
        };
        let header_height = |pending: bool| {
            (body_height * 2. + 1. + if pending { small_height + 1. } else { 0. })
                .ceil()
                .max(42.)
        };
        let row_height = |call: &IncomingCall| {
            let mut height = header_height(is_pending(&call.channel_id));
            if narrow {
                height += action_rows_height + spacing.y;
            }
            let count = call.call_participants.len().max(call.participants.len());
            if count > 0 {
                let columns = call_gallery_columns(inner_width,spacing.x,count,true);
                let media_controls = call
                    .call_participants
                    .iter()
                    .map(|person| {
                        usize::from(person.source_available("camera")) + usize::from(person.source_available("screen"))
                    })
                    .max()
                    .unwrap_or(0);
                let tile_height = 54.
                    + body_height
                    + small_height
                    + spacing.y * 4.
                    + media_controls as f32 * (button_height + body_height + 2. + spacing.y);
                height += count.div_ceil(columns) as f32 * tile_height + small_height + spacing.y;
            }
            height + 4.
        };
        let content_height: f32 = calls.iter().map(row_height).sum();
        let available_height = ui.available_height().max(1.);
        let minimum = header_height(is_pending(&calls[0].channel_id))
            + if narrow {
                action_rows_height + spacing.y
            } else {
                0.
            }
            + 26.;
        let maximum = (available_height * 0.65)
            .max(minimum)
            .min(340.)
            .min(available_height * 0.65);
        let panel_height = (content_height + 24.)
            .min(maximum)
            .max(minimum.min(maximum));
        egui::Frame::new()
            .fill(self.theme.surface)
            .stroke(egui::Stroke::new(1_f32, self.theme.line))
            .inner_margin(10)
            .show(ui, |ui| {
                theme::vertical_scroll(ui)
                    .id_salt("incoming-calls-scroll")
                    .auto_shrink([false, true])
                    .min_scrolled_height(0.)
                    .max_height((panel_height - 22.).max(1.))
                    .show(ui, |ui| {
                        for call in calls {
                            let caller = call.caller.clone().unwrap_or(Person {
                                id: call.channel_id.clone(),
                                name: call.channel_name.clone(),
                                avatar_url: call.icon_url.clone(),
                                ..Default::default()
                            });
                            let pending = is_pending(&call.channel_id);
                            let width = ui.available_width();
                            let separate_actions =
                                width < 42. + spacing.x * 2. + actions_width + 140.;
                            let details_width = (width
                                - 42.
                                - spacing.x
                                - if separate_actions {
                                    0.
                                } else {
                                    actions_width + spacing.x
                                })
                            .max(1.);
                            let draw_actions = |this: &mut Self, ui: &mut egui::Ui| {
                                let stacked = width < actions_width;
                                let layout = if stacked {
                                    egui::Layout::top_down(egui::Align::Min)
                                } else {
                                    egui::Layout::left_to_right(egui::Align::Center)
                                };
                                ui.with_layout(layout, |ui| {
                                    ui.set_max_width(width);
                                    if stacked {
                                        ui.spacing_mut().button_padding.x = 2.;
                                    }
                                    for (label, action) in
                                        [(if call.ringing {"Aceptar"}else{"Unirse"}, "join-call"), ("Rechazar", "reject-call")]
                                    {
                                        if action == "reject-call" && !call.ringing {
                                            continue;
                                        }
                                        let response = ui.add_enabled(
                                            !pending && !state.connection_phase.suspended(),
                                            egui::Button::new(label).min_size(egui::vec2(
                                                action_width[usize::from(label == "Rechazar")]
                                                    .min(width),
                                                button_height,
                                            )),
                                        );
                                        #[cfg(test)]
                                        ctx.data_mut(|data| {
                                            data.insert_temp(
                                                egui::Id::new((
                                                    "incoming-action-response",
                                                    &call.channel_id,
                                                    action,
                                                )),
                                                (response.rect, ui.clip_rect()),
                                            )
                                        });
                                        if response.clicked() {
                                            this.dispatch_incoming_action(&call, action);
                                        }
                                    }
                                });
                            };
                            ui.allocate_ui_with_layout(
                                egui::vec2(width, header_height(pending)),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_min_height(header_height(pending));
                                    self.avatar(ui, &caller, "", 42.);
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(details_width, header_height(pending)),
                                        egui::Layout::top_down(egui::Align::Min),
                                        |ui| {
                                            ui.set_width(details_width);
                                            ui.set_min_height(header_height(pending));
                                            ui.spacing_mut().item_spacing.y = 1.;
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(if call.ringing {"Llamada entrante"}
                                                        else {"Llamada en curso"}).strong(),
                                                )
                                                .truncate(),
                                            );
                                            let identity = if call.channel_name == caller.name {
                                                caller.name.clone()
                                            } else {
                                                format!("{} · {}", caller.name, call.channel_name)
                                            };
                                            ui.add(egui::Label::new(&identity).truncate())
                                                .on_hover_text(&identity);
                                            if pending {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new("Procesando solicitud…")
                                                            .small(),
                                                    )
                                                    .truncate(),
                                                );
                                            }
                                        },
                                    );
                                    if !separate_actions {
                                        draw_actions(self, ui);
                                    }
                                },
                            );
                            if separate_actions {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(
                                        width,
                                        if width < actions_width {
                                            button_height * 2. + spacing.y
                                        } else {
                                            button_height
                                        },
                                    ),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_height(if width < actions_width {
                                            button_height * 2. + spacing.y
                                        } else {
                                            button_height
                                        });
                                        draw_actions(self, ui);
                                    },
                                );
                            }
                            if !call.call_participants.is_empty() || !call.participants.is_empty() {
                                let participants = if call.call_participants.is_empty() {
                                    call.participants
                                        .iter()
                                        .map(|person| CallParticipant {
                                            user: person.clone(),
                                            ..Default::default()
                                        })
                                        .collect::<Vec<_>>()
                                } else {
                                    call.call_participants.clone()
                                };
                                ui.small(format!("{}: {}",if call.roster_complete {"Participantes"}else{"Participantes conocidos"},participants.len()));
                                self.draw_media_participant_tiles(
                                    ui,
                                    &format!(
                                        "account:{}:incoming:{}:{}",
                                        state
                                            .current_user
                                            .as_ref()
                                            .map(|user| user.id.as_str())
                                            .unwrap_or(""),
                                        call.channel_id,
                                        call.instance_id
                                    ),
                                    &call.channel_id,
                                    call.instance_id,
                                    &participants,
                                    &[],
                                    &[],
                                    self.theme.ink,
                                    54.,
                                    true,
                                    true,
                                    false,
                                    false,
                                    None,
                                    state,
                                );
                            }
                            if pending {
                                ctx.request_repaint_after(Duration::from_millis(100));
                            }
                            ui.add_space(4.);
                        }
                    });
            });
        true
    }
    #[cfg(test)]
    fn draw_participant_tiles(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        ink: Color32,
        max_image_height: f32,
        compact: bool,
    ) {
        self.draw_participant_tiles_in_height(ui,state,ink,max_image_height,compact,None);
    }
    fn draw_participant_tiles_in_height(
        &mut self,
        ui: &mut egui::Ui,
        state: &AppSnapshot,
        ink: Color32,
        max_image_height: f32,
        compact: bool,
        row_height: Option<f32>,
    ) {
        prune_participant_media_selections(ui.ctx(), state);
        let mut participants = state.call_participants.clone();
        let announced=participants.iter().map(|person|person.user.id.clone()).collect::<HashSet<_>>();
        for video in state.call_videos.iter().filter(|video| {
            (!video.preview
                || video.local
                    && (video.kind == "camera" && state.camera_preparing
                        || video.kind == "screen" && state.screen_preparing))
                && (video.active
                    || matches!(
                        video.status.as_str(),
                        "loading" | "connecting" | "waiting" | "starting"
                    ))
        }) {
            let id = if video.user_id.is_empty() {
                format!("video-{}", video.id)
            } else {
                video.user_id.clone()
            };
            if let Some(participant)=participants.iter_mut().find(|participant|participant.user.id==id) {
                if !announced.contains(&id) {
                    // Merge both decoder-derived fallback sources instead of
                    // letting the first video hide the other source's control.
                    participant.self_video |= !video.preview && video.kind=="camera";
                    participant.screen_sharing |= !video.preview && video.kind=="screen";
                    participant.camera_preparing |= video.preview && video.kind=="camera";
                    participant.screen_preparing |= video.preview && video.kind=="screen";
                }
            } else {
                participants.push(CallParticipant {
                    user: Person {
                        id,
                        name: video.label.clone(),
                        ..Default::default()
                    },
                    is_self: video.local,
                    self_video: !video.preview && video.kind == "camera",
                    screen_sharing: !video.preview && video.kind == "screen",
                    camera_preparing: video.preview && video.kind == "camera",
                    screen_preparing: video.preview && video.kind == "screen",
                    ..Default::default()
                });
            }
        }
        let scope = format!(
            "account:{}:call:{}:{}",
            state
                .current_user
                .as_ref()
                .map(|user| user.id.as_str())
                .unwrap_or(""),
            state.call_channel_id,
            state.call_instance_id
        );
        self.draw_media_participant_tiles(
            ui,
            &scope,
            &state.call_channel_id,
            state.call_instance_id,
            &participants,
            &state.call_pending_invitees,
            &state.call_videos,
            ink,
            max_image_height,
            compact,
            false,
            state.camera_preparing,
            state.screen_preparing,
            row_height,
            state,
        );
    }
    fn draw_media_participant_tiles(
        &mut self,
        ui: &mut egui::Ui,
        scope: &str,
        channel_id: &str,
        instance_id: u64,
        participants: &[CallParticipant],
        pending: &[Person],
        videos: &[CallVideo],
        ink: Color32,
        max_image_height: f32,
        _compact: bool,
        incoming: bool,
        camera_preparing: bool,
        screen_preparing: bool,
        row_height: Option<f32>,
        state: &AppSnapshot,
    ) {
        let available = ui.available_width();
        let spacing = ui.spacing().item_spacing.x;
        let mut tile_ids=participants.iter().map(|participant|participant.user.id.as_str()).collect::<HashSet<_>>();
        for person in pending.iter().filter(|person|state.current_user.as_ref().is_none_or(|current|current.id!=person.id)) {
            tile_ids.insert(person.id.as_str());
        }
        let columns = call_gallery_columns(available,spacing,tile_ids.len(),incoming);
        let width = ((available - columns.saturating_sub(1) as f32 * spacing) / columns as f32).max(1.);
        egui::Grid::new(("call-participant-grid",scope,columns)).num_columns(columns)
            .min_col_width(width).max_col_width(width).min_row_height(0.)
            .spacing(ui.spacing().item_spacing).show(ui,|ui| {
                let mut tile_index=0usize;
                for participant in participants {
                    let source = |kind: &str| videos
                        .iter()
                        .filter(|video| {
                            (!video.preview
                                || video.local
                                    && (video.kind == "camera" && camera_preparing
                                        || video.kind == "screen" && screen_preparing))
                                && (video.user_id == participant.user.id
                                    || video.user_id.is_empty()
                                        && participant.user.id == format!("video-{}", video.id))
                        })
                        .filter(|video| video.kind == kind)
                        .max_by_key(|video| video.id)
                        .cloned();
                    let camera = source("camera");
                    let screen = source("screen");
                    let running = |video: &CallVideo| video.active || matches!(
                        video.status.as_str(), "loading" | "connecting" | "waiting" | "starting" | "paused"
                    );
                    let retained = |video: &CallVideo| running(video) || video.status=="error";
                    let camera_available = call_source_available(Some(participant),&participant.user.id,"camera",videos) || participant.is_self
                        && camera.as_ref().is_some_and(|video|retained(video)&&video.local);
                    let screen_available = !participant.screen_view_unavailable
                        && (call_source_available(Some(participant),&participant.user.id,"screen",videos) || participant.is_self
                            && screen.as_ref().is_some_and(|video|retained(video)&&video.local));
                    let requested = |video: &CallVideo| video.view_requested && retained(video);
                    let automatic = if participant.viewing=="camera"&&camera_available||participant.viewing=="screen"&&screen_available {
                        participant.viewing.as_str()
                    } else if screen_available && screen.as_ref().is_some_and(requested) {
                        "screen"
                    } else if camera_available && camera.as_ref().is_some_and(requested) {
                        "camera"
                    } else { "avatar" };
                    let key = format!("{scope}:{}", participant.user.id);
                    let mut remembered = ui.ctx().data_mut(|data| data.get_temp_mut_or_default::<HashMap<String,String>>(
                        egui::Id::new("participant-media-selection"),
                    ).get(&key).cloned());
                    let mut selected = match remembered.as_deref().unwrap_or(automatic) {
                        "camera" if camera_available => "camera",
                        "screen" if screen_available => "screen",
                        _ => "avatar",
                    };
                    let selected_source = match selected { "camera"=>camera.as_ref(), "screen"=>screen.as_ref(), _=>None };
                    let previous = ui.ctx().data_mut(|data| data.get_temp_mut_or_default::<HashMap<String,ParticipantSource>>(
                        egui::Id::new("participant-source-lifecycle")).get(&key).cloned());
                    let pending_retry=previous.as_ref().filter(|previous|previous.kind==selected&&selected=="screen")
                        .and_then(|previous|previous.pending_retry.clone()).filter(|(_,started)|started.elapsed()<Duration::from_secs(10));
                    let retry_waiting=pending_retry.as_ref().is_some_and(|(old,_)|
                        selected_source.is_none_or(|video|video.source_id==*old));
                    if retry_waiting {
                        if let Some((_,started))=&pending_retry {
                            ui.ctx().request_repaint_after(Duration::from_secs(10).saturating_sub(started.elapsed()));
                        }
                    }
                    let unavailable = matches!(remembered.as_deref(),Some("camera")) && !camera_available
                        || matches!(remembered.as_deref(),Some("screen")) && !screen_available;
                    if !incoming && !participant.is_self && !retry_waiting
                        && remembered.as_deref()==Some("screen") && automatic=="screen" {
                        // Once confirmed, follow the actor's watch intent. The gallery
                        // can miss a withdrawal between two shares by the same peer.
                        ui.ctx().data_mut(|data| {data.get_temp_mut_or_default::<HashMap<String,String>>(
                            egui::Id::new("participant-media-selection")).remove(&key);});
                    } else if unavailable {
                        // Drawing a snapshot cannot tear down reception. Only
                        // publisher withdrawal/leave or an explicit user action
                        // invalidates the actor's independent viewer intent.
                        selected = "avatar"; remembered = Some("avatar".into());
                        ui.ctx().data_mut(|data| {data.get_temp_mut_or_default::<HashMap<String,String>>(
                            egui::Id::new("participant-media-selection")).insert(key.clone(),"avatar".into());});
                    }
                    ui.ctx().data_mut(|data| {
                        let sources=data.get_temp_mut_or_default::<HashMap<String,ParticipantSource>>(egui::Id::new("participant-source-lifecycle"));
                        if sources.len()>=256 && !sources.contains_key(&key) {sources.clear();}
                        sources.insert(key.clone(),ParticipantSource {kind:selected.into(),
                            pending_retry:if retry_waiting {pending_retry.clone()}else{None}});
                    });
                    let video = match selected { "camera"=>camera.as_ref(), "screen"=>screen.as_ref(), _=>None }
                        .filter(|video| running(video)||video.status=="error");
                    let selection_error=(selected==participant.viewing).then_some(participant.view_error.as_str()).filter(|error|!error.is_empty());
                    let gap=ui.spacing().item_spacing.y;
                    let display_name=if !incoming&&!state.call_guild_id.is_empty()&&state.selected_guild_id==state.call_guild_id {
                        state.guild_display_name(&participant.user)
                    }else{participant.user.name.as_str()};
                    let mut flags=Vec::new();
                    if participant.self_mute||participant.server_mute {flags.push("Silenciado");}
                    if participant.self_deaf||participant.server_deaf {flags.push("Ensordecido");}
                    if camera_available {flags.push(if participant.source_preparing("camera") {"cámara local en preparación"}else{"cámara"});}
                    if screen_available {flags.push(if participant.source_preparing("screen") {"pantalla local en preparación"}else{"pantalla"});}
                    let flags=flags.join(" · ");
                    let mut footer=call_tile_text_height(ui,width,display_name,&egui::TextStyle::Body)+gap;
                    if !flags.is_empty() {footer+=call_tile_text_height(ui,width,&flags,&egui::TextStyle::Small)+gap;}
                    if screen_available && !participant.source_preparing("screen") {footer+=call_tile_text_height(ui,width,"Espectadores: 999",&egui::TextStyle::Small)+gap;}
                    for (kind,label,available) in [("screen","Pantalla",screen_available),("camera","Cámara",camera_available)] {
                        if available {
                            let longest=if participant.source_preparing(kind) {"Reintentar vista previa"}else{"Dejar de ver"};
                            footer+=call_tile_button_height(ui,width,&format!("{label} · {longest}"))+gap;
                        }
                    }
                    if video.is_some_and(|video|video.status=="error")||selection_error.is_some() {footer+=ui.text_style_height(&egui::TextStyle::Small)+gap;}
                    let initial=call_tile_image_height(width,max_image_height,row_height,footer);
                    let badge=self.prefs.discord_layout && selected=="avatar" && initial>=90. && width>=128.;
                    let image_height=if badge {
                        call_tile_image_height(width,max_image_height,row_height,
                            footer-call_tile_text_height(ui,width,display_name,&egui::TextStyle::Body)-gap)
                    }else{initial};
                    // Grid centers requested cell sizes vertically. A zero-
                    // height allocation would start halfway down its cached
                    // row before growing; anchor the child at the row top.
                    let tile_rect=egui::Rect::from_min_size(ui.cursor().min,egui::vec2(width,0.));
                    ui.scope_builder(
                        egui::UiBuilder::new().max_rect(tile_rect)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                        |ui| {
                            ui.set_width(width);
                            let clip=ui.clip_rect();
                            ui.set_clip_rect(clip.intersect(egui::Rect::from_min_max(
                                egui::pos2(ui.max_rect().left(),clip.top()),egui::pos2(ui.max_rect().left()+width,clip.bottom()))));
                            let height = image_height;
                            let (rect, response) = ui.allocate_exact_size(
                                egui::vec2(width, height),
                                if selected=="screen" {egui::Sense::click_and_drag()}else{egui::Sense::click()},
                            );
                            let surface = if badge {
                                let colors = [(54,60,96),(66,48,89),(37,72,76),(86,52,63),(49,65,83)];
                                let key = egui::Id::new(&participant.user.id).value();
                                let (r,g,b) = colors[key as usize % colors.len()];
                                Color32::from_rgb(r,g,b)
                            } else if self.prefs.discord_layout && !incoming { Color32::from_gray(27) }
                            else { call_background(self.theme.base) };
                            ui.painter().rect_filled(rect, if badge {12} else {6}, surface);
                            let texture = video.filter(|video|video.active)
                                .and_then(|video| self.video_texture(video.id, ui.ctx()));
                            let speaking = participant_speaking(state, participant, channel_id, instance_id, incoming);
                            let waiting_for_video = selection_error.is_none()
                                && (video.is_some_and(|video| video.status != "error") || selected != "avatar");
                            let shows_video = texture.is_some() || waiting_for_video;
                            if let Some(texture) = texture {
                                let natural = texture.size_vec2();
                                let ratio =
                                    (rect.width() / natural.x).min(rect.height() / natural.y);
                                egui::Image::new((texture.id(), natural * ratio))
                                    .tint(Color32::WHITE)
                                    .paint_at(
                                        ui,
                                        egui::Rect::from_center_size(
                                            rect.center(),
                                            natural * ratio,
                                        ),
                                    );
                                if video.is_some_and(|video|!video.preview)
                                    && response.clicked_by(egui::PointerButton::Primary) && !egui::Popup::is_any_open(ui.ctx()) {
                                    let id = video.unwrap().id;
                                    if !incoming {
                                        ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new("call-expanded-video"),CallExpansion {
                                            scope:scope.into(),id,zoom:1.,pan:egui::Vec2::ZERO,
                                        }));
                                    }
                                    self.send("video-quality", &id.to_string(), "true", "", "");
                                }
                            } else if waiting_for_video {
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    if participant.source_preparing(selected) {"Preparando vista previa local…"}
                                    else if video.is_some() {"Cargando vídeo…"}else{"Esperando datos de vídeo…"},
                                    egui::FontId::proportional(12.),
                                    ink,
                                );
                                ui.ctx().request_repaint_after(Duration::from_millis(100));
                            } else {
                                let avatar = egui::Rect::from_center_size(
                                    rect.center()-egui::vec2(0.,if badge {5.}else{0.}),
                                    egui::Vec2::splat(if badge {(height-58.).min(82.)}else{height.min(54.)}),
                                );
                                self.pictures.paint_avatar(ui, avatar, &participant.user);
                                if speaking {
                                    ui.painter().add(speaking_ring(avatar));
                                }
                            }
                            if speaking && shows_video {
                                ui.painter().rect_stroke(rect, 6, speaking_stroke(), egui::StrokeKind::Inside);
                            }
                            if selected=="avatar" || selected=="screen" {
                                #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new(("participant-avatar",scope,&participant.user.id)),rect));
                                let popup_id=egui::Id::new(("call-participant-context",scope,&participant.user.id));
                                if response.secondary_clicked() {super::menus::requested(ui.ctx(),popup_id);}
                                egui::Popup::context_menu(&response).id(popup_id).show(|ui|self.draw_call_participant_menu(ui,participant,state,channel_id,instance_id,incoming));
                            }
                            if badge {
                                let w = ui.painter().layout_no_wrap(display_name.to_owned(),theme::author_font_id(13.),Color32::WHITE).size().x;
                                let name = egui::Rect::from_min_size(rect.left_bottom()+egui::vec2(8.,-33.),
                                    egui::vec2((w+24.).min(rect.width()-16.),25.));
                                ui.painter().rect_filled(name,6,Color32::from_black_alpha(120));
                                self.paint_identity_emojis(ui,name.shrink2(egui::vec2(8.,0.)),display_name,13.,Color32::WHITE);
                                response.on_hover_text(display_name);
                            } else {
                                ui.add(egui::Label::new(RichText::new(display_name).color(ink)).wrap()).on_hover_text(display_name);
                            }
                            if !flags.is_empty() {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&flags).small().color(ink),
                                    )
                                    .wrap(),
                                );
                            }
                            if screen_available && !participant.source_preparing("screen") && !incoming {
                                let viewers=ui.ctx().data(|data|data.get_temp::<Value>(egui::Id::new("stream-viewers"))).unwrap_or(Value::Null);
                                if viewers["channelId"]==channel_id && viewers["voiceAttempt"].as_u64()==Some(instance_id) {
                                    let key=screen.as_ref().map(|video|video.stream_key.as_str()).filter(|key|!key.is_empty());
                                    if let Some(count)=key.and_then(|key|viewers["counts"][key].as_u64()) {
                                        ui.add(egui::Label::new(RichText::new(format!("Espectadores: {count}")).small().color(ink)).wrap());
                                    }
                                }
                            }
                            for (kind,label,available) in [("screen","Pantalla",screen_available),("camera","Cámara",camera_available)] {
                                if !available {continue;}
                                let failed=selected==kind && (video.is_some_and(|video|video.status=="error")||selection_error.is_some());
                                let retrying=retry_waiting&&selected==kind;
                                let showing=retrying||!failed && selected==kind && (incoming || video.is_some()
                                    || remembered.as_deref()==Some(kind) || participant.viewing==kind);
                                let preparing=participant.source_preparing(kind);
                                let action=if preparing {
                                    if failed {"Reintentar vista previa"}else if showing {"Ocultar vista previa"}else{"Mostrar vista previa"}
                                }else if retrying {"Cancelar"} else if failed {"Reintentar"} else if showing {"Dejar de ver"} else {"Mostrar"};
                                let button_label=format!("{label} · {action}");
                                let button_height=call_tile_button_height(ui,width,&button_label);
                                let mut response=ui.add_sized([width,button_height],egui::Button::new(button_label).wrap());
                                if preparing {
                                    response=response.on_hover_text(if state.voice_encryption_ready {
                                        "Vista previa local. La publicación de esta fuente todavía se está preparando."
                                    }else{
                                        "Vista previa local. Esta fuente no se envía mientras se espera el cifrado."
                                    });
                                }
                                #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(
                                    egui::Id::new(("participant-media-button",scope,&participant.user.id,kind)),
                                    (response.rect,ui.clip_rect()),
                                ));
                                if response.clicked() {
                                    let next=if showing {"avatar"} else {kind};
                                    ui.ctx().data_mut(|data|{
                                        let id=egui::Id::new("participant-media-selection");
                                        let choices=data.get_temp_mut_or_default::<HashMap<String,String>>(id);
                                        if choices.len()>=256 && !choices.contains_key(&key) {choices.clear();}
                                        choices.insert(key.clone(),next.into());
                                        let sources=data.get_temp_mut_or_default::<HashMap<String,ParticipantSource>>(
                                            egui::Id::new("participant-source-lifecycle"));
                                        sources.remove(&key);
                                        if failed&&!retrying&&kind=="screen" {
                                            if let Some(video)=screen.as_ref().filter(|video|!video.local&&!video.source_id.is_empty()) {
                                                // Rendering may run again before the actor replaces
                                                // the failed watch. Keep this explicit retry across
                                                // that old snapshot and its new watch token.
                                                sources.insert(key.clone(),ParticipantSource {kind:kind.into(),
                                                    pending_retry:Some((video.source_id.clone(),Instant::now()))});
                                            }
                                        }
                                    });
                                    for (source,visible) in [(selected,false),(next,true)] {
                                        if source=="avatar" {continue;}
                                        let extra=if incoming {serde_json::json!({"instanceId":instance_id,"visible":visible})}
                                            else {serde_json::json!({"voiceAttempt":instance_id,"visible":visible})};
                                        self.send("view-incoming-media",&participant.user.id,source,extra.to_string(),channel_id);
                                    }
                                }
                            }
                            if let Some(video)=video.filter(|video|video.status=="error") {
                                let error=if video.error.is_empty() {
                                    "No se pudo abrir este vídeo"
                                } else {&video.error};
                                ui.add(egui::Label::new(RichText::new(error).small().color(ink)).truncate()).on_hover_text(error);
                            } else if let Some(error)=selection_error {
                                ui.add(egui::Label::new(RichText::new(error).small().color(ink)).truncate()).on_hover_text(error);
                            }
                        },
                    );
                    tile_index+=1;
                    if tile_index%columns==0 {ui.end_row();}
                }
                let mut shown = HashSet::new();
                for person in pending.iter().filter(|person|
                    !participants.iter().any(|participant| participant.user.id == person.id)
                        && state.current_user.as_ref().is_none_or(|current| current.id != person.id)) {
                    if !shown.insert(person.id.as_str()) { continue; }
                    let tile_rect=egui::Rect::from_min_size(ui.cursor().min,egui::vec2(width,0.));
                    ui.scope_builder(egui::UiBuilder::new().max_rect(tile_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)), |ui| {
                        ui.set_width(width);
                        let clip=ui.clip_rect();
                        ui.set_clip_rect(clip.intersect(egui::Rect::from_min_max(
                            egui::pos2(ui.max_rect().left(),clip.top()),egui::pos2(ui.max_rect().left()+width,clip.bottom()))));
                        let footer=call_tile_text_height(ui,width,&person.name,&egui::TextStyle::Body)
                            +call_tile_text_height(ui,width,"Llamando...",&egui::TextStyle::Small)+ui.spacing().item_spacing.y*2.;
                        let height = call_tile_image_height(width,max_image_height,row_height,footer);
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 6, call_background(self.theme.base));
                        let avatar = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(height.min(54.)));
                        self.pictures.paint_avatar(ui, avatar, person);
                        ui.painter().rect_filled(rect, 6, Color32::from_rgba_unmultiplied(100, 100, 100, 160));
                        ui.add(egui::Label::new(RichText::new(&person.name).color(ink.gamma_multiply(0.8))).wrap()).on_hover_text(&person.name);
                        ui.add(egui::Label::new(RichText::new("Llamando...").small().color(ink)).wrap());
                        #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new(("pending-call-tile",scope,&person.id)),rect));
                    });
                    tile_index+=1;
                    if tile_index%columns==0 {ui.end_row();}
                }
            });
    }
    pub(super) fn draw_add_to_call(&mut self, ui: &mut egui::Ui, person: &Person, state: &AppSnapshot) {
        if !state.call_guild_id.is_empty() || state.call_channel_id.is_empty()
            || !state.call_invite_candidates.iter().any(|candidate| candidate.id == person.id) { return; }
        let enabled = state.voice_connected && state.signed_in && !person.is_bot
            && state.current_user.as_ref().is_none_or(|current| current.id != person.id)
            && !state.call_participants.iter().any(|participant| participant.user.id == person.id)
            && !state.call_pending_invitees.iter().any(|pending| pending.id == person.id)
            && !state.call_invite_busy_ids.contains(&person.id);
        if ui.add_enabled(enabled, egui::Button::new("Añadir a la llamada"))
            .on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.send("call-invite", &person.id, "", json!({"voiceAttempt":state.call_instance_id}).to_string(), &state.call_channel_id);
            ui.close();
        }
    }
    fn draw_call_invite_menu(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        if !state.call_guild_id.is_empty() || state.call_invite_candidates.is_empty() { return; }
        ui.menu_button("Miembros de la conversación", |ui| {
            for person in &state.call_invite_candidates {
                ui.menu_button(&person.name, |ui| self.draw_add_to_call(ui, person, state));
            }
        });
    }
    fn draw_call_invite_icon(&mut self, ui:&mut egui::Ui, state:&AppSnapshot) {
        if !state.call_guild_id.is_empty() || state.call_invite_candidates.is_empty() { return; }
        let popup_id=egui::Id::new(("expanded-call-members",state.notification_generation,
            state.current_user.as_ref().map(|user|user.id.as_str()),&state.call_channel_id,state.call_instance_id));
        let button=super::shell::icon_button(ui,super::shell::Icon::Members,call_button_height(ui),false,false)
            .on_hover_text("Miembros de la conversación");
        button.widget_info(||egui::WidgetInfo::labeled(egui::WidgetType::Button,true,"Miembros de la conversación"));
        #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new("expanded-call-members-button"),button.rect));
        if button.clicked() {super::menus::requested(ui.ctx(),popup_id);}
        egui::Popup::menu(&button).id(popup_id).show(|ui| {
            for person in &state.call_invite_candidates {
                ui.menu_button(&person.name,|ui| self.draw_add_to_call(ui,person,state));
            }
        });
    }
    fn draw_call_participant_menu(&mut self,ui:&mut egui::Ui,participant:&CallParticipant,state:&AppSnapshot,channel:&str,attempt:u64,incoming:bool) {
        let valid=notdiscord_core::parsing::valid_id(&participant.user.id);
        let other=valid && !participant.is_self && state.current_user.as_ref().is_none_or(|user|user.id!=participant.user.id);
        let mut sections=super::menus::Sections::new();
        sections.section(ui,true);
        for label in ["Enviar mensaje","Abrir conversación"] {
            if super::menus::action(ui,label,other).clicked() {self.send("open-dm",&participant.user.id,"","","");ui.close();}
        }
        if super::menus::action(ui,"Ver perfil",valid).clicked() {self.send("profile",&participant.user.id,"","","");ui.close();}
        let dm=state.direct_messages.iter().find(|item|item.kind=="dm"&&item.recipient_id==participant.user.id);
        let callable=other&&!participant.user.is_bot&&state.voice_available&&dm.is_some_and(|item|item.id!=state.call_channel_id);
        if super::menus::action(ui,"Llamar",callable).on_hover_text("Conectar a la conversación de esta persona; se cerrará la llamada anterior.").clicked() {
            self.send("call-dm",&dm.unwrap().id,"","","");ui.close();
        }
        if sections.section(ui,stream_volume_applicable(participant,state)) {
            self.draw_stream_volume_control(ui,state);
        }
        // The own tile adjusts the microphone; everyone else's, their playback.
        let own=valid&&!other;
        if !sections.section(ui,other||own) {return;}
        let enabled=!incoming&&state.voice_connected&&state.call_channel_id==channel&&state.call_instance_id==attempt;
        let key=egui::Id::new(("participant-volume",channel,attempt,&participant.user.id));
        let maximum=if own {200.} else {500.};
        let confirmed=if participant.volume_percent.is_finite(){participant.volume_percent.clamp(0.,maximum)}else{100.};
        let pending=ui.ctx().data(|data|data.get_temp::<(f32,Instant)>(key)).filter(|(value,time)|*value!=confirmed&&time.elapsed()<Duration::from_secs(3));
        let mut value=pending.map(|(value,_)|value).unwrap_or(confirmed);
        ui.label(format!("{} · {confirmed:.0} %",if own {"Volumen de tu micrófono"} else {"Volumen de voz del participante"}));
        let response=ui.add_enabled(enabled,egui::Slider::new(&mut value,0.0..=maximum).integer().suffix(" %"));
        #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new(("participant-volume-slider",&participant.user.id)),response.rect));
        if response.changed() {ui.ctx().data_mut(|data|data.insert_temp(key,(value,Instant::now())));}
        if enabled&&(response.drag_stopped()||response.changed()&&!response.dragged()) {
            self.send(if own {"participant-input-volume"} else {"participant-volume"},&participant.user.id,value.to_string(),json!({"voiceAttempt":attempt}).to_string(),channel);
        }
        if pending.is_some() {ui.small("Aplicando volumen…");ui.ctx().request_repaint_after(Duration::from_millis(100));}
    }
    fn draw_stream_volume_control(&mut self,ui:&mut egui::Ui,state:&AppSnapshot) {
        let mut percent=if state.stream_volume_percent.is_finite(){state.stream_volume_percent.clamp(0.,100.)}else{100.};
        ui.label("Volumen de las transmisiones");
        let response=ui.add(egui::Slider::new(&mut percent,0.0..=100.).integer().suffix(" %"));
        if response.changed() {self.send("stream-volume","",percent.to_string(),"","");}
    }
}

#[derive(Clone)]
pub(super) struct CallExpansion {
    scope: String,
    id: u64,
    zoom: f32,
    pan: egui::Vec2,
}
fn stream_volume_applicable(participant: &CallParticipant, state: &AppSnapshot) -> bool {
    !participant.is_self
        && state.current_user.as_ref().is_none_or(|user| user.id != participant.user.id)
        && call_source_available(Some(participant),&participant.user.id,"screen",&state.call_videos)
}
fn call_gallery_columns(_width:f32,_gap:f32,count:usize,_incoming:bool)->usize {
    // The cell width adapts to zoom and available space; the requested count
    // decides the columns. Grid/end_row enforce this instead of automatic wrap.
    count.clamp(1,4)
}
fn call_gallery_tile_count(state:&AppSnapshot)->usize {
    let mut ids=state.call_participants.iter().map(|participant|participant.user.id.clone()).collect::<HashSet<_>>();
    for video in state.call_videos.iter().filter(|video|
        (!video.preview || video.local && (video.kind=="camera" && state.camera_preparing || video.kind=="screen" && state.screen_preparing))
        && (video.active || matches!(video.status.as_str(),"loading"|"connecting"|"waiting"|"starting"))) {
        ids.insert(if video.user_id.is_empty() {format!("video-{}",video.id)}else{video.user_id.clone()});
    }
    for person in state.call_pending_invitees.iter().filter(|person|state.current_user.as_ref().is_none_or(|current|current.id!=person.id)) {
        ids.insert(person.id.clone());
    }
    ids.len()
}
fn call_tile_button_height(ui:&egui::Ui,width:f32,label:&str)->f32 {
    let padding=ui.spacing().button_padding;
    let font=egui::TextStyle::Button.resolve(ui.style());
    let text=ui.fonts_mut(|fonts|fonts.layout(label.into(),font,Color32::WHITE,(width-padding.x*2.).max(1.)).size().y);
    call_button_height(ui).max(text+padding.y*2.+1.)
}
fn call_tile_text_height(ui:&egui::Ui,width:f32,text:&str,style:&egui::TextStyle)->f32 {
    let font=style.resolve(ui.style());
    ui.fonts_mut(|fonts|fonts.layout(text.into(),font,Color32::WHITE,width.max(1.)).size().y)
}
#[derive(Clone, Copy)]
pub(super) struct CallControl {
    label: &'static str,
    tooltip: &'static str,
    disabled_reason: Option<&'static str>,
    action: &'static str,
    icon: Icon,
    active: bool,
}
impl CallControl {
    fn icon_button(self, ui: &mut egui::Ui, rect: egui::Rect, id: egui::Id, theme: &Theme, discord: bool) -> egui::Response {
        let enabled = self.disabled_reason.is_none() && ui.is_enabled();
        let response = ui.interact(rect, id, if enabled { egui::Sense::click() } else { egui::Sense::hover() });
        let hang_up = matches!(self.icon, Icon::HangUp);
        response.widget_info(|| {
            if hang_up {
                egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, self.label)
            } else {
                egui::WidgetInfo::selected(egui::WidgetType::Button, enabled, self.active, self.label)
            }
        });
        let slash = self.active && matches!(self.icon, Icon::Mic | Icon::Headphones);
        let mut fill = match self.icon {
            Icon::HangUp if discord => Color32::from_rgb(214,56,68),
            Icon::HangUp => CALL_HANG_UP_FILL,
            Icon::Screen | Icon::Video if self.active => Color32::from_rgb(24, 103, 76),
            Icon::Mic | Icon::Headphones if self.active => Color32::from_rgb(107, 35, 55),
            _ if discord => Color32::from_rgb(52,52,58),
            _ => theme.surface.to_opaque(),
        };
        if enabled && response.hovered() {
            let mix = if response.is_pointer_button_down_on() { 0.22 } else { 0.11 };
            fill = fill.lerp_to_gamma(call_ink(fill), mix);
        }
        let ink = call_ink(fill);
        let radius = rect.height() / 2.;
        ui.painter().rect_filled(rect, radius, fill);
        if enabled && response.has_focus() {
            ui.painter().rect_stroke(rect, radius, egui::Stroke::new(2_f32, ink), egui::StrokeKind::Inside);
        }
        paint_icon(ui.painter(), egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(rect.height())), self.icon, if enabled { ink } else { ink.lerp_to_gamma(fill, 0.45) }, slash);
        if enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(self.tooltip)
        } else if let Some(reason) = self.disabled_reason {
            response.on_hover_text(format!("{}\n{reason}", self.tooltip))
        } else {
            response
        }
    }
}

pub(super) fn call_controls(ui: &egui::Ui, state: &AppSnapshot, testing: bool) -> [CallControl; 6] {
    let permissions = ui.ctx().data(|data| data.get_temp::<Value>(egui::Id::new("voice-permissions"))).unwrap_or(Value::Null);
    let may_speak = permissions["speak"].as_bool().unwrap_or(true);
    let may_video = permissions["video"].as_bool().unwrap_or(true);
    let muted = state.self_mute || state.self_deaf || !may_speak;
    let sharing = state.screen_sharing || state.screen_preparing || state.screen_paused;
    let camera = state.camera_enabled || state.camera_preparing;
    let connecting = (!state.voice_connected).then_some("Disponible al conectar con voz.");
    let mic_test = testing.then_some("Detén la prueba local del micrófono.");
    let video_permission = (!may_video).then_some("No tienes permiso para transmitir en este canal.");
    [
        CallControl {
            label: "Micrófono silenciado",
            tooltip: if muted { "Activar micrófono" } else { "Silenciar micrófono" },
            disabled_reason: connecting.or(mic_test).or((!may_speak).then_some("No tienes permiso para hablar en este canal.")),
            action: "toggle-mute",
            icon: Icon::Mic,
            active: muted,
        },
        CallControl {
            label: "Ensordecimiento",
            tooltip: if state.self_deaf { "Reactivar audio" } else { "Ensordecer" },
            disabled_reason: connecting.or(mic_test),
            action: "toggle-deafen",
            icon: Icon::Headphones,
            active: state.self_deaf,
        },
        CallControl {
            label: "Compartir pantalla",
            tooltip: if state.screen_paused { "Cancelar pantalla en pausa" }
                else if sharing { "Dejar de compartir" } else { "Compartir pantalla" },
            disabled_reason: mic_test.or(if sharing { None } else { connecting.or(video_permission) }),
            action: "share",
            icon: Icon::Screen,
            active: sharing,
        },
        CallControl {
            label: "Cámara",
            tooltip: if state.camera_enabled { "Apagar cámara" }
                else if state.camera_preparing { "Cancelar cámara en preparación" } else { "Encender cámara" },
            disabled_reason: if camera { None } else { connecting.or(video_permission) },
            action: "toggle-camera",
            icon: Icon::Video,
            active: camera,
        },
        CallControl {
            label: "Panel de sonidos",
            tooltip: "Abrir panel de sonidos",
            disabled_reason: connecting,
            action: "soundboard-open",
            icon: Icon::Soundboard,
            active: false,
        },
        CallControl {
            label: "Salir de la llamada",
            tooltip: "Salir de la llamada",
            disabled_reason: None,
            action: "disconnect-voice",
            icon: Icon::HangUp,
            active: false,
        },
    ]
}

struct CallControlsLayout {
    columns: usize,
    rows: usize,
    size: f32,
}

impl CallControlsLayout {
    const MIN_SIZE: f32 = 44.;
    const GAP: f32 = 8.;

    fn new(width: f32, count: usize, max_size: f32) -> Self {
        let min_size = Self::MIN_SIZE.min(max_size);
        let columns = ((width + Self::GAP) / (min_size + Self::GAP))
            .floor().clamp(1., count.max(1) as f32) as usize;
        let gaps = Self::GAP * (columns - 1) as f32;
        let size = ((width - gaps) / columns as f32).clamp(1., max_size);
        Self { columns, rows: count.div_ceil(columns), size }
    }

    fn span(&self, count: usize) -> f32 {
        count as f32 * self.size + count.saturating_sub(1) as f32 * Self::GAP
    }

    fn height(&self) -> f32 {
        self.span(self.rows)
    }
}
fn call_tile_image_height(width:f32,maximum:f32,row_height:Option<f32>,footer:f32)->f32 {
    let natural=(width*9./16.).min(maximum);
    row_height.map_or(natural,|height|natural.min((height-footer-2.).max(12.))).max(12.)
}
#[derive(Clone)]
struct ParticipantSource { kind:String, pending_retry:Option<(String,Instant)> }
impl CallExpansion {
    fn matches(&self, state: &AppSnapshot, video: &CallVideo) -> bool {
        self.scope==format!("account:{}:call:{}:{}",state.current_user.as_ref().map(|user|user.id.as_str()).unwrap_or(""),state.call_channel_id,state.call_instance_id)
            && self.id==video.id && video.active && !video.preview
            && call_source_available(state.call_participants.iter().find(|person|person.user.id==video.user_id),
                &video.user_id,&video.kind,&state.call_videos)
            && (video.user_id.is_empty() || state.call_participants.iter().any(|person|person.user.id==video.user_id))
    }
}
pub(super) fn prune_expanded_video(ctx: &egui::Context, state: &AppSnapshot) {
    let key=egui::Id::new("call-expanded-video");
    ctx.data_mut(|data| {
        if data.get_temp::<CallExpansion>(key).is_some_and(|expanded| !state.call_videos.iter().any(|video|expanded.matches(state,video))) {
            data.remove::<CallExpansion>(key);
        }
    });
}

fn prune_participant_media_selections(ctx: &egui::Context, state: &AppSnapshot) {
    let account = state
        .current_user
        .as_ref()
        .map(|user| user.id.as_str())
        .unwrap_or("");
    let mut scopes = vec![format!(
        "account:{account}:call:{}:{}:",
        state.call_channel_id, state.call_instance_id
    )];
    scopes.extend(state.incoming_calls.iter().map(|call| {
        format!(
            "account:{account}:incoming:{}:{}:",
            call.channel_id, call.instance_id
        )
    }));
    ctx.data_mut(|data| {
        let choices = data.get_temp_mut_or_default::<HashMap<String, String>>(egui::Id::new(
            "participant-media-selection",
        ));
        choices.retain(|key, _| scopes.iter().any(|scope| key.starts_with(scope)));
        let sources = data.get_temp_mut_or_default::<HashMap<String,ParticipantSource>>(egui::Id::new("participant-source-lifecycle"));
        sources.retain(|key,_| scopes.iter().any(|scope|key.starts_with(scope)));
    });
}

#[derive(Clone, Default)]
struct PttCapture { released: bool }
impl PttCapture {
    fn next(&mut self, keys: &[i32]) -> Option<i32> {
        if !self.released { self.released = keys.is_empty(); return None; }
        keys.iter().copied().find(|key| !(matches!(key,0x10|0x11|0x12) && keys.iter().any(|other| match key {
            0x10 => matches!(other,0xa0|0xa1), 0x11 => matches!(other,0xa2|0xa3), _ => matches!(other,0xa4|0xa5),
        })))
    }
}
fn ptt_key_name(key: i32) -> String {
    let mouse = match key {1=>Some("Botón izquierdo del ratón"),2=>Some("Botón derecho del ratón"),4=>Some("Botón central del ratón"),5=>Some("Botón lateral 1"),6=>Some("Botón lateral 2"),_=>None};
    if let Some(name) = mouse { return name.into(); }
    if !(1..=254).contains(&key) { return "Tecla no válida".into(); }
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyNameTextW,MapVirtualKeyW,MAPVK_VK_TO_VSC};
    let mut text = [0u16;128];
    let length = unsafe {
        let scan = MapVirtualKeyW(key as u32,MAPVK_VK_TO_VSC);
        let extended = matches!(key,0x21..=0x28|0x2c..=0x2e|0x5b..=0x5d|0x6f|0x90|0xa3|0xa5);
        GetKeyNameTextW(((scan << 16) | if extended {1 << 24} else {0}) as i32,&mut text)
    };
    if length > 0 { String::from_utf16_lossy(&text[..length as usize]) } else { format!("Tecla VK 0x{key:02X}") }
}
fn draw_ptt_binding(ui: &mut egui::Ui, key: &mut i64) {
    let id = egui::Id::new("ptt-key-capture");
    let mut capture = ui.ctx().data(|data| data.get_temp::<PttCapture>(id));
    let mut start = false;
    let mut cancel = false;
    ui.horizontal_wrapped(|ui| {
        ui.label(format!("Pulsar para hablar: {}",ptt_key_name(*key as i32)));
        start = ui.button(if capture.is_some() {"Esperando tecla…"}else{"Cambiar tecla"}).clicked() && capture.is_none();
        if capture.is_some() { cancel = ui.button("Cancelar selección de tecla").clicked(); }
    });
    if cancel { capture = None; }
    else if start { capture = Some(PttCapture::default()); }
    else if let Some(selection) = capture.as_mut() {
        if crate::platform::foreground_is_current_process() {
            let keys: Vec<_> = (1..=254).filter(|key|crate::platform::key_down(*key)).collect();
            if let Some(chosen) = selection.next(&keys) { *key = chosen as i64; capture = None; }
        }
        ui.ctx().request_repaint_after(Duration::from_millis(20));
    }
    if capture.is_some() { ui.label("Suelta las teclas y pulsa la que quieras registrar (también botones del ratón)."); }
    ui.small("Una tecla física detectada por Windows; los atajos reservados, el escritorio seguro y algunas teclas de firmware pueden no llegar a la aplicación. El micrófono debe estar activo y el canal debe permitir hablar.");
    ui.ctx().data_mut(|data| { if let Some(capture)=capture { data.insert_temp(id,capture); } else { data.remove::<PttCapture>(id); } });
}
fn call_button_height(ui: &egui::Ui) -> f32 {
    ui.spacing()
        .interact_size
        .y
        .max(
            ui.text_style_height(&egui::TextStyle::Button)
                + 2. * ui.spacing().button_padding.y
                + 1.,
        )
        .max(32.)
}
fn call_background(base: Color32) -> Color32 {
    let [r, g, b, a] = base.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r / 2, g / 2, b / 2, a)
}
fn call_luminance(color: Color32) -> f64 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    let linear = |value: u8| {
        let value = value as f64 / 255.;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}
fn call_contrast(a: Color32, b: Color32) -> f64 {
    let a = call_luminance(a);
    let b = call_luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn call_ink(background: Color32) -> Color32 {
    if call_contrast(background, Color32::WHITE) >= call_contrast(background, Color32::BLACK) {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}
fn voice_ring_outline(background: Color32, green: Color32) -> Option<Color32> {
    (call_contrast(background, green) < 3.).then(|| call_ink(background))
}
#[cfg(test)]
mod tests {
    use super::*;
    include!("voice/invitation_tests.rs");
    #[test]
    fn call_panel_follows_private_conversation_or_call_guild_without_mutating_the_call() {
        let mut state=AppSnapshot{voice_connected:true,call_channel_id:"200".into(),call_instance_id:7,selected_channel_id:"200".into(),..Default::default()};
        assert!(call_panel_visible(&state));state.selected_channel_id="201".into();assert!(!call_panel_visible(&state));
        state.selected_guild_id="500".into();state.selected_channel_id="200".into();assert!(!call_panel_visible(&state));
        state.call_guild_id="500".into();assert!(call_panel_visible(&state));state.selected_channel_id="501".into();assert!(call_panel_visible(&state));
        state.selected_guild_id="600".into();assert!(!call_panel_visible(&state));state.selected_guild_id.clear();assert!(!call_panel_visible(&state));
        assert!(state.voice_connected);assert_eq!(state.call_channel_id,"200");assert_eq!(state.call_instance_id,7);
        state.voice_connected=false;state.voice_connecting=true;state.selected_guild_id="500".into();assert!(call_panel_visible(&state));
        state.call_channel_id.clear();assert!(!call_panel_visible(&state));
        assert_eq!(CallParticipant::default().volume_percent,100.);
        assert_eq!(serde_json::from_value::<CallParticipant>(json!({"User":{"Id":"300"}})).unwrap().volume_percent,100.);
    }
    #[test]
    fn participant_context_menu_opens_only_on_avatar_and_routes_profile_to_that_peer() {
        for camera in [false,true] {
            let (mut app,_,mut commands)=super::super::tests::harness();let ctx=app.ctx.clone();ctx.style_mut(|style|style.animation_time=0.);
            let texture=ctx.load_texture("offline-context-camera",egui::ColorImage::filled([2,1],Color32::GREEN),egui::TextureOptions::NEAREST);app.video_textures.insert(10,texture);
            let state=AppSnapshot{current_user:Some(Person{id:"100".into(),..Default::default()}),voice_connected:true,call_channel_id:"200".into(),call_instance_id:7,
                call_participants:vec![CallParticipant{user:Person{id:"300".into(),name:"Selected peer".into(),..Default::default()},self_video:camera,..Default::default()}],
                call_videos:if camera {vec![CallVideo{id:10,user_id:"300".into(),kind:"camera".into(),active:true,view_requested:true,..Default::default()}]}else{vec![]},..Default::default()};
            let scope="account:100:call:200:7";
            let frame=|app:&mut NotDiscordUi,events|ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(800.,700.))),events,..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|app.draw_participant_tiles(ui,&state,Color32::WHITE,180.,false));});
            let mut output=frame(&mut app,vec![]);for _ in 0..3 {output=frame(&mut app,vec![]);}
            let avatar=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new(("participant-avatar",scope,"300"))));
            if camera {assert!(avatar.is_none());}
            let point=avatar.map(|rect|rect.center()).unwrap_or(egui::pos2(90.,70.));
            for pressed in [true,false] {frame(&mut app,vec![egui::Event::PointerMoved(point),egui::Event::PointerButton{pos:point,button:egui::PointerButton::Secondary,pressed,modifiers:egui::Modifiers::NONE}]);}
            for _ in 0..3 {output=frame(&mut app,vec![]);}
            let text_point=|label:&str|output.shapes.iter().find_map(|shape|if let egui::Shape::Text(text)=&shape.shape {(text.galley.text()==label).then_some(text.pos+text.galley.size()/2.)}else{None});
            if camera {assert!(text_point("Ver perfil").is_none());assert!(commands.try_recv().is_err());continue;}
            for label in ["Enviar mensaje","Abrir conversación","Ver perfil","Llamar"] {assert!(text_point(label).is_some(),"Missing {label}");}
            assert!(ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new(("participant-volume-slider","300")))).is_some());
            let point=text_point("Ver perfil").unwrap();
            for pressed in [true,false] {frame(&mut app,vec![egui::Event::PointerMoved(point),egui::Event::PointerButton{pos:point,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
            let action=commands.try_recv().unwrap();assert_eq!((action.kind.as_str(),action.id.as_str()),("profile","300"));assert!(commands.try_recv().is_err());
        }
    }
    #[test]
    fn own_and_peer_volume_menus_apply_zero_to_the_correct_audio_target_without_loopback() {
        for local in [false,true] {
            let (mut app,_,mut commands)=super::super::tests::harness();let ctx=app.ctx.clone();
            let id=if local {"100"} else {"300"};
            let participant=CallParticipant {user:Person{id:id.into(),name:"Offline audio target".into(),..Default::default()},is_self:local,volume_percent:125.,..Default::default()};
            let state=AppSnapshot{current_user:Some(Person{id:"100".into(),..Default::default()}),voice_connected:true,call_channel_id:"200".into(),call_instance_id:7,call_participants:vec![participant.clone()],..Default::default()};
            let frame=|app:&mut NotDiscordUi,events|ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(700.,500.))),events,..Default::default()},|ctx| {
                egui::CentralPanel::default().show(ctx,|ui|app.draw_call_participant_menu(ui,&participant,&state,"200",7,false));
            });
            frame(&mut app,vec![]);frame(&mut app,vec![]);
            let slider=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new(("participant-volume-slider",id)))).unwrap();
            let point=egui::pos2(slider.left()+0.1,slider.center().y);
            for pressed in [true,false] {frame(&mut app,vec![egui::Event::PointerMoved(point),egui::Event::PointerButton{pos:point,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
            let actions=std::iter::from_fn(||commands.try_recv().ok()).collect::<Vec<_>>();
            assert!(!actions.is_empty());
            for action in actions {
                assert_eq!(action.kind,if local {"participant-input-volume"} else {"participant-volume"});
                assert_eq!(action.id,id);assert_eq!(action.channel_id,"200");assert_eq!(action.text,"0");
                assert_eq!(serde_json::from_str::<Value>(&action.extra).unwrap()["voiceAttempt"],7);
            }
        }
    }
    #[test]
    fn call_video_expands_zooms_pans_and_resets_when_the_source_ends_without_extra_textures() {
        let (mut app,_,mut commands)=super::super::tests::harness();let ctx=app.ctx.clone();
        let texture=ctx.load_texture("offline-call-expand",egui::ColorImage::filled([320,180],Color32::GREEN),egui::TextureOptions::NEAREST);
        let texture_id=texture.id();app.video_textures.insert(99,texture);
        let mut state=AppSnapshot {call_channel_id:"200".into(),call_instance_id:7,voice_connected:true,
            call_videos:vec![CallVideo{id:99,user_id:"300".into(),kind:"screen".into(),active:true,view_requested:true,status:"playing".into(),..Default::default()}],
            call_participants:vec![CallParticipant{user:Person{id:"300".into(),name:"Synthetic peer".into(),..Default::default()},screen_sharing:true,..Default::default()}],..Default::default()};
        let frame=|app:&mut NotDiscordUi,state:&AppSnapshot,events|ctx.run(egui::RawInput {
            screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(900.,650.))),events,..Default::default()
        },|ctx| {egui::CentralPanel::default().show(ctx,|ui|app.draw_call_in_height(ui,state,400.));});
        let mut output=frame(&mut app,&state,vec![]);for _ in 0..3 {output=frame(&mut app,&state,vec![]);}
        let point=output.shapes.iter().find_map(|shape|match &shape.shape {
            egui::Shape::Rect(rect) if rect.brush.as_ref().is_some_and(|brush|brush.fill_texture_id==texture_id)=>Some(rect.rect.center()),_=>None
        }).expect("Video is clickable");
        for pressed in [true,false] {frame(&mut app,&state,vec![egui::Event::PointerMoved(point),egui::Event::PointerButton {pos:point,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
        assert_eq!(commands.try_recv().unwrap().kind,"video-quality");
        frame(&mut app,&state,vec![]);
        let canvas=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new("call-expanded-canvas"))).unwrap();
        frame(&mut app,&state,vec![egui::Event::PointerMoved(canvas.center()),egui::Event::MouseWheel {unit:egui::MouseWheelUnit::Point,delta:egui::vec2(0.,700.),modifiers:egui::Modifiers::NONE}]);
        let expanded=ctx.data(|data|data.get_temp::<CallExpansion>(egui::Id::new("call-expanded-video"))).unwrap();assert!(expanded.zoom>1.);
        let origin=canvas.center();
        frame(&mut app,&state,vec![egui::Event::PointerMoved(origin),egui::Event::PointerButton {pos:origin,button:egui::PointerButton::Primary,pressed:true,modifiers:egui::Modifiers::NONE}]);
        frame(&mut app,&state,vec![egui::Event::PointerMoved(origin+egui::vec2(70.,40.))]);
        frame(&mut app,&state,vec![egui::Event::PointerButton {pos:origin+egui::vec2(70.,40.),button:egui::PointerButton::Primary,pressed:false,modifiers:egui::Modifiers::NONE}]);
        let expanded=ctx.data(|data|data.get_temp::<CallExpansion>(egui::Id::new("call-expanded-video"))).unwrap();assert!(expanded.pan.length()>1.);
        assert_eq!(app.video_textures.len(),1);assert!(commands.try_recv().is_err(),"Zoom is local, with no per-frame IPC or capture");
        for pressed in [true,false] {frame(&mut app,&state,vec![egui::Event::PointerMoved(canvas.center()),
            egui::Event::PointerButton {pos:canvas.center(),button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
        assert!(ctx.data(|data|data.get_temp::<CallExpansion>(egui::Id::new("call-expanded-video"))).is_none(),"a click collapses, while the preceding drag preserved the expansion");
        assert_eq!(commands.try_recv().unwrap().text,"false");
        ctx.data_mut(|data|data.insert_temp(egui::Id::new("call-expanded-video"),expanded));
        state.call_videos.clear();prune_expanded_video(&ctx,&state);
        assert!(ctx.data(|data|data.get_temp::<CallExpansion>(egui::Id::new("call-expanded-video"))).is_none());
        frame(&mut app,&state,vec![]);
        assert!(commands.try_recv().is_err(),"Drawing a snapshot cannot tear down reception");
    }
    #[test]
    fn ptt_capture_waits_for_opening_click_release_and_accepts_all_key_families() {
        let mut capture=PttCapture::default();
        assert_eq!(capture.next(&[1]),None);
        assert_eq!(capture.next(&[]),None);
        assert_eq!(capture.next(&[0x11,0xa3]),Some(0xa3));
        for key in [1,2,4,5,6,0x1b,0x20,0x41,0x7b,0xad,0xfe] {
            let mut capture=PttCapture{released:true};
            assert_eq!(capture.next(&[key]),Some(key));
            assert!(!ptt_key_name(key).is_empty());
        }
    }
    #[test]
    fn media_settings_show_all_sources_and_never_open_hardware_without_selection() {
        let (mut app,_,mut actions)=super::super::tests::harness();
        app.devices=json!({"input":[],"output":[],"cameras":[{"id":"cam-one","name":"Synthetic camera"}],"sources":[{"id":"window:1","name":"Synthetic window","type":"window"}],"states":{"input":{"state":"empty"},"output":{"state":"empty"},"cameras":{"state":"ready"},"sources":{"state":"ready"}}});
        let state=AppSnapshot::default(); let ctx=app.ctx.clone();
        for _ in 0..2 { let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1000.,950.))),..Default::default()},|ctx|app.draw_media_settings(ctx,&state)); }
        let sent:Vec<_>=std::iter::from_fn(||actions.try_recv().ok()).collect();
        assert!(!sent.iter().any(|action|matches!(action.kind.as_str(),"start-camera-preview"|"start-screen-preview"|"test-mic"|"start-camera"|"start-share")));
        assert!(app.ctx.data(|data|data.get_temp::<(String,String)>(egui::Id::new("selected-media-preview"))).is_none());
    }

    fn audio_settings_frame(app: &mut NotDiscordUi, state: &AppSnapshot, size: egui::Vec2, events: Vec<egui::Event>) {
        let ctx = app.ctx.clone();
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            events,
            ..Default::default()
        }, |ctx| {
            super::super::autoscroll::begin_frame(ctx);
            app.dismiss_outside_overlays(ctx);
            super::super::input_ownership::begin(app, ctx, state);
            app.draw_modal_barrier(ctx);
            app.draw_shell(ctx, state);
            app.draw_overlay_surfaces(ctx, state);
            super::super::autoscroll::end_frame(ctx);
        });
    }

    fn audio_settings_click(app: &mut NotDiscordUi, state: &AppSnapshot, size: egui::Vec2, pos: egui::Pos2, button: egui::PointerButton) {
        for pressed in [true, false] {
            audio_settings_frame(app, state, size, vec![egui::Event::PointerMoved(pos), egui::Event::PointerButton {
                pos, button, pressed, modifiers: egui::Modifiers::NONE,
            }]);
        }
        audio_settings_frame(app, state, size, Vec::new());
    }

    fn audio_settings_rect(app: &NotDiscordUi, key: impl std::hash::Hash) -> egui::Rect {
        app.ctx.data(|data| data.get_temp(egui::Id::new(key))).unwrap()
    }

    #[test]
    fn footer_audio_options_and_secondary_click_keep_primary_mute_and_deafen_in_both_layouts() {
        for desktop in [false, true] {
            let (mut app, _, mut actions) = super::super::tests::harness();
            app.prefs.discord_layout = desktop;
            app.prefs.compact = true;
            app.ctx.style_mut(|style| style.animation_time = 0.);
            let state = super::super::tests::signed_in("100");
            let size = egui::vec2(1024., 710.);
            for _ in 0..3 { audio_settings_frame(&mut app, &state, size, Vec::new()); }
            for (action, key, via_chevron) in [("toggle-mute", "InputId", true), ("toggle-deafen", "OutputId", false)] {
                let [toggle, options] = app.ctx.data(|data| data.get_temp::<[egui::Rect; 2]>(egui::Id::new(("account-audio-buttons", action)))).unwrap();
                let footer = audio_settings_rect(&app, "left-footer-rect");
                assert!(footer.contains_rect(toggle) && footer.contains_rect(options) && toggle.right() <= options.left());
                audio_settings_click(&mut app, &state, size, toggle.center(), egui::PointerButton::Primary);
                assert!(app.dialog.is_none());
                assert!(std::iter::from_fn(|| actions.try_recv().ok()).any(|sent| sent.kind == action));
                let (pos, button) = if via_chevron { (options.center(), egui::PointerButton::Primary) }
                    else { (toggle.center(), egui::PointerButton::Secondary) };
                audio_settings_click(&mut app, &state, size, pos, button);
                assert!(matches!(app.dialog, Some(Dialog::Media)));
                assert_eq!(app.ctx.data(|data| data.get_temp::<String>(egui::Id::new("media-device-focus"))).as_deref(), Some(key));
                let emitted: Vec<_> = std::iter::from_fn(|| actions.try_recv().ok()).map(|action| action.kind).collect();
                assert_eq!(emitted.iter().filter(|kind| *kind == "media-settings").count(), 1);
                assert!(!emitted.iter().any(|kind| kind == action));
                let [cancel, _] = app.ctx.data(|data| data.get_temp::<[egui::Rect; 2]>(egui::Id::new("media-settings-buttons"))).unwrap();
                audio_settings_click(&mut app, &state, size, cancel.center(), egui::PointerButton::Primary);
                assert!(app.dialog.is_none());
                while actions.try_recv().is_ok() {}
            }
        }
    }

    #[test]
    fn voice_settings_shortcut_edits_a_device_and_volume_through_the_modal_in_a_compact_window() {
        let (mut app, _, mut actions) = super::super::tests::harness();
        app.prefs.discord_layout = true;
        app.ctx.style_mut(|style| style.animation_time = 0.);
        app.media_settings = json!({"InputId":"default","OutputId":"default","InputVolume":100,"OutputVolume":100});
        app.devices = json!({"input":[{"id":"mic-fixture","name":"Micrófono sintético"}],"output":[],"states":{"input":{"state":"ready"},"output":{"state":"empty"}}});
        let state = super::super::tests::signed_in("100");
        let wide = egui::vec2(1080., 760.);
        for _ in 0..3 { audio_settings_frame(&mut app, &state, wide, Vec::new()); }
        let gear = audio_settings_rect(&app, "account-settings-button");
        audio_settings_click(&mut app, &state, wide, gear.center(), egui::PointerButton::Primary);
        assert!(matches!(app.dialog, Some(Dialog::Settings)));
        let voice = audio_settings_rect(&app, "settings-voice-shortcut");
        audio_settings_click(&mut app, &state, wide, voice.center(), egui::PointerButton::Primary);
        assert!(matches!(app.dialog, Some(Dialog::Media)));

        let compact = egui::vec2(465., 560.);
        for _ in 0..3 { audio_settings_frame(&mut app, &state, compact, Vec::new()); }
        let combo = audio_settings_rect(&app, ("media-device-rect", "InputId"));
        audio_settings_click(&mut app, &state, compact, combo.center(), egui::PointerButton::Primary);
        let option = audio_settings_rect(&app, ("media-device-option", "InputId", "mic-fixture"));
        audio_settings_click(&mut app, &state, compact, option.center(), egui::PointerButton::Primary);
        assert_eq!(app.media_editor.as_ref().unwrap().draft["InputId"], "mic-fixture");
        let volume = audio_settings_rect(&app, ("media-slider-rect", "InputVolume"));
        audio_settings_click(&mut app, &state, compact, volume.left_center() + egui::vec2(14., 0.), egui::PointerButton::Primary);
        let edited = app.media_editor.as_ref().unwrap().draft.clone();
        assert_ne!(edited["InputVolume"], 100);
        assert_eq!(app.media_settings["InputVolume"], 100);
        assert!(!std::iter::from_fn(|| actions.try_recv().ok()).any(|action| action.kind == "save-media-settings"));

        let [cancel, save] = app.ctx.data(|data| data.get_temp::<[egui::Rect; 2]>(egui::Id::new("media-settings-buttons"))).unwrap();
        let viewport = egui::Rect::from_min_size(egui::Pos2::ZERO, compact);
        assert!(viewport.contains_rect(save) && viewport.contains_rect(cancel));
        audio_settings_click(&mut app, &state, compact, save.center(), egui::PointerButton::Primary);
        let saved = std::iter::from_fn(|| actions.try_recv().ok()).find(|action| action.kind == "save-media-settings").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&saved.text).unwrap(), edited);
        assert!(matches!(app.dialog, Some(Dialog::Media)));
        app.data_update("media-settings-result", json!({"request":"outdated-request","ok":true}));
        assert_eq!(app.media_editor.as_ref().unwrap().pending.as_deref(), Some(saved.id.as_str()));
        app.data_update("media-settings-result", json!({"request":saved.id,"ok":false,"error":"Error sintético de escritura"}));
        assert!(app.media_editor.as_ref().unwrap().pending.is_none());
        assert_eq!(app.dialog_error, "Error sintético de escritura");
        assert_eq!(app.media_editor.as_ref().unwrap().draft, edited);

        audio_settings_frame(&mut app, &state, compact, vec![egui::Event::Key {
            key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE,
        }]);
        assert!(matches!(app.dialog, Some(Dialog::Settings)));
        assert!(app.settings_backup.is_some() && app.media_editor.is_none());
        assert_eq!(app.media_settings["InputId"], "default");
        assert!(!std::iter::from_fn(|| actions.try_recv().ok()).any(|action| action.kind == "save-media-settings"));
    }
    #[test]
    fn source_and_camera_previews_are_clipped_and_do_not_cover_lists_or_footer() {
        for kind in ["screen", "camera"] {
            for (pixels, scale) in [(egui::vec2(1360., 860.), 1.), (egui::vec2(2000., 1400.), 2.), (egui::vec2(700., 1100.), 1.5)] {
                let (mut app, _, mut actions) = super::super::tests::harness();
                let ctx = app.ctx.clone();ctx.set_pixels_per_point(scale);
                let sources = (0..50).map(|index|serde_json::json!({
                    "id":format!("source-{index}"),"name":format!("Fuente {index} · {}", "Un título de ventana muy largo que no debe invadir la vista previa ".repeat(4)),"type":"window"
                })).collect();
                let texture = ctx.load_texture("synthetic-portrait-selection",egui::ColorImage::filled([20,40],Color32::GREEN),egui::TextureOptions::NEAREST);
                let texture_id = texture.id();app.video_textures.insert(99,texture);
                let state = install_test_picker(&mut app, kind, sources);
                let frame = |app:&mut NotDiscordUi|ctx.run(egui::RawInput {
                    screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,pixels/scale)),..Default::default()
                },|ctx| {if kind=="screen" {app.draw_source_selector(ctx,&state);} else {app.draw_camera_selector(ctx,&state,false);} });
                for _ in 0..3 {frame(&mut app);}
                let output=frame(&mut app);
                let (list,preview)=ctx.data(|data|data.get_temp::<(egui::Rect,egui::Rect)>(egui::Id::new(("media-source-layout",kind)))).unwrap();
                assert!(!list.intersects(preview),"{kind} scale={scale}: list={list:?}, preview={preview:?}");
                let clips:Vec<_>=output.shapes.iter().filter_map(|shape|match &shape.shape {
                    egui::Shape::Mesh(mesh) if mesh.texture_id==texture_id =>Some(shape.clip_rect),_=>None
                }).collect();
                assert!(!clips.is_empty(),"selected preview must actually paint its synthetic texture");
                for clip in clips {assert!(preview.expand(0.01).contains_rect(clip),"texture clip escaped preview: {clip:?}, {preview:?}");}
                let footer=if kind=="screen" {"Compartir la fuente seleccionada"} else {"Encender la cámara seleccionada"};
                let footer_y=output.shapes.iter().find_map(|shape|match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text==footer=>Some(text.pos.y),_=>None
                }).expect("selection footer remains painted");
                assert!(footer_y>=list.bottom().max(preview.bottom()),"footer overlaps selection content");
                assert!(actions.try_recv().is_err(),"drawing a synthetic selection must not start capture or a call");
            }
        }
    }

    #[test]
    fn a_visible_preview_does_not_intercept_selecting_another_source() {
        for kind in ["screen","camera"] {
            let (mut app, _, mut actions)=super::super::tests::harness();let ctx=app.ctx.clone();
            let sources = (0..3).map(|index|serde_json::json!({
                "id":format!("source-{index}"),"name":format!("Fuente {index}"),"type":"window"
            })).collect();
            let texture=ctx.load_texture("selected-preview-click-test",egui::ColorImage::filled([32,18],Color32::GREEN),egui::TextureOptions::NEAREST);
            app.video_textures.insert(99,texture);
            let state = install_test_picker(&mut app, kind, sources);
            let frame=|app:&mut NotDiscordUi,events|ctx.run(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1360.,860.))),events,..Default::default()},|ctx| {
                if kind=="screen" {app.draw_source_selector(ctx,&state);} else {app.draw_camera_selector(ctx,&state,false);}
            });
            for _ in 0..3 {frame(&mut app,vec![]);}
            let output=frame(&mut app,vec![]);
            let point=output.shapes.iter().find_map(|shape|match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text.ends_with("Fuente 1")=>Some(text.pos+text.galley.size()/2.),_=>None
            }).unwrap();
            for pressed in [true,false] {
                frame(&mut app,vec![egui::Event::PointerMoved(point),egui::Event::PointerButton {pos:point,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);
            }
            assert_eq!(app.call_picker_choice.as_deref(),Some("source-1"));
            let action=actions.try_recv().expect("selection requests exactly its preview");
            assert_eq!(action.kind,"call-source-preview");
            assert_eq!(action.id,"source-1");assert!(actions.try_recv().is_err());
            let picker = state.call_source_picker.as_ref().unwrap();
            assert_eq!(serde_json::from_str::<CallSourceScope>(&action.extra).unwrap(), picker.scope);
            let output = frame(&mut app, vec![]);
            let confirm = if kind=="screen" { "Compartir la fuente seleccionada" } else { "Encender la cámara seleccionada" };
            let point = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == confirm => Some(text.pos + text.galley.size()/2.),
                _ => None,
            }).expect("confirm button remains visible");
            for pressed in [true, false] {
                frame(&mut app, vec![egui::Event::PointerMoved(point), egui::Event::PointerButton {
                    pos:point, button:egui::PointerButton::Primary, pressed, modifiers:egui::Modifiers::NONE,
                }]);
            }
            let action = actions.try_recv().expect("confirmation sends exactly one capture command");
            assert_eq!(action.kind, if kind=="screen" { "start-share" } else { "start-camera" });
            assert_eq!(action.id, "source-1");
            assert_eq!(serde_json::from_str::<CallSourceScope>(&action.extra).unwrap(), picker.scope);
            assert!(actions.try_recv().is_err());
        }
    }
    fn install_test_picker(app: &mut NotDiscordUi, kind: &str, sources: Vec<Value>) -> AppSnapshot {
        let mut state = super::super::tests::call_picker_snapshot(
            if kind == "screen" { CallSourceKind::Screen } else { CallSourceKind::Camera },
            1, CallSourceInventory::Ready(sources.into()),
        );
        state.call_source_picker.as_mut().unwrap().preview_token = Some(2);
        state.call_videos.push(CallVideo { id:99, kind:kind.into(), source_id:"source-0".into(),
            preview:true, preview_token:Some(2), status:"ready".into(), ..Default::default() });
        app.state = state.clone();
        app.sync_call_source_picker();
        app.call_picker_choice = Some("source-0".into());
        state
    }
    #[test]
    fn source_picker_statuses_can_be_cancelled_with_escape() {
        for (inventory, expected) in [
            (CallSourceInventory::Loading, "Buscando fuentes disponibles…"),
            (CallSourceInventory::Ready(Default::default()), "No se encontraron pantallas ni ventanas disponibles."),
            (CallSourceInventory::Denied, "El sistema o el canal denegó el acceso a estas fuentes."),
            (CallSourceInventory::Failed, "No se pudo obtener la lista de fuentes."),
        ] {
            let (mut app, _, mut actions) = super::super::tests::harness();
            let ctx = app.ctx.clone();
            ctx.set_pixels_per_point(1.5);
            let state = super::super::tests::call_picker_snapshot(CallSourceKind::Screen, 1, inventory);
            app.state = state.clone();
            app.sync_call_source_picker();
            let frame = |app: &mut NotDiscordUi, events| ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 320.))),
                events, ..Default::default()
            }, |ctx| { app.draw_source_selector(ctx, &state); });
            for _ in 0..3 { frame(&mut app, vec![]); }
            let output = frame(&mut app, vec![]);
            assert!(output.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.job.text.starts_with(expected))));
            assert!(actions.try_recv().is_err());
            frame(&mut app, vec![egui::Event::Key {
                key: egui::Key::Escape, physical_key: None, pressed: true,
                repeat: false, modifiers: egui::Modifiers::NONE,
            }]);
            let cancel = actions.try_recv().unwrap();
            assert_eq!(cancel.kind, "call-source-cancel");
            assert!(app.dialog.is_none());
            assert!(actions.try_recv().is_err());
        }
    }
    #[test]
    fn changing_selection_replaces_only_the_preview_and_closing_releases_it() {
        let (mut app, _, mut actions) = super::super::tests::harness();
        app.select_media_preview("camera", "camera-A");
        app.select_media_preview("camera", "camera-A");
        let action = actions.try_recv().unwrap();
        assert_eq!(
            (action.kind.as_str(), action.id.as_str()),
            ("start-camera-preview", "camera-A")
        );
        assert!(actions.try_recv().is_err());
        app.select_media_preview("screen", "window-B");
        assert_eq!(actions.try_recv().unwrap().kind, "stop-media-preview");
        let action = actions.try_recv().unwrap();
        assert_eq!(
            (action.kind.as_str(), action.id.as_str()),
            ("start-screen-preview", "window-B")
        );
        app.dialog = Some(Dialog::Media);
        app.check_selection_preview_closed();
        assert!(actions.try_recv().is_err());
        app.dialog = None;
        app.check_selection_preview_closed();
        assert_eq!(actions.try_recv().unwrap().kind, "stop-media-preview");
        app.check_selection_preview_closed();
        assert!(actions.try_recv().is_err());
    }
    #[test]
    fn participant_tile_replaces_avatar_and_restores_it_when_remote_screen_stops() {
        let (mut app, _, mut actions) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let texture = ctx.load_texture(
            "ui4-screen-fixture",
            egui::ColorImage::filled([2, 1], Color32::from_rgb(220, 80, 40)),
            egui::TextureOptions::NEAREST,
        );
        let texture_id = texture.id();
        app.video_textures.insert(7, texture);
        let mut state = AppSnapshot {
            voice_encryption_ready: true,
            call_participants: vec![CallParticipant {
                user: Person {
                    id: "42".into(),
                    name: "Screen owner".into(),
                    ..Default::default()
                },
                screen_sharing: true,
                ..Default::default()
            }],
            call_videos: vec![CallVideo {
                id: 7,
                user_id: "42".into(),
                kind: "screen".into(),
                active: true,
                view_requested: true,
                stream_key: "private:50:42".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let frame = |app: &mut NotDiscordUi, state: &AppSnapshot| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 500.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.draw_participant_tiles(ui, state, Color32::WHITE, 180., false)
                    });
                },
            )
        };
        let has_image = |output: &egui::FullOutput| {
            output.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => mesh.texture_id == texture_id,
                egui::Shape::Rect(rect) => rect
                    .brush
                    .as_ref()
                    .is_some_and(|brush| brush.fill_texture_id == texture_id),
                _ => false,
            })
        };
        frame(&mut app, &state);
        let output = frame(&mut app, &state);
        assert!(has_image(&output));
        assert_eq!(output.shapes.iter().filter(|shape|matches!(&shape.shape,egui::Shape::Text(text) if text.galley.job.text=="Screen owner")).count(),1);
        assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(text) if text.galley.job.text=="Pantalla · Dejar de ver")));
        state.call_videos[0].active = false;
        state.call_videos[0].status = "paused".into();
        let output = frame(&mut app, &state);
        assert!(!has_image(&output));
        assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(text) if text.galley.job.text=="Pantalla · Dejar de ver")),
            "A paused decoder keeps the viewer's explicit choice");
        state.call_videos[0].active = true;
        // Only a known announcement retires a source; absence is not a withdrawal.
        state.call_participants[0].screen_announcement_known = true;
        state.call_participants[0].screen_sharing = false;
        let output = frame(&mut app, &state);
        assert!(!has_image(&output));
        state.call_videos[0].kind = "camera".into();
        state.call_videos[0].preview = true;
        let output = frame(&mut app, &state);
        assert!(!has_image(&output));
        assert!(actions.try_recv().is_err(),"source retirement opens no device, begins no view and tears nothing down from a draw");
    }
    #[test]
    fn speaking_peer_stroke_is_visible_on_video_tiles_and_expanded_video() {
        let (mut app, _, mut actions) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let texture = ctx.load_texture(
            "speaking-video",
            egui::ColorImage::filled([8, 4], Color32::DARK_GRAY),
            egui::TextureOptions::NEAREST,
        );
        app.video_textures.insert(7, texture);
        let mut state = AppSnapshot {
            signed_in: true,
            current_user: Some(Person { id: "100".into(), ..Default::default() }),
            voice_connected: true,
            voice_encryption_ready: true,
            call_channel_id: "200".into(),
            call_instance_id: 42,
            call_participants: vec![CallParticipant {
                user: Person { id: "300".into(), name: "Synthetic peer".into(), ..Default::default() },
                speaking: true,
                ..Default::default()
            }],
            call_videos: vec![CallVideo {
                id: 7,
                user_id: "300".into(),
                active: true,
                view_requested: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let frame = |app: &mut NotDiscordUi, state: &AppSnapshot, expanded| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(750., 500.))),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if expanded {
                            assert!(app.draw_expanded_call_video(ui, state, Color32::WHITE, 200.));
                        } else {
                            app.draw_participant_tiles(ui, state, Color32::WHITE, 180., false);
                        }
                    });
                },
            )
        };
        for kind in ["camera", "screen"] {
            state.call_videos[0].kind = kind.into();
            ctx.data_mut(|data| data.insert_temp(egui::Id::new("call-expanded-video"), CallExpansion {
                scope: "account:100:call:200:42".into(),
                id: 7,
                zoom: 1.,
                pan: egui::Vec2::ZERO,
            }));
            for expanded in [false, true] {
                for muted in [false, true] {
                    state.call_participants[0].self_mute = muted;
                    frame(&mut app, &state, expanded);
                    let output = frame(&mut app, &state, expanded);
                    let strokes: Vec<_> = output.shapes.iter().filter_map(|clipped| match &clipped.shape {
                        egui::Shape::Rect(rect) if rect.stroke == speaking_stroke() => Some((rect.rect, clipped.clip_rect)),
                        _ => None,
                    }).collect();
                    assert_eq!(strokes.len(), if muted {0} else {1}, "speaking border for {kind} (expanded: {expanded})");
                    assert!(strokes.iter().all(|(rect, clip)| clip.contains_rect(*rect)));
                }
            }
        }
        assert!(actions.try_recv().is_err());
    }
    #[test]
    fn participant_camera_and_screen_have_separate_stacked_toggles_and_restore_avatar() {
        let (mut app, _, mut actions) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        ctx.style_mut(|style| style.animation_time = 0.);
        let mut texture_ids = Vec::new();
        for id in [7, 8] {
            let texture = ctx.load_texture(
                format!("media-toggle-{id}"),
                egui::ColorImage::filled([2, 1], Color32::from_rgb(id * 20, 70, 120)),
                egui::TextureOptions::NEAREST,
            );
            texture_ids.push(texture.id());
            app.video_textures.insert(id as u64, texture);
        }
        let state = AppSnapshot {
            current_user: Some(Person {
                id: "100".into(),
                ..Default::default()
            }),
            call_channel_id: "50".into(),
            call_instance_id: 17,
            voice_connected: true,
            voice_encryption_ready: true,
            call_participants: vec![CallParticipant {
                user: Person {
                    id: "42".into(),
                    name: "Camera and screen owner".into(),
                    ..Default::default()
                },
                self_video: true,
                screen_sharing: true,
                ..Default::default()
            }],
            call_videos: vec![
                CallVideo {
                    id: 7,
                    user_id: "42".into(),
                    kind: "camera".into(),
                    active: true,
                    view_requested: true,
                    ..Default::default()
                },
                CallVideo {
                    id: 8,
                    user_id: "42".into(),
                    kind: "screen".into(),
                    stream_key: "private:50:42".into(),
                    active: true,
                    view_requested: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let scope = "account:100:call:50:17";
        let frame = |app: &mut NotDiscordUi, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 600.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.draw_participant_tiles(ui, &state, Color32::WHITE, 180., false)
                    });
                },
            )
        };
        let has_texture = |output: &egui::FullOutput, id| {
            output.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => mesh.texture_id == id,
                egui::Shape::Rect(rect) => rect
                    .brush
                    .as_ref()
                    .is_some_and(|brush| brush.fill_texture_id == id),
                _ => false,
            })
        };
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        let initial = frame(&mut app, vec![]);
        assert!(!has_texture(&initial, texture_ids[0]));
        assert!(has_texture(&initial, texture_ids[1]));
        assert!(
            actions.try_recv().is_err(),
            "Rendering must not join a call or start viewing"
        );
        let button = |kind: &str| {
            ctx.data(|data| {
                data.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::new((
                    "participant-media-button",
                    scope,
                    "42",
                    kind,
                )))
            })
            .unwrap()
        };
        let (camera, camera_clip) = button("camera");
        let (screen, screen_clip) = button("screen");
        assert!(camera_clip.contains_rect(camera) && screen_clip.contains_rect(screen));
        assert!(camera.top() >= screen.bottom());
        assert!((camera.left() - screen.left()).abs() < 0.5);
        let click = |app: &mut NotDiscordUi, kind: &str| {
            let position = button(kind).0.center();
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        egui::Event::PointerMoved(position),
                        egui::Event::PointerButton {
                            pos: position,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            frame(app, vec![])
        };
        let camera_frame = click(&mut app, "camera");
        assert!(has_texture(&camera_frame, texture_ids[0]));
        assert!(!has_texture(&camera_frame, texture_ids[1]));
        let commands = std::iter::from_fn(|| actions.try_recv().ok()).collect::<Vec<_>>();
        assert_eq!(commands.len(), 2);
        for (action, kind, visible) in [
            (&commands[0], "screen", false),
            (&commands[1], "camera", true),
        ] {
            assert_eq!(
                (
                    action.kind.as_str(),
                    action.id.as_str(),
                    action.channel_id.as_str(),
                    action.text.as_str()
                ),
                ("view-incoming-media", "42", "50", kind)
            );
            let extra: Value = serde_json::from_str(&action.extra).unwrap();
            assert_eq!(extra["voiceAttempt"], 17);
            assert_eq!(extra["visible"], visible);
        }
        let avatar = click(&mut app, "camera");
        assert!(texture_ids.iter().all(|id| !has_texture(&avatar, *id)));
        let hidden = actions.try_recv().unwrap();
        assert_eq!(hidden.text, "camera");
        assert_eq!(
            serde_json::from_str::<Value>(&hidden.extra).unwrap()["visible"],
            false
        );
        let screen_frame = click(&mut app, "screen");
        assert!(!has_texture(&screen_frame, texture_ids[0]));
        assert!(has_texture(&screen_frame, texture_ids[1]));
        actions.try_recv().unwrap();
        let avatar = click(&mut app, "screen");
        assert!(texture_ids.iter().all(|id| !has_texture(&avatar, *id)));
        assert_eq!(
            serde_json::from_str::<Value>(&actions.try_recv().unwrap().extra).unwrap()["visible"],
            false
        );
    }
    #[test]
    fn pending_local_sources_keep_both_controls_with_zero_or_one_preview() {
        for preview in [None,Some("screen"),Some("camera")] {
            for width in [700.,450.] {
                let (mut app,_,mut actions)=super::super::tests::harness();
                let ctx=app.ctx.clone();
                let local=Person {id:"100".into(),name:"Local pending camera and screen".into(),..Default::default()};
                let mut participants=vec![CallParticipant {
                    user:local.clone(),is_self:true,camera_preparing:true,screen_preparing:true,
                    camera_announcement_known:true,screen_announcement_known:true,
                    viewing:preview.unwrap_or("").into(),..Default::default()
                }];
                participants.extend((0..3).map(|index|CallParticipant {
                    user:Person {id:format!("30{index}"),name:format!("Peer {index}"),..Default::default()},
                    ..Default::default()
                }));
                let state=AppSnapshot {
                    current_user:Some(local),voice_connected:true,call_channel_id:"50".into(),
                    call_instance_id:17,camera_preparing:true,screen_preparing:true,
                    call_participants:participants,
                    call_videos:preview.into_iter().map(|kind|CallVideo {
                        id:7,user_id:"100".into(),kind:kind.into(),preview:true,local:true,
                        active:true,status:"ready".into(),..Default::default()
                    }).collect(),..Default::default()
                };
                let frame=|app:&mut NotDiscordUi|ctx.run(egui::RawInput {
                    screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(width,900.))),
                    ..Default::default()
                },|ctx| {egui::CentralPanel::default().show(ctx,|ui|app.draw_call_in_height(ui,&state,650.));});
                for _ in 0..4 {frame(&mut app);}
                let output=frame(&mut app);
                let button=|kind|ctx.data(|data|data.get_temp::<(egui::Rect,egui::Rect)>(egui::Id::new((
                    "participant-media-button","account:100:call:50:17","100",kind,
                )))).expect("both pending offers have a button without requiring two previews");
                let (screen,screen_clip)=button("screen");
                let (camera,camera_clip)=button("camera");
                // Tile and button widths are computed apart: allow sub-pixel rounding.
                assert!(screen_clip.expand(0.5).contains_rect(screen) && camera_clip.expand(0.5).contains_rect(camera),"preview={preview:?}, width={width}");
                assert!(camera.top()>=screen.bottom());
                for (kind,label) in [("screen","Pantalla"),("camera","Cámara")] {
                    let action=if preview==Some(kind) {"Ocultar vista previa"}else{"Mostrar vista previa"};
                    let expected=format!("{label} · {action}");
                    assert!(output.shapes.iter().any(|shape|matches!(&shape.shape,
                        egui::Shape::Text(text) if text.galley.job.text==expected)));
                }
                assert!(!state.call_participants[0].self_video && !state.call_participants[0].screen_sharing);
                assert!(actions.try_recv().is_err(),"rendering pending offers never starts capture or publication");
            }
        }
    }
    #[test]
    fn pending_local_choice_survives_preview_removal_and_navigation_and_can_hide_the_preview() {
        let (mut app,_,mut actions)=super::super::tests::harness();
        let ctx=app.ctx.clone();ctx.style_mut(|style|style.animation_time=0.);
        let local=Person {id:"100".into(),name:"Local pending sources".into(),..Default::default()};
        let mut state=AppSnapshot {
            current_user:Some(local.clone()),voice_connected:true,call_channel_id:"50".into(),
            selected_channel_id:"50".into(),call_instance_id:17,camera_preparing:true,screen_preparing:true,
            call_participants:vec![CallParticipant {user:local,is_self:true,camera_preparing:true,screen_preparing:true,
                camera_announcement_known:true,screen_announcement_known:true,viewing:"screen".into(),..Default::default()}],
            call_videos:vec![CallVideo {id:7,user_id:"100".into(),kind:"screen".into(),preview:true,local:true,
                active:true,status:"ready".into(),..Default::default()}],..Default::default()
        };
        let frame=|app:&mut NotDiscordUi,state:&AppSnapshot,events|ctx.run(egui::RawInput {
            screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(700.,700.))),events,..Default::default()
        },|ctx| {egui::CentralPanel::default().show(ctx,|ui| {
            if call_panel_visible(state) {app.draw_call_in_height(ui,state,600.);}
        });});
        let camera_button=||ctx.data(|data|data.get_temp::<(egui::Rect,egui::Rect)>(egui::Id::new((
            "participant-media-button","account:100:call:50:17","100","camera",
        )))).unwrap().0;
        for _ in 0..4 {frame(&mut app,&state,vec![]);}
        let position=camera_button().center();
        for pressed in [true,false] {frame(&mut app,&state,vec![egui::Event::PointerMoved(position),
            egui::Event::PointerButton {pos:position,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
        let sent=std::iter::from_fn(||actions.try_recv().ok()).collect::<Vec<_>>();
        assert_eq!(sent.len(),2);
        for (action,kind,visible) in [(&sent[0],"screen",false),(&sent[1],"camera",true)] {
            assert_eq!((action.kind.as_str(),action.id.as_str(),action.text.as_str()),("view-incoming-media","100",kind));
            assert_eq!(serde_json::from_str::<Value>(&action.extra).unwrap()["visible"],visible);
        }
        state.call_participants[0].viewing="camera".into();
        state.call_videos.clear();
        state.selected_channel_id="99".into();
        frame(&mut app,&state,vec![]);
        state.selected_channel_id="50".into();
        let returned=frame(&mut app,&state,vec![]);
        let selected=ctx.data(|data|data.get_temp::<HashMap<String,String>>(egui::Id::new("participant-media-selection")))
            .unwrap();
        assert_eq!(selected.get("account:100:call:50:17:100").map(String::as_str),Some("camera"));
        assert!(returned.shapes.iter().any(|shape|matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.job.text=="Cámara · Ocultar vista previa")));
        assert!(actions.try_recv().is_err(),"navigation snapshots preserve the offer and choice without issuing capture commands");
        state.call_videos=vec![CallVideo {id:8,user_id:"100".into(),kind:"camera".into(),preview:true,local:true,
            active:true,status:"ready".into(),..Default::default()}];
        for _ in 0..3 {frame(&mut app,&state,vec![]);}
        let position=camera_button().center();
        for pressed in [true,false] {frame(&mut app,&state,vec![egui::Event::PointerMoved(position),
            egui::Event::PointerButton {pos:position,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}]);}
        let hidden=actions.try_recv().unwrap();
        assert_eq!((hidden.kind.as_str(),hidden.text.as_str()),("view-incoming-media","camera"));
        assert_eq!(serde_json::from_str::<Value>(&hidden.extra).unwrap()["visible"],false);
        assert!(actions.try_recv().is_err(),"hiding a local preview does not cancel either publication offer");
    }
    #[test]
    fn incoming_participants_show_both_media_controls_without_joining_until_clicked() {
        for zoom in [1., 1.5] {
            let (mut app, _, mut actions) = super::super::tests::harness();
            let ctx = app.ctx.clone();
            app.prefs.zoom = zoom;
            app.theme.apply(&ctx, &app.prefs);
            ctx.style_mut(|style| style.animation_time = 0.);
            let person = Person {
                id: "42".into(),
                name: "Incoming participant with both camera and screen".into(),
                ..Default::default()
            };
            let state = AppSnapshot {
                signed_in: true,
                view: "chat".into(),
                selected_channel_id: "50".into(),
                selected_channel_kind: "group".into(),
                channel_access: ChannelAccess::private(),
                current_user: Some(Person {
                    id: "100".into(),
                    ..Default::default()
                }),
                incoming_calls: vec![IncomingCall {
                    channel_id: "50".into(),
                    channel_name: "Incoming group".into(),
                    instance_id: 88,
                    ringing: true,
                    caller: Some(person.clone()),
                    participants: vec![person.clone()],
                    call_participants: vec![CallParticipant {
                        user: person,
                        self_video: true,
                        screen_sharing: true,
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            };
            let frame = |app: &mut NotDiscordUi, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1360. / zoom, 860. / zoom),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.draw_shell(ctx, &state),
                )
            };
            for _ in 0..4 {
                frame(&mut app, vec![]);
            }
            let scope = "account:100:incoming:50:88";
            let button = |kind: &str| {
                ctx.data(|data| {
                    data.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::new((
                        "participant-media-button",
                        scope,
                        "42",
                        kind,
                    )))
                })
                .unwrap()
            };
            let camera = button("camera");
            let screen = button("screen");
            assert!(
                camera.1.contains_rect(camera.0),
                "Incoming camera clipped at zoom{zoom}: {camera:?}"
            );
            assert!(
                screen.1.contains_rect(screen.0),
                "Incoming screen clipped at zoom{zoom}: {screen:?}"
            );
            assert!(camera.0.top() >= screen.0.bottom());
            let before = std::iter::from_fn(|| actions.try_recv().ok()).collect::<Vec<_>>();
            assert!(
                !before.iter().any(|action| matches!(
                    action.kind.as_str(),
                    "join-call" | "view-incoming-media" | "watch-stream"
                )),
                "Incoming render must not join or capture"
            );
            for pressed in [true, false] {
                let pos = camera.0.center();
                frame(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
            let emitted = std::iter::from_fn(|| actions.try_recv().ok())
                .find(|action| action.kind == "view-incoming-media")
                .expect("Explicit incoming camera click emits join-and-view intent");
            assert_eq!(
                (
                    emitted.id.as_str(),
                    emitted.text.as_str(),
                    emitted.channel_id.as_str()
                ),
                ("42", "camera", "50")
            );
            let extra: Value = serde_json::from_str(&emitted.extra).unwrap();
            assert_eq!(extra["instanceId"], 88);
            assert_eq!(extra["visible"], true);
        }
    }
    #[test]
    fn explicit_media_survives_join_without_opening_paused_rtp_and_old_choices_are_pruned() {
        let (mut app, _, mut actions) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let mut ids = Vec::new();
        for id in [7, 8] {
            let texture = ctx.load_texture(
                format!("join-media-{id}"),
                egui::ColorImage::filled([2, 1], Color32::from_rgb(90, 70, 150)),
                egui::TextureOptions::NEAREST,
            );
            ids.push(texture.id());
            app.video_textures.insert(id, texture);
        }
        let mut state = AppSnapshot {
            current_user: Some(Person {
                id: "100".into(),
                ..Default::default()
            }),
            call_channel_id: "50".into(),
            call_instance_id: 17,
            voice_connected: true,
            voice_encryption_ready: true,
            call_participants: vec![CallParticipant {
                user: Person {
                    id: "42".into(),
                    name: "Media owner".into(),
                    ..Default::default()
                },
                self_video: true,
                screen_sharing: true,
                ..Default::default()
            }],
            call_videos: vec![
                CallVideo {
                    id: 7,
                    user_id: "42".into(),
                    kind: "camera".into(),
                    status: "paused".into(),
                    ..Default::default()
                },
                CallVideo {
                    id: 8,
                    user_id: "42".into(),
                    kind: "screen".into(),
                    status: "active".into(),
                    active: true,
                    view_requested: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        ctx.data_mut(|data| {
            let choices = data.get_temp_mut_or_default::<HashMap<String, String>>(egui::Id::new(
                "participant-media-selection",
            ));
            choices.insert("account:100:incoming:50:88:42".into(), "screen".into());
            choices.insert("account:old:call:50:17:42".into(), "camera".into());
            choices.insert("account:100:call:50:16:42".into(), "camera".into());
        });
        let frame = |app: &mut NotDiscordUi, state: &AppSnapshot| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(700., 600.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.draw_participant_tiles(ui, state, Color32::WHITE, 180., false)
                    });
                },
            )
        };
        let shown = |output: &egui::FullOutput, id| {
            output.shapes.iter().any(|shape| match &shape.shape {
                egui::Shape::Rect(rect) => rect
                    .brush
                    .as_ref()
                    .is_some_and(|brush| brush.fill_texture_id == id),
                egui::Shape::Mesh(mesh) => mesh.texture_id == id,
                _ => false,
            })
        };
        frame(&mut app, &state);
        let joined = frame(&mut app, &state);
        assert!(
            !shown(&joined, ids[0]),
            "An unsolicited paused camera RTP source cannot replace the avatar or selected screen"
        );
        assert!(
            shown(&joined, ids[1]),
            "The explicitly watched source seeds the tile after joining"
        );
        assert!(
            ctx.data_mut(|data| data
                .get_temp_mut_or_default::<HashMap<String, String>>(egui::Id::new(
                    "participant-media-selection"
                ))
                .is_empty()),
            "Choices from the previous account/incoming instance/voice attempt must be removed"
        );
        state.call_videos[1].active = false;
        state.call_videos[1].status = "paused".into();
        let hidden = frame(&mut app, &state);
        assert!(
            ids.iter().all(|id| !shown(&hidden, *id)),
            "A cancelled incoming intent must remain an avatar after join"
        );
        ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<HashMap<String, String>>(egui::Id::new(
                "participant-media-selection",
            ))
            .insert("account:100:call:50:17:42".into(), "avatar".into());
        });
        state.call_videos[1].active = true;
        let stale = frame(&mut app, &state);
        assert!(
            ids.iter().all(|id| !shown(&stale, *id)),
            "An explicit hide wins over a late active snapshot"
        );
        state.call_instance_id = 18;
        let new_call = frame(&mut app, &state);
        assert!(
            shown(&new_call, ids[1]),
            "An old call's hidden selection cannot leak into the new call instance"
        );
        assert!(actions.try_recv().is_err(),"source retirement cannot emit join/capture commands or tear down reception from a draw");
    }
    #[test]
    fn incoming_call_actions_use_the_real_channel_and_cancelled_calls_disappear() {
        for (zoom, pixels) in [
            (1., [1360., 860.]),
            (1.5, [1360., 860.]),
            (1., [1000., 650.]),
            (1.5, [1000., 650.]),
            (1., [480., 650.]),
            // The rail and navigation need 378 logical points. A 320-point
            // viewport is below the native 1000-pixel minimum and has no chat.
            (1.5, [720., 650.]),
        ] {
            for (label, expected) in [("Aceptar", "join-call"), ("Rechazar", "reject-call")] {
                let (mut app, _, mut actions) = super::super::tests::harness();
                let ctx = app.ctx.clone();
                app.prefs.zoom = zoom;
                app.theme.apply(&ctx, &app.prefs);
                ctx.style_mut(|style| style.animation_time = 0.);
                let mut state = AppSnapshot {
                signed_in:true,
                view:"chat".into(),
                selected_channel_id:"50".into(),
                selected_channel_kind:"group".into(),
                channel_name:"Group fixture".into(),
                channel_access:ChannelAccess::private(),
                incoming_calls: vec![IncomingCall {
                    channel_id: "50".into(),
                    instance_id:77,
                    channel_name: "Group fixture with a very long conversation name that cannot push actions outside the panel".into(),
                    caller: Some(Person {
                        id: "42".into(),
                        name: "Caller fixture with a very long display name that must elide without clipping Aceptar or Rechazar".into(),
                        ..Default::default()
                    }),
                    participants:(0..8).map(|index|Person{id:format!("10{index}"),name:format!("Participant {index}"),..Default::default()}).collect(),
                    ringing: true,
                    ..Default::default()
                }],
                ..Default::default()
            };
                let frame = |app: &mut NotDiscordUi, state: &AppSnapshot, events| {
                    ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(pixels[0] / zoom, pixels[1] / zoom),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            app.draw_shell(ctx, state);
                        },
                    )
                };
                for _ in 0..3 {
                    frame(&mut app, &state, vec![]);
                }
                let output = frame(&mut app, &state, vec![]);
                for (text, action) in [("Aceptar", "join-call"), ("Rechazar", "reject-call")] {
                    let (button, clip) = ctx
                        .data(|data| {
                            data.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::new((
                                "incoming-action-response",
                                "50",
                                action,
                            )))
                        })
                        .unwrap();
                    assert!(
                        clip.contains_rect(button),
                        "zoom={zoom} pixels={pixels:?} {text}: button={button:?} clip={clip:?}"
                    );
                    assert!(ctx.content_rect().contains_rect(button));
                    let painted = output
                        .shapes
                        .iter()
                        .find_map(|shape| match &shape.shape {
                            egui::Shape::Text(painted) if painted.galley.job.text == text => {
                                Some((painted, shape.clip_rect))
                            }
                            _ => None,
                        })
                        .expect("complete incoming action text was painted");
                    assert!(!painted.0.galley.elided, "{text} was abbreviated");
                    assert!(
                        painted.1.contains_rect(
                            painted
                                .0
                                .galley
                                .mesh_bounds
                                .translate(painted.0.pos.to_vec2())
                        ),
                        "{text} glyphs were clipped"
                    );
                }
                let position = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) if text.galley.job.text == label => {
                            Some(text.galley.rect.translate(text.pos.to_vec2()).center())
                        }
                        _ => None,
                    })
                    .expect("incoming action is visible");
                for pressed in [true, false] {
                    frame(
                        &mut app,
                        &state,
                        vec![
                            egui::Event::PointerMoved(position),
                            egui::Event::PointerButton {
                                pos: position,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                    );
                }
                let emitted = std::iter::from_fn(|| actions.try_recv().ok()).collect::<Vec<_>>();
                let action = emitted
                    .iter()
                    .find(|action| action.kind == expected)
                    .expect("click on the visible complete button emits its action");
                assert_eq!((action.kind.as_str(), action.id.as_str()), (expected, "50"));
                assert_eq!(action.channel_id, "50");
                assert_eq!(
                    serde_json::from_str::<Value>(&action.extra).unwrap()["instanceId"],
                    77
                );
                state.incoming_calls.clear();
                let output = frame(&mut app, &state, vec![]);
                assert!(!output.shapes.iter().any(|shape|matches!(&shape.shape,egui::Shape::Text(text) if text.galley.job.text.contains("Llamada entrante"))));
            }
        }
    }
    #[test]
    fn call_panel_darkens_the_current_base_by_half() {
        assert_eq!(
            call_background(Color32::from_rgb(72, 35, 101)),
            Color32::from_rgb(36, 17, 50)
        );
        assert_eq!(
            call_background(Color32::WHITE),
            Color32::from_rgb(127, 127, 127)
        );
        assert_eq!(call_background(Color32::BLACK), Color32::BLACK);
    }
    #[test]
    fn call_labels_and_voice_ring_remain_visible_on_extreme_custom_bases() {
        for base in [
            Color32::BLACK,
            Color32::WHITE,
            Color32::from_rgb(0, 255, 255),
            Color32::from_rgb(0, 255, 0),
            Color32::from_rgb(255, 0, 255),
            Color32::from_rgb(255, 255, 0),
            Color32::from_rgb(49, 51, 56),
        ] {
            let background = call_background(base);
            assert!(call_contrast(background, call_ink(background)) >= 4.5);
            let green = presence_color("online");
            match voice_ring_outline(background, green) {
                Some(outline) => assert!(call_contrast(background, outline) >= 3.),
                None => assert!(call_contrast(background, green) >= 3.),
            }
        }
        assert!(
            voice_ring_outline(
                call_background(Color32::from_rgb(0, 255, 255)),
                presence_color("online")
            )
            .is_some()
        );
    }
    #[test]
    fn actual_call_text_overrides_global_ink_and_panel_fills_available_width() {
        let ctx = egui::Context::default();
        let (commands, mut receive) = tokio::sync::mpsc::unbounded_channel();
        let (_, updates) = std::sync::mpsc::channel();
        let mut app = NotDiscordUi::from_context(
            &ctx,
            std::env::temp_dir().join(format!("notdiscord-voice-{}", uuid::Uuid::new_v4())),
            commands,
            updates,
        );
        app.prefs.background = "#00FFFF".into();
        app.theme = Theme::from_preferences(&app.prefs);
        app.theme.apply(&ctx, &app.prefs);
        let global_ink = ctx.style().visuals.override_text_color;
        let state = AppSnapshot {
            call_channel_name: "Visible fixture".into(),
            call_status_label: "Visible status".into(),
            call_started_at: Some(chrono::Utc::now().fixed_offset()),
            camera_preparing: true,
            call_participants: vec![CallParticipant {
                user: Person {
                    id: "100".into(),
                    name: "Visible user".into(),
                    ..Default::default()
                },
                self_mute: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new("mic-test-state"),
                serde_json::json!({"active":true}),
            )
        });
        let mut edge = 0.;
        let mut output = None;
        for _ in 0..2 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(900., 650.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        edge = ui.max_rect().right();
                        app.draw_call(ui, &state);
                    });
                },
            ));
        }
        let output = output.unwrap();
        let background = call_background(app.theme.base);
        let ink = call_ink(background);
        assert_ne!(
            Some(ink),
            global_ink,
            "Fixture must exercise the inherited-color regression"
        );
        for needle in [
            "Llamada · Visible fixture",
            "Visible status",
            "Visible user",
            "Silenciado",
            "Selección en espera",
            "Prueba local de micrófono",
            "00:",
        ] {
            let text = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text.contains(needle) => Some(text),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing call label {needle}"));
            assert!(text.override_text_color.is_none_or(|color| color == ink));
            assert!(
                text.galley
                    .job
                    .sections
                    .iter()
                    .all(|section| section.format.color == ink),
                "Wrong rendered label color: {needle}"
            );
        }
        let panel = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == background => Some(rect.rect),
                _ => None,
            })
            .expect("Missing call frame");
        assert!(
            (panel.right() - edge).abs() < 1.,
            "Call frame shrank instead of filling its assigned width: {panel:?}, right={edge}"
        );
        assert_eq!(ctx.style().visuals.override_text_color, global_ink);
        assert!(receive.try_recv().is_err());
    }
    #[test]
    fn bounded_video_gallery_keeps_controls_chat_and_composer_visible_at_150_percent() {
        for count in [2_u64, 4] {
            for selected in [0_u64, 1] {
                let (mut app, _, mut commands) = super::super::tests::harness();
                let ctx = app.ctx.clone();
                app.prefs.zoom = 1.5;
                app.theme.apply(&ctx, &app.prefs);
                ctx.data_mut(|data| {
                    data.insert_temp(egui::Id::new("selected-call-video"), selected)
                });
                let mut state = AppSnapshot {
                    signed_in: true,
                    view: "chat".into(),
                    selected_channel_id: "200".into(),
                    call_channel_id: "200".into(),
                    call_instance_id: 17,
                    call_channel_name: "Galería acotada".into(),
                    call_status_label: "Conexión cifrada".into(),
                    voice_connected: true,
                    voice_encryption_ready: true,
                    messages: vec![ChatMessage {
                        id: "300".into(),
                        channel_id: "200".into(),
                        content: "El chat permanece visible".into(),
                        author: Person {
                            id: "100".into(),
                            name: "Usuario sintético".into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    }]
                    .into(),
                    ..Default::default()
                };
                for id in 1..=count {
                    let texture = ctx.load_texture(
                        format!("bounded-video-{id}"),
                        egui::ColorImage::from_rgba_unmultiplied(
                            [2, 1],
                            &[255, 0, 0, 255, 0, 255, 0, 255],
                        ),
                        egui::TextureOptions::LINEAR,
                    );
                    app.video_textures.insert(id, texture);
                    state.call_videos.push(CallVideo {
                        id,
                        user_id: format!("10{id}"),
                        label: format!("Vídeo sintético {id}"),
                        kind: if id == count { "screen" } else { "camera" }.into(),
                        active: true,
                        view_requested: true,
                        ..Default::default()
                    });
                    state.call_participants.push(CallParticipant {
                        user: Person {
                            id: format!("10{id}"),
                            name: format!("Participante {id}"),
                            ..Default::default()
                        },
                        ..Default::default()
                    });
                }
                let mut output = None;
                let mut central = egui::Rect::NOTHING;
                for _ in 0..4 {
                    output = Some(ctx.run(
                        egui::RawInput {
                            // Window dimensions in pixels, divided by the zoom to
                            // reproduce the smaller logical client area.
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(1000. / 1.5, 650. / 1.5),
                            )),
                            ..Default::default()
                        },
                        |ctx| {
                            egui::SidePanel::left("fixture-nav")
                                .exact_width(170.)
                                .resizable(false)
                                .show(ctx, |_| {});
                            egui::SidePanel::right("fixture-members")
                                .exact_width(120.)
                                .resizable(false)
                                .show(ctx, |_| {});
                            egui::CentralPanel::default().show(ctx, |ui| {
                                central = ui.max_rect();
                                app.draw_chat(ui, &state);
                            });
                        },
                    ));
                }
                let output = output.unwrap();
                assert_eq!(ctx.zoom_factor(), 1.5);
                let panel = output
                    .shapes
                    .iter()
                    .find_map(|shape| match &shape.shape {
                        egui::Shape::Rect(rect) if rect.fill == call_background(app.theme.base) => {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
                    .expect("painted call panel");
                assert!(
                    panel.height() <= central.height() * 0.57,
                    "Call consumed chat area: {panel:?}, viewport {central:?}"
                );
                assert!(
                    panel.right() <= central.right() + 1.,
                    "Call invaded member panel: {panel:?}, {central:?}"
                );
                let composer = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Rect(rect)
                            if rect.fill == app.theme.surface && rect.rect.width() > 200. =>
                        {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
                    .max_by(|a, b| a.bottom().total_cmp(&b.bottom()))
                    .expect("painted composer");
                assert!(
                    composer.bottom() <= central.bottom() + 1.,
                    "Composer outside viewport: {composer:?}, {central:?}"
                );
                assert!(
                    (composer.bottom() - central.bottom()).abs() < 4.,
                    "Composer left an unused strip"
                );
                assert!(
                    composer.top() - panel.bottom() > 55.,
                    "No usable message area remains"
                );
                let buttons: Vec<_> = output.shapes.iter().filter_map(|shape| match &shape.shape {
                    egui::Shape::Rect(button) if button.corner_radius.nw >= 22
                        && (44.0..=48.0).contains(&button.rect.width())
                        && button.rect.width() == button.rect.height()
                        && panel.contains_rect(button.rect) => Some((shape.clip_rect, button.rect)),
                    _ => None,
                }).collect();
                assert_eq!(buttons.len(), 6, "Missing call controls: {buttons:?}");
                assert!(buttons.iter().all(|(clip, rect)| clip.intersect(central).contains_rect(*rect)));
                assert!(((buttons[0].1.left() + buttons[5].1.right()) / 2. - panel.center().x).abs() < 1.);
                let shape=output.shapes.iter().find_map(|shape|match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text=="El chat permanece visible"=>Some((shape.clip_rect,text)),_=>None
                }).expect("Missing chat text");
                let rect = shape.1.galley.rect.translate(shape.1.pos.to_vec2());
                assert!(shape.0.intersect(central).contains_rect(rect), "Clipped chat text: {rect:?}");
                let image_ids: Vec<_> = app
                    .video_textures
                    .values()
                    .map(egui::TextureHandle::id)
                    .collect();
                let images: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Mesh(mesh) if image_ids.contains(&mesh.texture_id) => {
                            Some(mesh.calc_bounds())
                        }
                        egui::Shape::Rect(rect)
                            if rect.brush.as_ref().is_some_and(|brush| {
                                image_ids.contains(&brush.fill_texture_id)
                            }) =>
                        {
                            Some(rect.rect)
                        }
                        _ => None,
                    })
                    .collect();
                assert!(
                    !images.is_empty(),
                    "Synthetic video was not painted: count={count} selected={selected}"
                );
                for image in images {
                    assert!(
                        image.height() < panel.height(),
                        "Video exceeded gallery budget: {image:?}"
                    );
                    // Image painting rounds its edges to the pixel grid.
                    assert!((image.width() - 2. * image.height()).abs() <= 3. / ctx.pixels_per_point(),
                        "Video was cropped or stretched: {image:?}");
                }
                assert!(
                    commands.try_recv().is_err(),
                    "Rendering must not capture or transmit"
                );
            }
        }
    }
    #[test]
    fn call_panel_honors_tiny_budget_and_shrinks_without_media() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let state = AppSnapshot {
            call_channel_name: "Solo".into(),
            call_status_label: "Conectando".into(),
            ..Default::default()
        };
        for budget in [80., 300.] {
            let mut output = None;
            for _ in 0..3 {
                output = Some(ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(370., 500.),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .show(ctx, |ui| app.draw_call_in_height(ui, &state, budget));
                    },
                ));
            }
            let panel = output
                .unwrap()
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect) if rect.fill == call_background(app.theme.base) => {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .unwrap();
            // Header and controls are the floor: they stay reachable, never clipped.
            assert!(
                panel.height() <= budget.max(137.) + 1.,
                "Call exceeded explicit budget {budget}: {panel:?}"
            );
            if budget == 300. {
                assert!(
                    panel.height() < 200.,
                    "Empty gallery reserved unused video space"
                );
            }
        }
    }
    #[test]
    fn compact_call_shows_full_frames_and_allows_hanging_up_without_scrolling() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        app.prefs.zoom = 1.5;
        app.theme.apply(&ctx, &app.prefs);
        let mut state = AppSnapshot {
            call_channel_name: "130pt con medios".into(),
            voice_connected: true,
            voice_encryption_ready: true,
            ..Default::default()
        };
        for id in 1..=2 {
            app.video_textures.insert(
                id,
                ctx.load_texture(
                    format!("compact-{id}"),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [2, 1],
                        &[255, 0, 0, 255, 0, 255, 0, 255],
                    ),
                    egui::TextureOptions::LINEAR,
                ),
            );
            state.call_videos.push(CallVideo {
                id,
                label: format!("Vídeo {id}"),
                kind: "camera".into(),
                active: true,
                view_requested: true,
                ..Default::default()
            });
        }
        let ids: Vec<_> = app
            .video_textures
            .values()
            .map(egui::TextureHandle::id)
            .collect();
        for _ in 0..3 { invitation_frame(&mut app, &ctx, &state, vec![], 130., 520.); }
        let initial = invitation_frame(&mut app, &ctx, &state, vec![], 130., 520.);
        let frames: Vec<_> = initial
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect
                        .brush
                        .as_ref()
                        .is_some_and(|brush| ids.contains(&brush.fill_texture_id)) =>
                {
                    Some((rect.rect, shape.clip_rect))
                }
                _ => None,
            })
            .collect();
        assert_eq!(frames.len(), 2, "Both videos must appear in compact panel");
        for (rect, clip) in &frames {
            assert!(rect.height() >= 12., "Gallery collapsed: {rect:?}");
            assert!(
                clip.expand(0.7).contains_rect(*rect),
                "Video cropped by compact gallery: {rect:?} vs {clip:?}"
            );
        }
        assert!(
            (frames[0].0.top() - frames[1].0.top()).abs() < 0.7,
            "Tiles are not aligned at top"
        );
        let exit = call_disconnect_rect(&initial);
        assert!(commands.try_recv().is_err());
        for pressed in [true, false] {
            invitation_frame(&mut app, &ctx, &state, voice_pointer(exit.center(), pressed, egui::PointerButton::Primary), 130., 520.);
        }
        assert_eq!(commands.try_recv().unwrap().kind, "disconnect-voice");
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn gallery_top_aligns_tiles_with_different_footer_heights() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let mut state = AppSnapshot::default();
        for id in 1..=2 {
            app.video_textures.insert(
                id,
                ctx.load_texture(
                    format!("aligned-{id}"),
                    egui::ColorImage::from_rgba_unmultiplied(
                        [2, 1],
                        &[255, 0, 0, 255, 0, 255, 0, 255],
                    ),
                    egui::TextureOptions::LINEAR,
                ),
            );
            state.call_videos.push(CallVideo {
                id,
                label: format!("Vídeo {id}"),
                kind: "camera".into(),
                local: id == 1,
                active: true,
                view_requested: true,
                ..Default::default()
            });
        }
        let ids: Vec<_> = app
            .video_textures
            .values()
            .map(egui::TextureHandle::id)
            .collect();
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(750., 500.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        app.draw_participant_tiles(ui, &state, Color32::WHITE, 180., false)
                    });
                },
            ));
        }
        let frames: Vec<_> = output
            .unwrap()
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect)
                    if rect
                        .brush
                        .as_ref()
                        .is_some_and(|brush| ids.contains(&brush.fill_texture_id)) =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .collect();
        assert_eq!(frames.len(), 2);
        assert!(
            (frames[0].top() - frames[1].top()).abs() < 0.7,
            "Different footer heights shifted video tops: {frames:?}"
        );
    }
}
