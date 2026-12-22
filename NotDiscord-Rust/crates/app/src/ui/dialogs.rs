use super::*;
use crate::pickers::{CatalogRequest, GifCategory, GifItem, GifPage, GifVariants};
use eframe::egui::{self, Vec2};

#[derive(Clone, Default)]
struct SearchKeyboard {
    scope: Option<egui::Id>,
    selected: Option<usize>,
}

const GIF_PREVIEW_SIDE: u32 = 192;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum GifMode {
    #[default]
    Trending,
    Categories,
    Recent,
    Favorites,
    Search,
}

impl GifMode {
    fn wire_name(self) -> &'static str {
        match self {
            Self::Trending => "trending",
            Self::Categories => "categories",
            Self::Recent => "recent",
            Self::Favorites => "favorites",
            Self::Search => "search",
        }
    }
}

#[derive(Default)]
pub(super) struct GifPickerView {
    mode: GifMode,
    submitted_query: String,
    request_id: String,
    scope: PaintScope,
    channel: String,
    limit: usize,
    items: Vec<PickerValue>,
    // Only the current accepted page owns these URLs. Re-register on demand
    // so an eviction of the shared session cache does not break a later play.
    variants: HashMap<String, GifVariants>,
    categories: Vec<GifCategory>,
    error: Option<String>,
    pending: bool,
    has_more: bool,
    local_dirty: bool,
    reset_scroll: bool,
    focus_search: bool,
    playback: Option<GifPickerPlayback>,
    anchor: Option<egui::Rect>,
}

struct GifPickerPlayback {
    value: String,
    source: String,
}

impl GifPickerView {
    fn navigate(&mut self, mode: GifMode, query: String) -> bool {
        if self.mode == mode && self.submitted_query == query {
            return false;
        }
        self.mode = mode;
        self.submitted_query = query;
        self.request_id.clear();
        self.limit = 20;
        self.items.clear();
        self.variants.clear();
        self.categories.clear();
        self.error = None;
        self.pending = false;
        self.has_more = false;
        self.local_dirty = true;
        self.reset_scroll = true;
        true
    }

    fn remember_item(&self, item: &PickerValue) {
        let variants = self.variants.get(&item.value);
        resources::remember_variants(
            &item.value,
            &item.animation_url,
            variants.map_or(&[], |set| set.alternatives.as_slice()),
            variants.map_or(&[], |set| set.videos.as_slice()),
            &item.image_url,
        );
    }

    fn accepts(&self, request: &CatalogRequest) -> bool {
        self.pending
            && self.scope.owner == request.owner
            && self.scope.generation == request.generation
            && self.request_id == request.request
            && self.mode.wire_name() == request.mode
            && self.submitted_query == request.query
            && self.limit == request.limit
    }
}

enum GifPickerAction {
    Navigate(GifMode),
    Search(String),
    More,
    Retry,
}
pub(super) fn suspend_search_keyboard(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.remove::<SearchKeyboard>(egui::Id::new("search-keyboard"));
        data.remove::<bool>(egui::Id::new("search-modal-was-open"));
        data.remove::<u64>(egui::Id::new("search-header-input-frame"));
    });
}

fn search_editing_input(input: &egui::InputState) -> bool {
    chat::composer_printable_input(input)
        || input.events.iter().any(|event| matches!(event,
            egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)
                | egui::Event::Ime(egui::ImeEvent::Enabled | egui::ImeEvent::Preedit(_) | egui::ImeEvent::Commit(_))))
        || [egui::Key::Backspace,egui::Key::Delete,egui::Key::Home,egui::Key::End,egui::Key::ArrowLeft,egui::Key::ArrowRight]
            .iter().any(|key|input.key_pressed(*key))
        || input.modifiers.command && [egui::Key::A,egui::Key::C,egui::Key::X,egui::Key::V,egui::Key::Z,egui::Key::Y]
            .iter().any(|key|input.key_pressed(*key))
}
fn consume_search_key(input:&mut egui::InputState,key:egui::Key)->bool {
    let mut consumed=false;
    input.events.retain(|event| {
        let matches=matches!(event,egui::Event::Key {key:pressed,pressed:true,modifiers,..}
            if *pressed==key && *modifiers==egui::Modifiers::NONE);
        consumed|=matches;
        !matches
    });
    consumed
}

fn centered_rect(area: egui::Rect, desired: Vec2) -> egui::Rect {
    let available = area.shrink(12.);
    egui::Rect::from_center_size(
        available.center(),
        desired.min(available.size().max(Vec2::splat(1.))),
    )
}

fn gif_popup_rect(area: egui::Rect, anchor: egui::Rect, desired: Vec2) -> Option<egui::Rect> {
    let bounds = area.shrink(8.);
    let room_above = anchor.top() - bounds.top() - 8.;
    if bounds.width() < 520. || room_above < 380. || !bounds.intersects(anchor) {
        return None;
    }
    let size = egui::vec2(desired.x.min(bounds.width()), desired.y.min(room_above));
    let left = (anchor.right() - size.x).clamp(bounds.left(), bounds.right() - size.x);
    Some(egui::Rect::from_min_size(egui::pos2(left, anchor.top() - 8. - size.y), size))
}

/// Reserve the action footer before laying out unbounded text/lists. Both
/// children receive their own clips, so growing content cannot cover actions.
pub(super) fn dialog_content_and_footer(ui: &mut egui::Ui, footer_height: f32) -> (egui::Ui, egui::Ui) {
    let mut rect = ui.available_rect_before_wrap();
    if !rect.height().is_finite() {
        rect.max.y = rect.min.y + (ui.ctx().content_rect().height() - 100.).max(1.);
    }
    // Resize/window padding can make the requested layout rectangle taller
    // than its actual painter clip. Anchor actions to drawable content rather
    // than to those clipped-away pixels, including after zoom/resize changes.
    rect = rect.intersect(ui.clip_rect());
    let footer_height = footer_height.min(rect.height()).max(1.);
    let gap = ui.spacing().item_spacing.y.min((rect.height() - footer_height).max(0.));
    let body = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right(), (rect.bottom() - footer_height - gap).max(rect.top())));
    let footer = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - footer_height), rect.max);
    ui.allocate_rect(rect, egui::Sense::hover());
    let child = |ui: &mut egui::Ui, id, rect| {
        let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id).max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        child
    };
    (child(ui, "dialog-content", body), child(ui, "dialog-footer", footer))
}

pub(super) fn dialog_action_height(ui: &egui::Ui) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text_height = ui.fonts_mut(|fonts| fonts.row_height(&font));
    (text_height + ui.spacing().button_padding.y * 2.)
        .max(ui.spacing().interact_size.y).max(28.)
}

pub(super) fn dialog_action_row<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> egui::InnerResponse<R> {
    // `horizontal` reserves only interact_size.y before positioning its child.
    // In a bottom-up footer, larger button text would then grow below the clip.
    // Reserve the actual single-line button height before anchoring the row.
    let size = egui::vec2(ui.available_width(), dialog_action_height(ui));
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), add_contents)
}

#[derive(Clone, Default)]
struct EditMentionDocument {
    message: String,
    channel: String,
    owner: String,
    generation: u64,
    draft: Draft,
    pending: Option<EditSubmission>,
    // TextEdit's undo stack stores text only. Keep a small, local metadata
    // companion so undo/redo restores IDs without inferring IDs from names.
    versions: mentions::History,
}
#[derive(Clone)]
struct EditSubmission {
    id: String,
    revision: u64,
}
impl EditMentionDocument {
    fn history_reserve(&self) -> usize {
        self.versions.reserve(&self.draft.mentions)
    }
}
fn edit_document_id() -> egui::Id { egui::Id::new("edit-mention-document") }
fn edit_text_id() -> egui::Id { egui::Id::new("edit-mention-text") }
pub(super) fn edit_document_bytes(ctx: &egui::Context) -> usize {
    ctx.data_mut(|data| {
        let Some(document) = data.remove_temp::<EditMentionDocument>(edit_document_id()) else { return 0; };
        let bytes = super::text_budget::weight(&document.draft).saturating_add(document.versions.bytes());
        data.insert_temp(edit_document_id(), document);
        bytes
    })
}
fn remap_cursor(old: &str, new: &str, index: usize) -> usize {
    let a: Vec<_> = old.chars().collect();
    let b: Vec<_> = new.chars().collect();
    let prefix = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let suffix = a[prefix..].iter().rev().zip(b[prefix..].iter().rev()).take_while(|(a, b)| a == b).count();
    if index <= prefix { index }
    else if index >= a.len() - suffix { (index as isize + b.len() as isize - a.len() as isize).max(0) as usize }
    else { b.len() - suffix }
}
/// Shared window shell. The app's scroll adapter owns the content scrollbar,
/// so dialog bodies support the same middle-button interaction as other lists.
/// Fixed-footer layouts opt out with vscroll(false) and own their body scroll.
pub(super) struct DialogWindow<'a> {
    window: egui::Window<'a>,
    scroll: bool,
    scroll_id: egui::Id,
}
impl<'a> DialogWindow<'a> {
    pub(super) fn opaque(mut self, ctx: &egui::Context) -> Self {
        let mut frame = egui::Frame::window(&ctx.style());
        frame.inner_margin.right = 0;
        let [r,g,b,_] = frame.fill.to_srgba_unmultiplied();
        frame.fill = egui::Color32::from_rgb(r,g,b);
        self.window = self.window.frame(frame);
        self
    }
    pub(super) fn open(mut self, open: &'a mut bool) -> Self { self.window = self.window.open(open); self }
    pub(super) fn vscroll(mut self, enabled: bool) -> Self { self.scroll = enabled; self }
    pub(super) fn auto_sized(mut self) -> Self { self.window = self.window.auto_sized(); self }
    pub(super) fn min_width(mut self, width: f32) -> Self { self.window = self.window.min_width(width); self }
    pub(super) fn max_width(mut self, width: f32) -> Self { self.window = self.window.max_width(width); self }
    pub(super) fn order(mut self, order: egui::Order) -> Self { self.window = self.window.order(order); self }
    pub(super) fn resizable(mut self, enabled: bool) -> Self { self.window = self.window.resizable(enabled); self }
    pub(super) fn collapsible(mut self, enabled: bool) -> Self { self.window = self.window.collapsible(enabled); self }
    pub(super) fn show<R>(self, ctx: &egui::Context, contents: impl FnOnce(&mut egui::Ui) -> R)
        -> Option<egui::InnerResponse<Option<R>>> {
        self.window.vscroll(false).show(ctx, |ui| {
            if self.scroll {
                let height = ui.available_height().max(1.);
                theme::vertical_scroll(ui).id_salt(self.scroll_id).max_height(height)
                    .min_scrolled_height(0.).auto_shrink([false, true]).show(ui, contents).inner
            } else { contents(ui) }
        })
    }
}

pub(super) fn centered_dialog<'a>(
    ctx: &egui::Context,
    title: impl Into<egui::WidgetText>,
    id: impl std::hash::Hash,
    size: Vec2,
) -> DialogWindow<'a> {
    let size = centered_rect(ctx.content_rect(), size).size();
    sized_dialog(ctx, title, id, size, None)
}

fn sized_dialog<'a>(
    ctx: &egui::Context,
    title: impl Into<egui::WidgetText>,
    id: impl std::hash::Hash,
    size: Vec2,
    bottom_right: Option<egui::Pos2>,
) -> DialogWindow<'a> {
    let inner = (size - egui::vec2(32., 68.)).max(Vec2::splat(1.));
    let mut frame = egui::Frame::window(&ctx.style());
    // The shared content scroll area already owns its right-hand gutter.
    // Avoid another right padding outside that scrollbar.
    frame.inner_margin.right = 0;
    let id = egui::Id::new(id);
    let window = egui::Window::new(title)
        .order(egui::Order::Foreground)
        .frame(frame)
        .id(id)
        .constrain_to(ctx.content_rect().shrink(8.))
        .default_size(inner)
        .max_size(inner)
        .min_size(inner.min(egui::vec2(280., 140.)))
        .collapsible(false)
        .vscroll(false);
    let window = if let Some(position) = bottom_right {
        window.pivot(egui::Align2::RIGHT_BOTTOM).fixed_pos(position)
    } else {
        window.anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
    };
    DialogWindow { window, scroll: true, scroll_id: id.with("dialog-content-scroll") }
}
fn search_popup_rect(screen: egui::Rect, search: egui::Rect) -> egui::Rect {
    let screen = screen.shrink(8.);
    let width = 410f32.min(screen.width()).max(1.);
    let below = (screen.bottom() - search.bottom() - 5.).max(0.);
    let above = (search.top() - screen.top() - 5.).max(0.);
    let use_below = below >= 210. || below >= above;
    let height = 430f32.min(if use_below { below } else { above }).max(1.);
    let x = (search.right() - width).clamp(screen.left(), screen.right() - width);
    let y = if use_below {
        search.bottom() + 5.
    } else {
        search.top() - 5. - height
    };
    egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gif_removal_pending_uses_the_paint_generation_while_the_app_snapshot_is_extracted() {
        let (mut app,_,mut commands)=super::super::tests::harness();
        let frame=AppSnapshot {signed_in:true,notification_generation:7,view:"chat".into(),selected_channel_id:"200".into(),
            current_user:Some(Person {id:"100".into(),..Default::default()}),connection_phase:ConnectionPhase::Synchronized,
            ..Default::default()};
        app.picker_account="100".into();app.paint_scope=PaintScope::of(&frame);app.gif_favorites=GifFavorites::Ready;
        app.state=AppSnapshot::welcome();
        let value=PickerValue {value:"https://cdn.discordapp.com/attachments/1/2/fixture.gif".into(),..Default::default()};
        app.set_gif_favorite(value.clone(),GifFavorite {saved:true,remote:Some(value.value.clone()),local:None});
        let removal=commands.try_recv().unwrap();assert_eq!(removal.kind,"gif-favorite-remove");
        assert_eq!(serde_json::from_str::<Value>(&removal.extra).unwrap()["generation"],7);
        let ctx=app.ctx.clone();
        let _=ctx.run(egui::RawInput::default(),|ctx| {
            egui::CentralPanel::default().show(ctx,|ui| {
                assert!(!app.state.signed_in);
                let (enabled,label)=app.gif_favorite_action(&GifFavorite {saved:true,remote:Some(value.value.clone()),local:None});
                assert_eq!((enabled,label),(false,"Actualizando favoritos…"));
                assert!(!ui.add_enabled(enabled,egui::Button::new(label)).enabled());
            });
        });
        assert!(commands.try_recv().is_err(),"painting the pending favorite cannot start another removal");
        app.paint_scope.generation=8;
        assert_eq!(app.gif_favorite_action(&GifFavorite {saved:true,remote:Some(value.value),local:None}),(true,"Quitar de favoritos"),
            "a pending marker belongs to its original generation");
    }
    #[test]
    fn fixed_footer_uses_actual_clip_even_when_requested_space_extends_past_it() {
        let ctx = egui::Context::default();
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700., 500.))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let clip = egui::Rect::from_min_max(ui.clip_rect().min, ui.clip_rect().max - egui::vec2(0., 32.));
                ui.set_clip_rect(clip);
                ui.label("Fixed heading");
                let (body, mut footer) = dialog_content_and_footer(ui, 64.);
                assert!(body.max_rect().bottom() <= footer.max_rect().top());
                assert!(clip.contains_rect(footer.max_rect()));
                footer.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let response = ui.button("Continuar");
                    assert!(clip.contains_rect(response.rect), "The full action target must remain drawable and clickable");
                });
            });
        });
    }
    #[test]
    fn fixed_footer_action_row_reserves_large_button_text_before_bottom_up_layout() {
        let ctx = egui::Context::default();
        let mut actions = Vec::new();
        let _ = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700., 500.))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.style_mut().text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(30.));
                ui.spacing_mut().interact_size.y = 18.;
                let clip = egui::Rect::from_min_max(ui.clip_rect().min, ui.clip_rect().max - egui::vec2(0., 32.));
                ui.set_clip_rect(clip);
                ui.label("Fixed heading");
                let footer_height = dialog_action_height(ui) + 24.;
                let (body, mut footer) = dialog_content_and_footer(ui, footer_height);
                footer.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    dialog_action_row(ui, |ui| {
                        for label in ["Continuar", "Cancelar"] {
                            let response = ui.button(label);
                            assert!(response.rect.height() > ui.spacing().interact_size.y);
                            assert!(clip.contains_rect(response.rect), "The full enlarged action target must fit: {:?} in {clip:?}", response.rect);
                            assert!(response.rect.top() >= body.clip_rect().bottom());
                            actions.push(response.rect);
                        }
                    });
                });
            });
        });
        assert_eq!(actions.len(), 2);
    }
    fn isolated_dialog_frame(app: &mut NotDiscordUi, state: &AppSnapshot, physical: Vec2, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = app.ctx.clone();
        ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, physical / ctx.zoom_factor())),
            events, ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            app.draw_dialog(ctx, state);
        })
    }
    fn visible_text_rect(output: &egui::FullOutput, label: &str, screen: egui::Rect) -> egui::Rect {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == label => {
                let rect = egui::Rect::from_min_size(text.pos, text.galley.size());
                assert!(shape.clip_rect.expand(0.5).contains_rect(rect), "{label} clipped: {rect:?} by {:?}", shape.clip_rect);
                assert!(screen.expand(0.5).contains_rect(rect), "{label} outside {screen:?}: {rect:?}");
                Some(rect)
            }
            _ => None,
        }).unwrap_or_else(|| panic!("Missing {label}"))
    }
    #[test]
    fn edit_dialog_displays_names_and_submits_original_ids_after_text_insertion() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let mut state = AppSnapshot { demo: true, selected_channel_id: "20".into(), search_people: vec![Person { id: "42".into(), name: "Visible name".into(), ..Default::default() }], ..Default::default() };
        state.messages = vec![ChatMessage { id: "100".into(), channel_id: "20".into(), content: "Hello <@42> <@43>".into(), ..Default::default() }].into();
        app.prompt_for("Editar mensaje", "Contenido del mensaje", "edit", "100", "Hello <@42> <@43>", "20", true);
        for _ in 0..4 { isolated_dialog_frame(&mut app, &state, egui::vec2(1000., 700.), vec![]); }
        assert_eq!(app.prompt, "Hello @Visible name @Usuario");
        state.search_people.push(Person { id: "43".into(), name: "Later resolution".into(), ..Default::default() });
        isolated_dialog_frame(&mut app, &state, egui::vec2(1000., 700.), vec![]);
        assert_eq!(app.prompt, "Hello @Visible name @Later resolution");
        ctx.memory_mut(|memory| memory.request_focus(edit_text_id()));
        let mut editor = egui::TextEdit::load_state(&ctx, edit_text_id()).unwrap();
        editor.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
        editor.store(&ctx, edit_text_id());
        isolated_dialog_frame(&mut app, &state, egui::vec2(1000., 700.), vec![egui::Event::Text("Prefix ".into())]);
        assert!(app.prompt.starts_with("Prefix Hello"));
        let output = isolated_dialog_frame(&mut app, &state, egui::vec2(1000., 700.), vec![]);
        let button = text_center(&output, "Continuar");
        for pressed in [true, false] { isolated_dialog_frame(&mut app, &state, egui::vec2(1000., 700.), click_at(button, pressed)); }
        let request = commands.try_recv().unwrap();
        assert_eq!((request.kind.as_str(), request.id.as_str(), request.channel_id.as_str()), ("edit", "100", "20"));
        assert_eq!(request.text, "Prefix Hello <@42> <@43>");
        assert!(matches!(app.dialog, Some(Dialog::Prompt { .. })));
        let document = ctx.data(|data| data.get_temp::<EditMentionDocument>(edit_document_id())).unwrap();
        let extra: Value = serde_json::from_str(&request.extra).unwrap();
        assert_eq!(document.pending.as_ref().unwrap().id, s(&extra, "editSubmissionId"));
        assert_eq!(document.draft.text, "Prefix Hello @Visible name @Later resolution");
    }
    #[test]
    fn editing_a_game_mention_uses_its_label_for_selection_and_its_id_for_submission() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let source = "Juego <@$1124352279512895578> final";
        let game = MentionGame { id: "1124352279512895578".into(), name: "Élan Demo".into(), ..Default::default() };
        let message = ChatMessage { id: "100".into(), channel_id: "20".into(), content: source.into(),
            mention_games: vec![game], ..Default::default() };
        let state = AppSnapshot { demo: true, selected_channel_id: "20".into(),
            messages: vec![message].into(), ..Default::default() };
        let size = egui::vec2(1000., 700.);
        app.prompt_for("Editar mensaje", "Contenido del mensaje", "edit", "100", source, "20", true);
        for _ in 0..4 { isolated_dialog_frame(&mut app, &state, size, vec![]); }
        assert_eq!(app.prompt, "Juego Élan Demo final");
        let id = edit_text_id();
        ctx.memory_mut(|memory| memory.request_focus(id));
        let mut editor = egui::TextEdit::load_state(&ctx, id).unwrap();
        editor.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(6), egui::text::CCursor::new(15))));
        editor.store(&ctx, id);
        let copied = isolated_dialog_frame(&mut app, &state, size, vec![egui::Event::Copy]);
        assert!(copied.platform_output.commands.iter().any(|command|
            matches!(command, egui::OutputCommand::CopyText(text) if text == "Élan Demo")));
        let mut editor = egui::TextEdit::load_state(&ctx, id).unwrap();
        editor.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
        editor.store(&ctx, id);
        isolated_dialog_frame(&mut app, &state, size, vec![egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("é".into()))]);
        isolated_dialog_frame(&mut app, &state, size, vec![egui::Event::Ime(egui::ImeEvent::Commit("É ".into()))]);
        assert_eq!(app.prompt, "É Juego Élan Demo final");
        let output = isolated_dialog_frame(&mut app, &state, size, vec![]);
        let button = text_center(&output, "Continuar");
        for pressed in [true, false] { isolated_dialog_frame(&mut app, &state, size, click_at(button, pressed)); }
        let request = commands.try_recv().unwrap();
        assert_eq!(request.kind, "edit");
        assert_eq!(request.text, format!("É {source}"));
    }
    #[test]
    fn long_edit_and_forward_lists_keep_actions_visible_after_resize_and_zoom() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let message = ChatMessage { id: "100".into(), channel_id: "20".into(), ..Default::default() };
        let state = AppSnapshot { demo: true, selected_channel_id: "20".into(), direct_messages: (0..100).map(|i| NavItem {
            id: (1000 + i).to_string(), name: format!("Destination {i}"), kind: "dm".into(), ..Default::default()
        }).collect(), ..Default::default() };
        for (size, zoom) in [(egui::vec2(1100., 800.), 1.), (egui::vec2(740., 520.), 1.5), (egui::vec2(620., 440.), 1.), (egui::vec2(1100., 800.), 1.25)] {
            ctx.set_zoom_factor(zoom);
            app.prompt_for("Editar mensaje", "Contenido del mensaje", "edit", "100", &"Long line with content\n".repeat(100), "20", true);
            for _ in 0..5 { isolated_dialog_frame(&mut app, &state, size, vec![]); }
            let output = isolated_dialog_frame(&mut app, &state, size, vec![]);
            let footer = visible_text_rect(&output, "Continuar", ctx.content_rect());
            visible_text_rect(&output, "Cancelar", ctx.content_rect());
            visible_text_rect(&output, "Editar mensaje", ctx.content_rect());
            let content = output.shapes.iter().find(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text.starts_with("Long line with content\n"))).unwrap();
            assert!(content.clip_rect.bottom() <= footer.top(), "Text editor must stay above action footer");
            app.dialog = Some(Dialog::Forward(message.clone()));
            app.forward_targets = state.direct_messages.clone();
            for _ in 0..5 { isolated_dialog_frame(&mut app, &state, size, vec![]); }
            let output = isolated_dialog_frame(&mut app, &state, size, vec![]);
            visible_text_rect(&output, "Reenviar a los destinos seleccionados", ctx.content_rect());
            visible_text_rect(&output, "Cerrar", ctx.content_rect());
            visible_text_rect(&output, "Reenviar mensaje", ctx.content_rect());
            assert!(ctx.data(|data| data.get_temp::<EditMentionDocument>(edit_document_id())).is_none(), "Closing edit releases its document");
            app.dialog = None;
            isolated_dialog_frame(&mut app, &state, size, vec![]);
        }
    }
    fn modal_frame(app: &mut NotDiscordUi, state: &AppSnapshot, events: Vec<egui::Event>) -> egui::FullOutput {
        let ctx = app.ctx.clone();
        ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280., 900.))),
            events, ..Default::default()
        }, |ctx| {
            app.draw_modal_barrier(ctx);
            app.draw_shell(ctx, state);
            app.draw_dialog(ctx, state);
        })
    }
    fn text_center(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
        output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == label => Some(text.pos + text.galley.size() / 2.),
            _ => None,
        }).unwrap_or_else(|| panic!("Missing {label}"))
    }
    fn click_at(position: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![egui::Event::PointerMoved(position), egui::Event::PointerButton {
            pos: position, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
        }]
    }
    #[test]
    fn modal_blocks_the_real_shell_but_its_confirmation_remains_operable() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = AppSnapshot::welcome();
        for _ in 0..3 { modal_frame(&mut app, &state, vec![]); }
        let background = text_center(&modal_frame(&mut app, &state, vec![]), "Iniciar sesión en Discord");
        app.dialog = Some(Dialog::Confirm {
            title: "Synthetic modal".into(), description: "Only a local UI test".into(),
            action: UiAction::new("synthetic-confirm"),
        });
        for _ in 0..3 { modal_frame(&mut app, &state, vec![]); }
        for pressed in [true, false] { modal_frame(&mut app, &state, click_at(background, pressed)); }
        while let Ok(action) = commands.try_recv() { assert_ne!(action.kind, "login"); }
        let confirm = text_center(&modal_frame(&mut app, &state, vec![]), "Confirmar");
        for pressed in [true, false] { modal_frame(&mut app, &state, click_at(confirm, pressed)); }
        assert_eq!(commands.try_recv().unwrap().kind, "synthetic-confirm");
        assert!(app.dialog.is_none());
        for _ in 0..3 { modal_frame(&mut app, &state, vec![]); }
        for pressed in [true, false] { modal_frame(&mut app, &state, click_at(background, pressed)); }
        assert_eq!(commands.try_recv().unwrap().kind, "login", "Closing the modal restores the shell");
    }
    #[test]
    fn integrated_viewer_ownership_blocks_parent_shell_without_closing_it() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = AppSnapshot::welcome();
        for _ in 0..3 { modal_frame(&mut app, &state, vec![]); }
        let background = text_center(&modal_frame(&mut app, &state, vec![]), "Iniciar sesión en Discord");
        app.viewer = Some(Viewer { url: String::new(), local_path: None, zoom: 1., pan: Vec2::ZERO });
        for _ in 0..3 { modal_frame(&mut app, &state, vec![]); }
        for pressed in [true, false] { modal_frame(&mut app, &state, click_at(background, pressed)); }
        while let Ok(action) = commands.try_recv() { assert_ne!(action.kind, "login"); }
        assert!(app.viewer.is_some(), "Background clicks must not close the integrated viewer");
    }
    #[test]
    fn search_filter_modal_keeps_its_own_text_input_and_can_submit() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = AppSnapshot { demo: true, signed_in: true, view: "chat".into(), selected_channel_id: "synthetic-channel".into(), ..Default::default() };
        app.search_open = true;
        for _ in 0..3 { modal_frame(&mut app, &state, vec![]); }
        modal_frame(&mut app, &state, vec![egui::Event::Text("from:synthetic".into())]);
        assert_eq!(app.search, "from:synthetic");
        modal_frame(&mut app, &state, vec![egui::Event::Key {
            key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE,
        }]);
        let actions: Vec<_> = std::iter::from_fn(|| commands.try_recv().ok()).collect();
        let searches: Vec<_> = actions.iter().filter(|action| action.kind == "search").collect();
        assert_eq!(searches.len(), 1);
        assert_eq!(searches[0].text, "from:synthetic");
        assert!(!app.search_open);
    }
    #[test]
    fn unicode_catalog_is_loaded_only_for_its_open_picker_and_released_after_closing() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let state = AppSnapshot::welcome();
        let frame = |app: &mut NotDiscordUi| {
            let _ = ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100., 800.))),
                ..Default::default()
            }, |ctx| app.draw_picker(ctx, &state));
        };
        assert_eq!(app.emojis.capacity(), 0);
        app.open_picker(false, &state);
        frame(&mut app);
        assert!(app.emojis.len() > 1000);
        assert!(app.emojis.iter().any(|row| row.0 == "😀" && row.2.contains("sonriendo")));
        let original = app.emojis.as_ptr();
        frame(&mut app);
        assert_eq!(app.emojis.as_ptr(), original, "Repainting reuses the same catalogue");
        app.picker = None;
        frame(&mut app);
        assert_eq!(app.emojis.capacity(), 0);
        app.open_picker(true, &state);
        frame(&mut app);
        assert_eq!(app.emojis.capacity(), 0, "GIF selection needs no Unicode catalogue");
    }
    #[test]
    fn gif_requests_follow_the_submitted_search_and_keep_results_during_pagination() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = super::super::tests::signed_in("synthetic-gif-owner");
        app.picker_account = PaintScope::of(&state).owner;
        app.state.notification_generation = state.notification_generation;
        app.open_picker(true, &state);
        assert_eq!(commands.try_recv().unwrap().kind, "picker-history");
        let trending: CatalogRequest = serde_json::from_str(&commands.try_recv().unwrap().extra).unwrap();
        assert_eq!(trending.mode, "trending");
        assert!(commands.try_recv().is_err(), "Opening Populares never fetches Guardados");

        let mut picker = app.picker.take().unwrap();
        picker.query = "gatos".into();
        app.apply_gif_picker_action(&mut picker, GifPickerAction::Search("gatos".into()));
        picker.query = "gatitos".into();
        app.picker = Some(picker);
        let search: CatalogRequest = serde_json::from_str(&commands.try_recv().unwrap().extra).unwrap();
        let result = serde_json::json!({"stamp":search,"page":GifPage {
            items: vec![GifItem { url: "https://tenor.com/view/fictional".into(), ..Default::default() }],
            has_more: true, ..Default::default()
        }});
        app.receive_gif_catalog(&serde_json::json!({"stamp":trending,"error":"Late response"}));
        assert!(app.picker.as_ref().unwrap().gif_view.pending);
        app.receive_gif_catalog(&result);

        let mut picker = app.picker.take().unwrap();
        assert_eq!(picker.query, "gatitos");
        assert_eq!(picker.gif_view.items.len(), 1);
        assert!(!picker.gif_view.pending);
        app.apply_gif_picker_action(&mut picker, GifPickerAction::More);
        let more: CatalogRequest = serde_json::from_str(&commands.try_recv().unwrap().extra).unwrap();
        assert_eq!((more.query.as_str(), more.limit), ("gatos", 50));
        assert!(picker.gif_view.pending);
        assert_eq!(picker.gif_view.items.len(), 1);
        app.apply_gif_picker_action(&mut picker, GifPickerAction::Navigate(GifMode::Recent));
        assert!(!picker.gif_view.pending);
        assert_eq!(commands.try_recv().unwrap().kind, "gif-catalog-cancel");
        assert!(commands.try_recv().is_err(), "Recientes uses local history only");
    }
    #[test]
    fn only_current_catalog_owns_variants_and_plays_by_page() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = super::super::tests::signed_in("synthetic-gif-owner");
        app.picker_account = PaintScope::of(&state).owner;
        app.state.notification_generation = state.notification_generation;
        app.open_picker(true, &state);
        assert_eq!(commands.try_recv().unwrap().kind, "picker-history");
        let stamp: CatalogRequest = serde_json::from_str(&commands.try_recv().unwrap().extra).unwrap();
        let page = format!("https://tenor.com/view/fixture-{}", uuid::Uuid::new_v4());
        let media = "https://media.tenor.com/fixture.gif";
        let fallback = "https://media.tenor.com/tiny.gif";
        let catalog = crate::pickers::parse(&serde_json::json!([{
            "url":page,"media_formats":{"gif":{"url":media},"tinygif":{"url":fallback}}
        }]), "trending", 20).unwrap();
        let mut response = serde_json::json!({"stamp":stamp,"page":catalog});
        response["stamp"]["owner"] = "different-owner".into();
        app.receive_gif_catalog(&response);
        assert!(app.picker.as_ref().unwrap().gif_view.variants.is_empty());
        assert!(resources::known_animation(&page).is_none());
        response["stamp"]["owner"] = stamp.owner.into();
        app.receive_gif_catalog(&response);
        let view = &mut app.picker.as_mut().unwrap().gif_view;
        let item = &view.items[0];
        assert_eq!(gif_picker_animation(item), Some(page.as_str()));
        assert_eq!(view.variants[&page].alternatives, [fallback]);
        assert!(!serde_json::to_string(item).unwrap().contains(fallback));
        view.remember_item(item);
        assert_eq!(resources::known_animation(&page).as_deref(), Some(media));
        view.navigate(GifMode::Recent, String::new());
        assert!(view.variants.is_empty());
    }
    #[test]
    fn recent_gallery_uses_updated_favorite_media_without_mutating_history_or_requesting_catalog() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let state = super::super::tests::signed_in("synthetic-gif-owner");
        let page = format!("https://tenor.com/view/recent-{}", uuid::Uuid::new_v4());
        let old = "https://media.tenor.com/old.gif";
        let fresh = "https://media.tenor.com/updated.gif";
        let video = "https://media.tenor.com/watch.mp4";
        let poster = "https://media.tenor.com/poster.jpg";
        let item = PickerValue { value: page.clone(), image_url: poster.into(), animation_url: old.into(), ..Default::default() };
        app.picker_history.gif_recent.push(item);
        app.receive_gif_favorite_page(GifPage {
            items: vec![
                GifItem { url: page.clone(), thumbnail_url: poster.into(), animation_url: fresh.into(),
                    variants: GifVariants { videos: vec![video.into()], ..Default::default() }, ..Default::default() },
                GifItem { url: "https://tenor.com/view/unrelated".into(), thumbnail_url: poster.into(),
                    animation_url: "https://media.tenor.com/unrelated.gif".into(), ..Default::default() }
            ], ..Default::default()
        });
        let mut view = GifPickerView { mode: GifMode::Recent, local_dirty: true, ..Default::default() };
        app.rebuild_local_gif_items(&mut view, &state);
        assert_eq!(view.items.len(), 1);
        let item = &view.items[0];
        assert_eq!(item.value, page);
        assert_eq!(item.animation_url, fresh);
        assert_eq!(view.variants[&page].videos, [video]);
        assert_eq!(app.picker_history.gif_recent[0].animation_url, old);
        assert_eq!(gif_thumbnail_source(item, view.variants.get(&page), |s| s == poster), Some(fresh));
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn expired_posters_can_reach_the_page_without_reselecting_stale_animation() {
        let page = format!("https://tenor.com/view/retry-{}", uuid::Uuid::new_v4());
        let old = "https://media.tenor.com/stale.gif";
        let poster = "https://media.tenor.com/expired.jpg";
        let item = PickerValue { value: page.clone(), image_url: poster.into(), animation_url: old.into(), ..Default::default() };
        resources::remember_source(&page, old);
        assert_eq!(gif_thumbnail_source(&item, None, |_| false), Some(poster));
        assert_eq!(gif_thumbnail_source(&item, None, |s| s == poster), Some(old));
        assert_eq!(gif_thumbnail_source(&item, None, |_| true), Some(page.as_str()));
        assert_eq!(resources::known_animation(&page), None);
        assert!(!resources::remember_source(&page, old));
    }
    #[test]
    fn gif_gallery_fixture_paints_without_network_or_catalog_commands() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let state = super::super::tests::signed_in("synthetic-gif-owner");
        app.set_fixture_gif_picker(&state);
        let mut output = None;
        for _ in 0..3 {
            output = Some(ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760., 680.))),
                ..Default::default()
            }, |ctx| app.draw_picker(ctx, &state)));
        }
        let painted = output.unwrap().shapes.iter()
            .filter(|shape| matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::default()))
            .count();
        assert!(painted >= 2);
        assert_eq!(app.pictures.pending_fixture_requests(), 0);
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn gif_gallery_keeps_columns_inside_narrow_and_expanded_widths() {
        for width in [1., 86., 278., 450., 720., 1520.] {
            for compact in [true, false] {
                let (columns, tile, height) = gif_gallery_grid(width, compact, true);
                assert!((1..=3).contains(&columns));
                assert!(tile * columns as f32 + (columns - 1) as f32 * 8. <= width);
                assert!((68. ..=148.).contains(&height));
            }
        }
        assert_eq!(gif_gallery_grid(450., false, true).0, 2);
    }
    #[test]
    fn gif_popup_anchors_above_the_composer_and_falls_back_on_narrow_screens() {
        let window = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 800.));
        let desired = egui::vec2(514., 618.);
        let button = egui::Rect::from_min_size(egui::pos2(980., 742.), egui::Vec2::splat(32.));
        let popup = gif_popup_rect(window, button, desired).unwrap();
        assert!(window.shrink(8.).contains_rect(popup));
        assert_eq!(popup.right(), button.right());
        assert_eq!(popup.bottom(), button.top() - 8.);
        let narrow = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 800.));
        assert!(gif_popup_rect(narrow, button.translate(egui::vec2(-700., 0.)), desired).is_none());
    }
    #[test]
    fn closing_or_switching_the_selector_releases_only_its_animation() {
        let (mut app, _, _) = super::super::tests::harness();
        let state = super::super::tests::signed_in("synthetic-gif-owner");
        // Suspended playback reserves the same player without running a decoder or making a request.
        app.pictures.set_visual_suspended(true);
        let outside = "https://media.tenor.com/other.gif";
        app.pictures.play_gif(outside, resources::GifSurface::Chat);
        app.set_fixture_gif_picker(&state);
        app.close_content_picker();
        assert!(app.pictures.animation_occupied());
        app.pictures.stop_animation_for(outside, resources::GifSurface::Chat);

        app.set_fixture_gif_picker(&state);
        let mut picker = app.picker.take().unwrap();
        let item = &picker.gif_view.items[0];
        let source = gif_picker_animation(item).unwrap().to_owned();
        app.pictures.play_gif(&source, resources::GifSurface::Picker);
        picker.gif_view.playback = Some(GifPickerPlayback { value: item.value.clone(), source });
        assert!(app.pictures.animation_occupied());
        app.apply_gif_picker_action(&mut picker, GifPickerAction::Navigate(GifMode::Recent));
        assert!(!app.pictures.animation_occupied());
        assert!(picker.gif_view.playback.is_none());

        let video = PickerValue { value: "https://media.tenor.com/example.mp4".into(), ..Default::default() };
        assert!(gif_picker_animation(&video).is_none());
    }
    #[test]
    fn custom_emoji_picker_keeps_its_source_resolution_and_selection_click() {
        let (mut app,_,_)=super::super::tests::harness();
        let ctx=app.ctx.clone();
        app.prefs.allow_gif_playback=false;
        let state=AppSnapshot {demo:true,selected_channel_id:"20".into(),guilds:vec![NavItem {id:"50".into(),name:"Offline guild".into(),..Default::default()}],..Default::default()};
        app.picker=Some(Picker {guild:"50".into(),items:vec![serde_json::json!({"Id":"401","Name":"Synthetic","Animated":true})],..Default::default()});
        let poster=app.pictures.seed_sized_fixture(&ctx,"https://cdn.discordapp.com/emojis/401.webp?size=48",64);
        let frame=|app:&mut NotDiscordUi,events|ctx.run(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1100.,800.))),events,..Default::default()},|ctx|app.draw_picker(ctx,&state));
        for _ in 0..3 {frame(&mut app,vec![]);}
        let output=frame(&mut app,vec![]);
        let position=output.shapes.iter().find_map(|shape|match &shape.shape {egui::Shape::Mesh(mesh) if mesh.texture_id==poster=>Some(mesh.calc_bounds().center()),_=>None}).unwrap();
        for pressed in [true,false] {frame(&mut app,click_at(position,pressed));}
        assert!(app.picker.is_some());
        assert_eq!(app.drafts["20"].text,"<a:Synthetic:401>");
        assert_eq!(app.pictures.pending_fixture_requests(),0);
        assert_eq!(app.pictures.custom_animation_metrics()["worker"],false);
    }
    #[test]
    fn unicode_picker_search_and_insert_preserve_hash_keycap() {
        let (mut app, _, mut commands) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let state = AppSnapshot {
            demo: true,
            selected_channel_id: "20".into(),
            ..Default::default()
        };
        app.open_picker(false, &state);
        assert_eq!(commands.try_recv().unwrap().kind, "picker-history");
        app.picker.as_mut().unwrap().query = "keycap: #".into();
        let handle = ctx.load_texture(
            "hash-keycap-fixture",
            egui::ColorImage::filled([2, 2], Color32::WHITE),
            egui::TextureOptions::LINEAR,
        );
        app.emoji_textures.insert(
            ("#️⃣".into(), 32),
            EmojiTexture {
                handle,
                bytes: 16,
                used: 0,
                frame: 0,
            },
        );
        app.emoji_weight = 16;
        let frame = |app: &mut NotDiscordUi, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1100., 800.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| app.draw_picker(ctx, &state),
            )
        };
        for _ in 0..3 {
            frame(&mut app, vec![]);
        }
        let position = ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new("keycap-picker-hitbox")))
            .expect("The bundled keycap must match its search term").center();
        for pressed in [true, false] {
            frame(&mut app, click_at(position, pressed));
        }
        assert_eq!(app.drafts["20"].text, "#️⃣");
        let recent = commands.try_recv().unwrap();
        assert_eq!(recent.kind, "picker-recent");
        assert_eq!(serde_json::from_str::<Value>(&recent.extra).unwrap()["value"]["Value"], "#️⃣");
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn invite_dialog_explicit_click_delegates_once_with_the_invite_id() {
        let ctx = egui::Context::default();
        let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
        let (_, updates) = std::sync::mpsc::channel();
        let mut app = NotDiscordUi::from_context(
            &ctx,
            std::env::temp_dir().join(format!("notdiscord-invite-ui-{}", uuid::Uuid::new_v4())),
            sender,
            updates,
        );
        let state = AppSnapshot { demo: true, ..Default::default() };
        app.dialog = Some(Dialog::Invite("Abc_12-X".into()));
        let frame = |app: &mut NotDiscordUi, events| ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100., 700.))),
            events,
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |_| {});
            app.draw_dialog(ctx, &state);
        });
        for _ in 0..3 { frame(&mut app, vec![]); }
        assert!(commands.try_recv().is_err(), "Rendering an invite must not delegate it");
        let output = frame(&mut app, vec![]);
        let target = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == "Continuar en Discord" => Some(text.pos + text.galley.size() / 2.),
            _ => None,
        }).expect("Explicit external action is visible");
        for pressed in [true, false] {
            frame(&mut app, vec![egui::Event::PointerMoved(target), egui::Event::PointerButton {
                pos: target, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
            }]);
        }
        let action = commands.try_recv().unwrap();
        assert_eq!(action.kind, "invite-accept");
        assert_eq!(action.id, "Abc_12-X");
        assert!(action.text.is_empty());
        assert!(app.dialog.is_none());
        frame(&mut app, vec![]);
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn forward_dialog_selects_destination_keeps_pending_and_does_not_repeat_partial_sends(){
        let ctx=egui::Context::default();let (sender,mut commands)=tokio::sync::mpsc::unbounded_channel();let (_,updates)=std::sync::mpsc::channel();
        let mut app=NotDiscordUi::from_context(&ctx,std::env::temp_dir().join(format!("notdiscord-forward-ui-{}",uuid::Uuid::new_v4())),sender,updates);
        let message=ChatMessage{id:"100".into(),channel_id:"20".into(),content:"Fixture source".into(),..Default::default()};
        let state=AppSnapshot{signed_in:true,view:"chat".into(),selected_channel_id:"20".into(),direct_messages:vec![NavItem{id:"30".into(),name:"Fixture destination".into(),kind:"dm".into(),..Default::default()}],..Default::default()};
        app.state=state.clone();app.dialog=Some(Dialog::Forward(message.clone()));app.forward_targets=state.direct_messages.clone();app.forward_result=serde_json::json!({"channel_id":"20","message_id":"100"});
        let frame=|app:&mut NotDiscordUi,events|ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(900.,700.))),events,..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|_|{});app.draw_dialog(ctx,&state);});
        let text=|output:&egui::FullOutput,needle:&str|output.shapes.iter().find_map(|shape|match &shape.shape{egui::Shape::Text(text) if text.galley.job.text==needle=>Some(text.pos+text.galley.size()/2.),_=>None}).unwrap_or_else(||panic!("Missing {needle}"));
        let pointer=|position,pressed|vec![egui::Event::PointerMoved(position),egui::Event::PointerButton{pos:position,button:egui::PointerButton::Primary,pressed,modifiers:egui::Modifiers::NONE}];
        for _ in 0..3{frame(&mut app,vec![]);}let output=frame(&mut app,vec![]);let target=text(&output,"Fixture destination");
        for pressed in [true,false]{frame(&mut app,pointer(target,pressed));}assert_eq!(app.forward_selected,["30"]);
        let output=frame(&mut app,vec![]);let send=text(&output,"Reenviar a los destinos seleccionados");for pressed in [true,false]{frame(&mut app,pointer(send,pressed));}
        let action=commands.try_recv().unwrap();assert_eq!((action.kind.as_str(),action.id.as_str(),action.channel_id.as_str()),("forward-many","100","20"));assert_eq!(action.text,r#"["30"]"#);assert!(app.forward_pending);assert!(matches!(app.dialog,Some(Dialog::Forward(_))));
        for pressed in [true,false]{frame(&mut app,pointer(send,pressed));}assert!(commands.try_recv().is_err());
        app.data_update("forward-result",serde_json::json!({"channel_id":"20","message_id":"100","sent":1,"total":2,"partial":true,"error":"Fixture second destination rejected"}));assert!(!app.forward_pending);
        let output=frame(&mut app,vec![]);text(&output,"Fixture second destination rejected");
        for pressed in [true,false]{frame(&mut app,pointer(send,pressed));}assert!(commands.try_recv().is_err());
    }
    #[test]
    fn dialogs_follow_app_area_origin_and_resize_without_screen_coordinates() {
        let area = egui::Rect::from_min_size(egui::pos2(200., 100.), egui::vec2(1000., 650.));
        let desired = egui::vec2(520., 570.);
        let rect = centered_rect(area, desired);
        assert_eq!(rect.center(), area.center());
        assert!(area.contains_rect(rect));
        let shift = egui::vec2(-370., 140.);
        assert_eq!(
            centered_rect(area.translate(shift), desired),
            rect.translate(shift)
        );
        let smaller = egui::Rect::from_min_size(area.min, egui::vec2(420., 300.));
        assert!(smaller.contains_rect(centered_rect(smaller, desired)));
    }
    #[test]
    fn integrated_viewer_resizes_inside_root_and_preserves_chat_position_and_draft() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        app.drafts.insert("20".into(), Draft { text: "Unsent fixture".into(), ..Default::default() });
        app.positions.insert("20".into(), ChatPosition { offset: 137., anchor: "30".into(), anchor_top: -12., at_bottom: false, distance_to_bottom: None });
        app.pictures.seed_fixture(&ctx, "offline-viewer-fixture");
        app.viewer = Some(Viewer { url: "offline-viewer-fixture".into(), local_path: None, zoom: 1., pan: Vec2::ZERO });
        for size in [egui::vec2(1100., 800.), egui::vec2(650., 430.), egui::vec2(1000., 700.)] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for _ in 0..4 {
                let output = ctx.run(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ctx| app.draw_viewer(ctx));
                assert!(output.viewport_output.keys().all(|id| *id == egui::ViewportId::ROOT));
            }
            let rect = ctx.memory(|memory| memory.area_rect(egui::Id::new("media-viewer"))).unwrap();
            assert!(screen.expand(1.).contains_rect(rect), "{rect:?} exceeds {screen:?}");
            assert!((rect.center() - screen.center()).length() < 2.);
        }
        let _ = ctx.run(egui::RawInput { events: vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }], ..Default::default() }, |ctx| app.draw_viewer(ctx));
        assert!(app.viewer.is_none());
        assert_eq!(app.drafts["20"].text, "Unsent fixture");
        assert_eq!(app.positions["20"].offset, 137.);
        assert_eq!(app.positions["20"].anchor, "30");
        assert!(!app.positions["20"].at_bottom);
    }
    #[test]
    fn viewer_reopens_without_reading_stale_child_input_and_closes_on_escape() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let child = egui::ViewportId::from_hash_of("notdiscord-image-viewer");
        // A closed child's retained internal input need not describe a current
        // backend viewport. Opening must use current root input, not unwrap it.
        ctx.input_mut_for(child, |input| {
            input.raw.viewport_id = child;
            input.raw.viewports.clear();
        });
        for _ in 0..3 {
            app.viewer = Some(Viewer { url: "offline-invalid-url".into(), local_path: None, zoom: 1., pan: Vec2::ZERO });
            let mut input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 700.))),
                ..Default::default()
            };
            input.viewports.get_mut(&egui::ViewportId::ROOT).unwrap().outer_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::ZERO));
            let _ = ctx.run(input.clone(), |ctx| app.draw_viewer(ctx));
            assert!(app.viewer.is_some());
            input.events.push(egui::Event::Key { key:egui::Key::Escape,physical_key:None,pressed:true,repeat:false,modifiers:egui::Modifiers::NONE });
            let _ = ctx.run(input, |ctx| app.draw_viewer(ctx));
            assert!(app.viewer.is_none());
            let mut release = egui::RawInput::default();
            release.events.push(egui::Event::Key { key:egui::Key::Escape,physical_key:None,pressed:false,repeat:false,modifiers:egui::Modifiers::NONE });
            let _ = ctx.run(release, |ctx| app.draw_viewer(ctx));
            drop(ctx.tex_manager().write().take_delta());
        }
    }

    #[test]
    fn integrated_viewer_closes_with_its_visible_cross() {
        let (mut app, _, _) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        app.pictures.seed_fixture(&ctx, "offline-viewer-fixture");
        app.viewer = Some(Viewer { url: "offline-viewer-fixture".into(), local_path: None, zoom: 1., pan: Vec2::ZERO });
        let frame = |app: &mut NotDiscordUi, events| ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100., 800.))),
            events, ..Default::default()
        }, |ctx| app.draw_viewer(ctx));
        for _ in 0..3 { frame(&mut app, vec![]); }
        let output = frame(&mut app, vec![]);
        let rect = ctx.memory(|memory| memory.area_rect(egui::Id::new("media-viewer"))).unwrap();
        let cross = output.shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::LineSegment { points, .. } if points[0].x > rect.right() - 40.
                && points[0].y < rect.top() + 45. && points[1].x > points[0].x
                && points[1].y > points[0].y => Some(points[0].lerp(points[1], 0.5)),
            _ => None,
        }).expect("Visible cross in the viewer title bar");
        for pressed in [true, false] { frame(&mut app, vec![egui::Event::PointerMoved(cross),
            egui::Event::PointerButton { pos: cross, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE }]); }
        assert!(app.viewer.is_none());
    }

    #[test]
    fn popup_keeps_first_row_and_footer_inside_small_and_normal_screens() {
        for size in [
            egui::vec2(1360., 860.),
            egui::vec2(1000., 650.),
            egui::vec2(420., 300.),
        ] {
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            for y in [60., size.y - 50.] {
                let search =
                    egui::Rect::from_min_size(egui::pos2(size.x - 340., y), egui::vec2(320., 32.));
                let popup = search_popup_rect(screen, search);
                assert!(screen.contains_rect(popup));
                assert!(popup.width() <= 410.);
                assert!(popup.height() >= 150.);
                // Heading/padding, one full 56px row and footer fit without
                // requiring the list to begin at a negative scroll position.
                assert!(popup.height() - 76. >= 56.);
                assert!(popup.bottom() <= search.top() - 4. || popup.top() >= search.bottom() + 4.);
            }
        }
    }

    #[test]
    fn viewer_fit_and_one_hundred_percent_are_distinct_and_bounded() {
        let natural = egui::vec2(1600., 1200.);
        let canvas = egui::vec2(800., 600.);
        let fit = viewer_fit(natural, canvas);
        assert!(fit < 0.5);
        assert!((natural * fit).x < canvas.x && (natural * fit).y < canvas.y);
        let mut viewer = Viewer {
            url: String::new(),
            local_path: None,
            zoom: 1.,
            pan: Vec2::ZERO,
        };
        zoom_viewer(&mut viewer, natural, canvas, 1. / fit, Vec2::ZERO);
        assert!((fit * viewer.zoom - 1.).abs() < 0.0001);
        zoom_viewer(&mut viewer, natural, canvas, 100000., Vec2::ZERO);
        assert!((fit * viewer.zoom - 8.).abs() < 0.0001);
    }

    #[test]
    fn viewer_zoom_preserves_pointer_anchor_and_pan_never_exposes_empty_edges() {
        let natural = egui::vec2(1600., 1200.);
        let canvas = egui::vec2(800., 600.);
        let mut viewer = Viewer {
            url: String::new(),
            local_path: None,
            zoom: 2.,
            pan: egui::vec2(30., 20.),
        };
        let anchor = egui::vec2(50., 30.);
        let point_before = (anchor - viewer.pan) / viewer.zoom;
        zoom_viewer(&mut viewer, natural, canvas, 3., anchor);
        let point_after = (anchor - viewer.pan) / viewer.zoom;
        assert!((point_before - point_after).length() < 0.001);
        viewer.pan = Vec2::splat(10000.);
        clamp_viewer_pan(&mut viewer, natural, canvas);
        let overflow = (natural * viewer_fit(natural, canvas) * viewer.zoom - canvas) * 0.5;
        assert!(viewer.pan.x <= overflow.x && viewer.pan.y <= overflow.y);
        viewer.zoom = 1.;
        clamp_viewer_pan(&mut viewer, natural, canvas);
        assert_eq!(viewer.pan, Vec2::ZERO);
    }

    #[test]
    fn original_file_name_keeps_type_without_url_query_or_path_characters() {
        assert_eq!(
            media_file_name(
                "https://cdn.discordapp.com/attachments/1/2/photo.jpg?ex=123",
                "imagen"
            ),
            "photo.jpg"
        );
        assert_eq!(
            media_file_name("https://tenor.com/view/example-gif-123", "imagen"),
            "animacion.gif"
        );
        assert_eq!(
            media_file_name("https://cdn.discordapp.com/a", "bad/name:*"),
            "badname.png"
        );
    }

    #[test]
    fn feedback_slot_is_shared_with_workers_without_clipboard_or_disk_operations() {
        let ctx = egui::Context::default();
        let worker = set_media_feedback(&ctx, "fixture", "Copiando", true, false);
        assert!(begin_media_operation(&ctx, "other", "Guardando").is_none());
        worker.lock().unwrap().text = "Copiada".into();
        assert_eq!(media_feedback(&ctx).lock().unwrap().text, "Copiada");
        worker.lock().unwrap().busy = false;
        assert!(begin_media_operation(&ctx, "other", "Guardando").is_some());
        set_media_feedback(&ctx, "other", "Guardando", true, false);
        assert_eq!(worker.lock().unwrap().url, "other");
    }
}

pub(super) fn viewer_fit(natural: Vec2, canvas: Vec2) -> f32 {
    ((canvas.x - 20.).max(1.) / natural.x.max(1.))
        .min((canvas.y - 20.).max(1.) / natural.y.max(1.))
        .min(1.)
        .max(0.0001)
}
pub(super) fn clamp_viewer_pan(viewer: &mut Viewer, natural: Vec2, canvas: Vec2) {
    let overflow =
        ((natural * viewer_fit(natural, canvas) * viewer.zoom - canvas) * 0.5).max(Vec2::ZERO);
    viewer.pan.x = viewer.pan.x.clamp(-overflow.x, overflow.x);
    viewer.pan.y = viewer.pan.y.clamp(-overflow.y, overflow.y);
}
/// A late original-canvas correction must not reset a user's zoom/pan or make
/// the already visible poster jump to the size of a budgeted playback bitmap.
fn rebase_viewer_geometry(viewer: &mut Viewer, previous: Vec2, natural: Vec2, canvas: Vec2) {
    if previous == natural { return; }
    let previous_extent = previous.max_elem().max(1.);
    let natural_extent = natural.max_elem().max(1.);
    let previous_scale = viewer_fit(previous, canvas) * viewer.zoom;
    let next_fit = viewer_fit(natural, canvas);
    viewer.zoom = (previous_scale * previous_extent / natural_extent)
        .clamp(next_fit.min(0.05), 8.) / next_fit;
    clamp_viewer_pan(viewer, natural, canvas);
}
pub(super) fn zoom_viewer(viewer: &mut Viewer, natural: Vec2, canvas: Vec2, requested: f32, anchor: Vec2) {
    let fit = viewer_fit(natural, canvas);
    let previous = viewer.zoom.max(0.0001);
    viewer.zoom = (requested * fit).clamp(fit.min(0.05), 8.) / fit;
    viewer.pan = anchor + (viewer.pan - anchor) * (viewer.zoom / previous);
    clamp_viewer_pan(viewer, natural, canvas);
}
#[derive(Clone, Default)]
struct MediaFeedback {
    url: String,
    text: String,
    busy: bool,
    error: bool,
}
type MediaFeedbackSlot = std::sync::Arc<std::sync::Mutex<MediaFeedback>>;
fn media_feedback(ctx: &egui::Context) -> MediaFeedbackSlot {
    ctx.data_mut(|data| {
        data.get_temp_mut_or_default::<MediaFeedbackSlot>(egui::Id::new("media-operation-feedback"))
            .clone()
    })
}
fn set_media_feedback(
    ctx: &egui::Context,
    url: &str,
    text: &str,
    busy: bool,
    error: bool,
) -> MediaFeedbackSlot {
    let slot = media_feedback(ctx);
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = MediaFeedback {
        url: url.into(),
        text: text.into(),
        busy,
        error,
    };
    ctx.request_repaint();
    slot
}
fn begin_media_operation(ctx: &egui::Context, url: &str, text: &str) -> Option<MediaFeedbackSlot> {
    let slot = media_feedback(ctx);
    {
        let mut feedback = slot.lock().unwrap_or_else(|e| e.into_inner());
        if feedback.busy {
            return None;
        }
        *feedback = MediaFeedback {
            url: url.into(),
            text: text.into(),
            busy: true,
            error: false,
        };
    }
    ctx.request_repaint();
    Some(slot)
}
fn media_file_name(url: &str, suggested: &str) -> String {
    if notdiscord_core::parsing::gif_page(url) {
        return "animacion.gif".into();
    }
    let candidate = if !suggested.is_empty() && suggested != "imagen" {
        suggested.to_string()
    } else {
        url::Url::parse(url)
            .ok()
            .and_then(|u| {
                u.path_segments()
                    .and_then(|mut p| p.next_back())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "imagen.png".into())
    };
    let candidate: String = candidate
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"/\\|?*".contains(*c))
        .take(140)
        .collect();
    if candidate.is_empty() {
        "imagen.png".into()
    } else if std::path::Path::new(&candidate).extension().is_none() {
        format!("{candidate}.png")
    } else {
        candidate
    }
}

impl NotDiscordUi {
    pub(super) fn clear_edit_prompt(&mut self, ctx: &egui::Context) {
        if matches!(&self.dialog, Some(Dialog::Prompt { action, .. }) if action.kind == "edit") {
            self.dialog = None;
            self.prompt.clear();
            self.dialog_error.clear();
        }
        ctx.data_mut(|data| {
            data.remove::<EditMentionDocument>(edit_document_id());
            data.remove::<egui::text_edit::TextEditState>(edit_text_id());
        });
    }

    pub(super) fn edit_result(&mut self, result: &Value) {
        let Some(error) = result["error"].as_str() else { return; };
        let Some(mut document) = self.ctx.data(|data| data.get_temp::<EditMentionDocument>(edit_document_id())) else { return; };
        let Some(pending) = &document.pending else { return; };
        // A generic error or a late reply to a closed/replaced editor must not
        // discard newer work or open another account's message.
        if !self.state.signed_in
            || self.state.current_user.as_ref().map(|user| user.id.as_str()) != Some(document.owner.as_str())
            || self.state.notification_generation != document.generation
            || s(result, "owner") != document.owner
            || result["generation"].as_u64() != Some(document.generation)
            || s(result, "submissionId") != pending.id
            || result["revision"].as_u64() != Some(pending.revision)
            || s(result, "channelId") != document.channel
            || s(result, "messageId") != document.message
            || !matches!(&self.dialog, Some(Dialog::Prompt { action, .. })
                if action.kind == "edit" && action.channel_id == document.channel && action.id == document.message)
        { return; }
        if error.is_empty() && document.draft.revision==pending.revision {
            let ctx = self.ctx.clone();
            self.clear_edit_prompt(&ctx);
        } else {
            document.pending = None;
            self.dialog_error = if error.is_empty() {"La revisión enviada se guardó. Hay cambios posteriores que todavía no se han enviado.".into()}else{error.into()};
            self.ctx.data_mut(|data| data.insert_temp(edit_document_id(), document));
        }
    }

    pub(super) fn background_blocked(&self) -> bool {
        !self.active_surfaces(&self.ctx).is_empty()
            || self.ctx.data(|data|data.get_temp::<u64>(egui::Id::new("overlay-dismissal-block")))
                == Some(self.ctx.cumulative_frame_nr())
    }
    pub(super) fn draw_modal_barrier(&self, ctx: &egui::Context) {
        if !self.background_blocked() { return; }
        let id = egui::Id::new("notdiscord-modal-background");
        // The backdrop may be raised when clicked. Its order must remain below
        // foreground modal windows even after an outside click; otherwise it
        // covers the dialog and intercepts its confirmation/input controls.
        let layer = egui::LayerId::new(egui::Order::Middle, id);
        let rect = ctx.content_rect();
        ctx.memory_mut(|memory| memory.set_modal_layer(layer));
        egui::Area::new(id)
            .order(egui::Order::Middle)
            .fixed_pos(rect.min)
            .movable(false)
            .interactable(true)
            .sense(egui::Sense::click_and_drag())
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                ui.allocate_rect(rect, egui::Sense::click_and_drag());
                ui.painter().rect_filled(rect, 0., egui::Color32::from_black_alpha(60));
            });
        // This layer only intercepts input. Carets, animation, asynchronous
        // results and their deadlines retain responsibility for wakeups.
    }
    fn draw_edit_prompt(&mut self, ctx: &egui::Context, state: &AppSnapshot, title: &str, description: &str, action: &UiAction, open: &mut bool) -> bool {
        let owner = state.current_user.as_ref().map_or("", |user| user.id.as_str());
        let message = state.messages.iter().chain(state.pinned_messages.iter())
            .find(|message| message.id == action.id && message.channel_id == action.channel_id);
        let explicit = message.map_or(&[][..], |message| message.mentions.as_slice());
        let games = message.map_or(&[][..], |message| message.mention_games.as_slice());
        let mut opened = false;
        let mut document = ctx.data_mut(|data| data.remove_temp::<EditMentionDocument>(edit_document_id()))
            .filter(|document| document.message == action.id && document.channel == action.channel_id
                && document.owner == owner && document.generation == state.notification_generation)
            .unwrap_or_else(|| {
                opened = true;
                EditMentionDocument {
                    message: action.id.clone(), channel: action.channel_id.clone(),
                    owner: owner.into(), generation: state.notification_generation,
                    draft: mentions::from_source(&self.prompt, explicit, state, |id| self.game_mentions.known(id, games)),
                    pending: None,
                    versions: Default::default(),
                }
            });
        let old = document.draft.text.clone();
        if mentions::refresh_names(&mut document.draft, explicit, state) {
            if let Some(mut editor) = egui::TextEdit::load_state(ctx, edit_text_id()) {
                if let Some(mut range) = editor.cursor.char_range() {
                    range.primary.index = remap_cursor(&old, &document.draft.text, range.primary.index);
                    range.secondary.index = remap_cursor(&old, &document.draft.text, range.secondary.index);
                    editor.cursor.set_char_range(Some(range));
                    editor.store(ctx, edit_text_id());
                }
            }
        }
        let allow_restricted = state.game_mentions_nsfw_allowed;
        let ime_active = !opened && chat::composer_ime_active(ctx);
        let (games_changed, redacted) = mentions::refresh_games(ctx, edit_text_id(), &mut document.draft, allow_restricted,
            |id| (!ime_active).then(|| self.game_mentions.known(id, games)).flatten());
        if redacted || !allow_restricted && document.versions.reveals_restricted_game() {
            mentions::clear_undo(ctx, edit_text_id());
            document.versions = Default::default();
        }
        if opened || games_changed { self.ensure_script_fonts(cjk_scripts(&document.draft.text)); }
        let mut cancel = false;
        let tail_budget=self.draft_input_limit(&document.draft,None,document.history_reserve()).saturating_sub(document.draft.text.len());
        let enter_tail=document.pending.is_none().then(||super::input_ownership::take_edit_submit(ctx,edit_text_id(),tail_budget)).flatten();
        let enter=enter_tail.is_some();
        let tail_bytes=enter_tail.as_ref().map_or(0,String::len);
        centered_dialog(ctx, title, "edit-message-dialog", egui::vec2(680., 480.))
            .vscroll(false).open(open).show(ctx, |ui| {
                ui.label(description);
                let row = dialog_action_height(ui);
                let note = mentions::broadcast_note(&document.draft.text, state);
                let footer_height = row + ui.spacing().item_spacing.y + if note.is_some() { 58. } else { 22. };
                let (mut body, mut footer) = dialog_content_and_footer(ui, footer_height);
                let size = self.prefs.chat_size;
                let ink = self.theme.ink;
                let allow_broadcast = mentions::everyone_allowed(state);
                let spans = document.draft.mentions.clone();
                let byte_limit = self.draft_input_limit(&document.draft, None,
                    document.history_reserve()).saturating_sub(tail_bytes).max(document.draft.text.len());
                let backup = super::text_budget::EditorBackup::new(ctx, edit_text_id(), document.draft.text.len(), byte_limit);
                let mut outcome = None;
                let undo_or_redo = mentions::undo_or_redo(ctx);
                let mut layouter = |ui: &egui::Ui, text: &dyn egui::TextBuffer, width: f32| {
                    let job = mentions::editor_job_cached(ui.ctx(), text.as_str(), &spans, size, ink, allow_broadcast, width);
                    ui.fonts_mut(|fonts| fonts.layout_job(job))
                };
                let height = body.available_height().max(1.);
                theme::vertical_scroll(&mut body).id_salt("edit-message-scroll")
                    .max_height(height).min_scrolled_height(0.).auto_shrink([false, false])
                    .show(&mut body, |ui| {
                        ui.add_enabled_ui(document.pending.is_none(), |ui| {
                            let mut buffer = super::text_budget::Buffer::new(&mut document.draft.text, byte_limit);
                            ui.add(bordered(egui::TextEdit::multiline(&mut buffer)
                                .id(edit_text_id()).font(egui::FontId::proportional(size))
                                .desired_width(ui.available_width()).desired_rows(8).layouter(&mut layouter)).focus_id(edit_text_id()));
                            outcome = Some(buffer.finish());
                        });
                    });
                let outcome = outcome.unwrap_or(super::text_budget::Outcome { before: None, rejected: false });
                if outcome.rejected {
                    backup.restore(ctx, edit_text_id());
                    self.dialog_error = super::text_budget::ERROR.into();
                }
                if let Some(before) = outcome.before.filter(|before| before != &document.draft.text) {
                    let restored = undo_or_redo.then(|| document.versions.restore(&document.draft.text)).flatten();
                    if let Some(spans) = restored { document.draft.mentions = spans; }
                    else { mentions::adjust(&before, &document.draft.text, &mut document.draft.mentions); }
                    let reserve = document.history_reserve();
                    document.versions.remember(&before, &spans, reserve);
                    document.versions.remember(&document.draft.text, &document.draft.mentions, reserve);
                    document.draft.revision = document.draft.revision.saturating_add(1);
                }
                // Fixed actions are laid out from the bottom, ahead of any
                // explanatory text. Long content/status never moves them.
                footer.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    let content = chat::submission_content(&document.draft).and_then(|content| {
                        state.upload_limit.validate_content(&content)?;
                        Ok(content)
                    });
                    let pending = document.pending.is_some();
                    dialog_action_row(ui, |ui| {
                        if (ui.add_enabled(content.is_ok() && !pending, egui::Button::new(if pending { "Guardando…" } else { "Continuar" })).clicked() || enter)
                            && content.is_ok() && !pending && !outcome.rejected {
                            let mut request = action.clone();
                            request.text = mentions::outgoing(&document.draft);
                            let submission = uuid::Uuid::new_v4().simple().to_string();
                            request.extra = serde_json::json!({"editSubmissionId":submission,
                                "editAccountId":document.owner,"editGeneration":document.generation,
                                "editRevision":document.draft.revision}).to_string();
                            if self.command.send(request).is_ok() {
                                document.pending = Some(EditSubmission { id: submission, revision: document.draft.revision });
                                self.dialog_error.clear();
                            }
                            else { self.dialog_error = "El servicio de la aplicación se cerró.".into(); }
                        }
                        if ui.button(if pending { "Cerrar" } else { "Cancelar" })
                            .on_hover_text(if pending { "Cierra el editor; la operación ya enviada puede completarse y no se cancela." } else { "Descartar los cambios del editor." })
                            .clicked() { cancel = true; }
                    });
                    if let Some(note) = note { ui.add(egui::Label::new(RichText::new(note).size(12.).color(self.theme.muted)).truncate()).on_hover_text(note); }
                    if !self.dialog_error.is_empty() {
                        ui.add(egui::Label::new(RichText::new(&self.dialog_error).color(Color32::from_rgb(242, 63, 67))).truncate()).on_hover_text(&self.dialog_error);
                    }
                    else if let Err(error) = &content {
                        ui.add(egui::Label::new(RichText::new(error).color(Color32::from_rgb(242, 63, 67))).truncate()).on_hover_text(error);
                    }
                    else if pending { ui.small("Esperando confirmación; el texto se conserva hasta recibir el resultado."); }
                    else { ui.small(format!("{} / {}", content.as_ref().map_or(0,|text| text.encode_utf16().count()), state.upload_limit.message_char_limit())); }
                });
            });
        if let Some(tail)=enter_tail.filter(|tail|!tail.is_empty()) {
            let before=document.draft.text.clone();
            let old_mentions=document.draft.mentions.clone();
            let mut editor=egui::TextEdit::load_state(ctx,edit_text_id()).unwrap_or_default();
            let cursor=editor.cursor.char_range().map_or(document.draft.text.chars().count(),|range|range.primary.index);
            chat::restore_post_send_text(&mut document.draft,&tail,cursor);
            let reserve = document.history_reserve();
            document.versions.remember(&before, &old_mentions, reserve);
            document.versions.remember(&document.draft.text, &document.draft.mentions, reserve);
            editor.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(cursor+tail.chars().count()))));
            editor.store(ctx,edit_text_id());
        }
        self.prompt = document.draft.text.clone();
        if cancel { *open = false; }
        if *open { ctx.data_mut(|data| data.insert_temp(edit_document_id(), document)); }
        else {
            self.prompt = String::new();
            ctx.data_mut(|data| data.remove::<egui::text_edit::TextEditState>(edit_text_id()));
        }
        false
    }
    pub(super) fn draw_dialog(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        self.draw_search_popup(ctx, state);
        if !matches!(&self.dialog, Some(Dialog::Prompt { action, .. }) if action.kind == "edit") {
            ctx.data_mut(|data| {
                data.remove::<EditMentionDocument>(edit_document_id());
                data.remove::<egui::text_edit::TextEditState>(edit_text_id());
            });
        }
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        let mut open = true;
        match dialog {
            Dialog::GameProfile(id) => self.draw_game_profile(ctx, state, &id, &mut open),
            Dialog::GuildInvite(guild) => {
                let mut done = false;
                centered_dialog(
                    ctx,
                    "Invitar a personas al servidor",
                    "guild-invite-dialog",
                    egui::vec2(470., 500.),
                )
                .open(&mut open)
                .show(ctx, |ui| {
                    ui.label("Elige un canal para crear una invitación válida durante 24 horas.");
                    let channels = field(&self.dialog_data, "channels")
                        .and_then(|v| serde_json::from_value::<Vec<NavItem>>(v.clone()).ok())
                        .unwrap_or_default();
                    theme::vertical_scroll(ui)
                        .max_height(350.)
                        .show(ui, |ui| {
                            for channel in channels {
                                ui.selectable_value(
                                    &mut self.prompt,
                                    channel.id,
                                    format!("# {}", channel.name),
                                );
                            }
                        });
                    if ui
                        .add_enabled(
                            !self.prompt.is_empty(),
                            egui::Button::new("Crear invitación al canal seleccionado"),
                        )
                        .clicked()
                    {
                        self.send("create-guild-invite", self.prompt.clone(), guild, "", "");
                        done = true;
                    }
                });
                if done {
                    self.dialog = None;
                }
            }
            Dialog::Members => {
                let shown = centered_dialog(
                    ctx,
                    "Miembros del canal",
                    "channel-members-dialog",
                    egui::vec2(360., 560.),
                )
                .open(&mut open)
                .show(ctx, |ui| self.draw_members(ui, state));
                if open && shown.is_some() {
                    member_demand::drawn(ctx, true);
                }
            }
            Dialog::DmProfile => {
                centered_dialog(ctx, "Perfil", "dm-profile-dialog", egui::vec2(370., 600.))
                    .open(&mut open)
                    .show(ctx, |ui| self.draw_dm_sidebar(ui, state));
            }
            Dialog::Settings => self.draw_appearance_settings(ctx, state, &mut open),
            Dialog::Sounds => self.draw_sound_settings(ctx, &mut open),
            Dialog::Soundboard => self.draw_soundboard(ctx, state, &mut open),
            Dialog::Sources => {open=self.draw_source_selector(ctx,state);}
            Dialog::Cameras | Dialog::CamerasPreview => {open=self.draw_camera_selector(ctx,state,matches!(dialog,Dialog::CamerasPreview));}
            Dialog::Media => self.draw_media_settings(ctx, state),
            Dialog::Prompt {
                title,
                description,
                action,
                multiline,
            } => {
                let mut submit = false;
                let mut next_dialog = None;
                if action.kind == "edit" {
                    submit = self.draw_edit_prompt(ctx, state, &title, &description, &action, &mut open);
                } else {
                centered_dialog(
                    ctx,
                    title,
                    "prompt-dialog",
                    egui::vec2(
                        470.,
                        if action.kind == "group-add" {
                            500.
                        } else if multiline {
                            360.
                        } else {
                            200.
                        },
                    ),
                )
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label(description);
                    if action.kind == "group-add" {
                        theme::vertical_scroll(ui)
                            .max_height(350.)
                            .show(ui, |ui| {
                                for person in &state.group_recipient_candidates {
                                    if self.person_selection_row(ui, person).clicked() {
                                        self.send(
                                            "group-add",
                                            &person.id,
                                            "",
                                            "",
                                            &state.selected_channel_id,
                                        );
                                        submit = true;
                                    }
                                }
                            });
                    } else {
                        let field_id=egui::Id::new(("prompt-primary",&action.kind,&action.id,&action.channel_id));
                        let enter=!multiline && super::input_ownership::take_submit(ctx,field_id);
                        if multiline {
                            ui.add_sized(
                                [ui.available_width(), 140.],
                                bordered(egui::TextEdit::multiline(&mut self.prompt).id(field_id)
                                    .char_limit(moderation::prompt_limit(&action).unwrap_or(usize::MAX))).focus_id(field_id),
                            );
                        } else {
                            ui.add(bordered(egui::TextEdit::singleline(&mut self.prompt).id(field_id)
                                .char_limit(moderation::prompt_limit(&action).unwrap_or(usize::MAX))).focus_id(field_id));
                        }
                        let policy_error = moderation::action_error(&action, state);
                        let field_error = moderation::prompt_error(&action,&self.prompt);
                        if let Some(limit) = moderation::prompt_limit(&action) {ui.small(format!("{} / {limit}",self.prompt.chars().count()));}
                        if let Some(error) = &policy_error {ui.add(egui::Label::new(error).wrap());}
                        if let Some(error) = &field_error {ui.add(egui::Label::new(error).wrap());}
                        if action.kind=="member-moderation" && !self.dialog_error.is_empty() {ui.colored_label(self.theme.accent,&self.dialog_error);}
                        if (ui.add_enabled(policy_error.is_none()&&field_error.is_none(),theme::primary(&self.theme, "Continuar")).clicked() || enter)
                            && policy_error.is_none() && field_error.is_none() {
                            if action.kind == "member-moderation" {
                                match self.member_moderation_submission(&action,state) {
                                    Ok((action,confirmation)) => {
                                        if confirmation.is_none() {let _=self.command.send(action);}
                                        next_dialog=confirmation;submit=true;
                                    }
                                    Err(error)=>self.dialog_error=error,
                                }
                            } else {
                                let mut action = action.clone();action.text = self.prompt.clone();
                                let _ = self.command.send(action);submit = true;
                            }
                        }
                    }
                });
                }
                if submit {
                    self.dialog = next_dialog;
                }
            }
            Dialog::Confirm {
                title,
                description,
                action,
            } => {
                let mut done = false;
                centered_dialog(ctx, title, "confirmation-dialog", egui::vec2(470., 220.))
                    .open(&mut open)
                    .collapsible(false)
                    .show(ctx, |ui| {
                        ui.label(description);
                        let policy_error=moderation::action_error(&action,state)
                            .or_else(||group_members::action_error(&action,state));
                        if let Some(error)=&policy_error {ui.add(egui::Label::new(error).wrap());}
                        ui.add_space(15.);
                        ui.horizontal(|ui| {
                            if ui.button("Cancelar").clicked() {
                                done = true;
                            }
                            if ui
                                .add_enabled(policy_error.is_none(),egui::Button::new(RichText::new("Confirmar").color(
                                    if matches!(action.kind.as_str(),"delete"|"remove-group-member") || action.kind=="member-moderation" && matches!(action.extra.as_str(),"kick"|"ban") {
                                        Color32::from_rgb(242, 63, 67)
                                    } else {
                                        self.theme.ink
                                    },
                                )))
                                .clicked()
                            {
                                let _ = self.command.send(action);
                                done = true;
                            }
                        });
                    });
                if done {
                    self.dialog = None;
                }
            }
            Dialog::Forward(message) => {
                let mut done = false;
                let result=self.forward_result.clone();
                let finished=result["sent"].as_u64().is_some_and(|sent|sent>0)||result["partial"]==true;
                let locked=self.forward_pending||finished;
                centered_dialog(
                    ctx,
                    "Reenviar mensaje",
                    "forward-dialog",
                    egui::vec2(520., 570.),
                )
                .vscroll(false)
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.label("Elige hasta diez destinos y confirma el reenvío.");
                    let row = dialog_action_height(ui);
                    let send_height = ui.fonts_mut(|fonts| fonts.layout(
                        "Reenviar a los destinos seleccionados".into(),
                        egui::TextStyle::Button.resolve(ui.style()), self.theme.ink,
                        (ui.available_width() - ui.spacing().button_padding.x * 2.).max(1.),
                    )).size().y + ui.spacing().button_padding.y * 2.;
                    let footer_height = send_height + row + 26. + ui.spacing().item_spacing.y * 2.;
                    let (mut content, mut footer) = dialog_content_and_footer(ui, footer_height);
                    let height = content.available_height().max(1.);
                    theme::vertical_scroll(&mut content).id_salt("forward-content")
                        .max_height(height).min_scrolled_height(0.).auto_shrink([false, false])
                        .show(&mut content, |ui| {
                    ui.add_enabled_ui(!locked,|ui|{
                    let old = self.forward_scope.clone();
                    egui::ComboBox::from_label("Destino")
                        .selected_text(if self.forward_scope.is_empty() {
                            "Conversaciones"
                        } else {
                            state
                                .guilds
                                .iter()
                                .find(|g| g.id == self.forward_scope)
                                .map(|g| g.name.as_str())
                                .unwrap_or("Servidor")
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.forward_scope,
                                String::new(),
                                "Conversaciones",
                            );
                            for guild in &state.guilds {
                                ui.selectable_value(
                                    &mut self.forward_scope,
                                    guild.id.clone(),
                                    &guild.name,
                                );
                            }
                        });
                    if self.forward_scope != old {
                        if self.forward_scope.is_empty() {
                            self.forward_targets = state.direct_messages.clone();
                        } else {
                            self.forward_targets.clear();
                            self.send("forward-channels", self.forward_scope.clone(), "", "", "");
                        }
                    }
                    ui.add(bordered(egui::TextEdit::singleline(&mut self.forward_query).hint_text("Buscar destino")));
                    let targets = std::mem::take(&mut self.forward_targets);
                    let forward_query = self.forward_query.to_lowercase();
                            for item in targets
                                .iter()
                                .filter(|n| n.name.to_lowercase().contains(&forward_query))
                            {
                                if matches!(item.kind.as_str(), "category" | "section") {
                                    continue;
                                }
                                let allowed = item
                                    .access
                                    .as_ref()
                                    .map(|a| a.can_view && a.can_send)
                                    .unwrap_or(true);
                                let mut selected = self.forward_selected.contains(&item.id);
                                ui.horizontal(|ui| {
                                    self.nav_avatar(ui, item, 32.);
                                    if ui
                                        .add_enabled(
                                            allowed
                                                && (selected || self.forward_selected.len() < 10),
                                            egui::Checkbox::new(&mut selected, &item.name),
                                        )
                                        .changed()
                                    {
                                        if selected {
                                            self.forward_selected.push(item.id.clone());
                                        } else {
                                            self.forward_selected.retain(|x| x != &item.id);
                                        }
                                    }
                                    if !allowed {
                                        ui.small("Sin permiso de envío");
                                    }
                                });
                            }
                    self.forward_targets = targets;
                    });
                    if self.forward_pending {ui.horizontal(|ui|{ui.spinner();ui.label("Reenviando mensaje…");});}
                    else if result["sent"].as_u64().is_some() {
                        let sent=result["sent"].as_u64().unwrap_or(0);let total=result["total"].as_u64().unwrap_or(self.forward_selected.len() as u64);
                        if result["partial"]==true {ui.label(format!("Se reenviaron {sent} de {total} destinos. Los envíos confirmados no se repetirán."));}
                        else if sent>0 {ui.colored_label(self.theme.accent,format!("Mensaje reenviado a {sent} destino(s)."));}
                    }
                    if !self.forward_pending && !s(&result,"error").is_empty(){ui.add(egui::Label::new(s(&result,"error")).wrap());}
                    });
                    footer.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if ui.button("Cerrar").clicked(){done=true;}
                    if ui
                        .add_enabled_ui(!locked && !self.forward_selected.is_empty() && message.channel_id==state.selected_channel_id,
                            |ui| ui.add_sized([ui.available_width(), send_height], egui::Button::new("Reenviar a los destinos seleccionados")))
                        .inner
                        .clicked()
                    {
                        let action=UiAction {
                                kind: "forward-many".into(),
                                id: message.id.clone(),
                                text: serde_json::to_string(&self.forward_selected)
                                    .unwrap_or_default(),
                                channel_id: message.channel_id.clone(),
                                ..Default::default()
                            };
                        self.forward_pending=true;
                        self.forward_result=serde_json::json!({"channel_id":message.channel_id,"message_id":message.id});
                        if self.command.send(action).is_err(){self.forward_pending=false;self.forward_result=serde_json::json!({"channel_id":message.channel_id,"message_id":message.id,"sent":0,"total":self.forward_selected.len(),"partial":false,"error":"El servicio de la aplicación se cerró."});}
                    }
                    ui.label(format!("{} / 10 destinos", self.forward_selected.len()));
                    });
                });
                if done{self.dialog=None;}
            }
            Dialog::Invite(code) => {
                let mut accepted = false;
                centered_dialog(
                    ctx,
                    "Revisar invitación en Discord",
                    "accept-invite-dialog",
                    egui::vec2(440., 250.),
                )
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    let guild = field(&self.dialog_data, "guild").unwrap_or(&self.dialog_data);
                    let name = s(guild, "name");
                    ui.heading(if name.is_empty() { "Invitación de servidor" } else { name });
                    ui.label("Discord abrirá esta invitación en tu navegador. Allí podrás revisarla y decidir si quieres unirte.");
                    if ui.button("Continuar en Discord").clicked() {
                        self.send("invite-accept", &code, "", "", "");
                        accepted = true;
                    }
                });
                if accepted {
                    self.dialog = None;
                }
            }
        }
        if !open {
            self.color_editor = None;
            if let Some(backup) = self.settings_backup.take() {
                self.prefs = backup;
                self.theme = Theme::from_preferences(&self.prefs);
                self.theme.apply(ctx, &self.prefs);
            }
            self.dialog = None;
        }
    }
    fn refresh_search_suggestions(&mut self, state: &AppSnapshot) -> bool {
        use notdiscord_core::search::{self, SearchContext};
        let signature = format!(
            "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
            self.search,
            self.search_cursor,
            state.selected_channel_id,
            state.presence_version,
            state.search_people.len(),
            state.channels.len(),
            state.notification_generation,
            state.current_user.as_ref().map_or("",|person|person.id.as_str())
        );
        let reset_scroll = signature != self.search_signature;
        if reset_scroll {
            let context = SearchContext {
                current_user_id: state
                    .current_user
                    .as_ref()
                    .map(|p| p.id.clone())
                    .unwrap_or_default(),
                people: state.search_people.iter().take(2000).cloned().collect(),
                channels: state
                    .channels
                    .iter()
                    .filter(|c| c.kind == "text" && c.access.as_ref().is_some_and(|a| a.can_view))
                    .take(2000)
                    .cloned()
                    .collect(),
            };
            self.search_suggestions = search::suggest(
                &self.search,
                search::char_to_byte(&self.search, self.search_cursor),
                &context,
                Some(chrono::Local::now().date_naive()),
            );
            self.search_signature = signature;
        }
        reset_scroll
    }
    fn draw_search_popup(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        if self.dialog.is_some() || self.picker.is_some() || self.viewer.is_some() || crate::diagnostics::is_open(ctx) {
            self.search_open = false;
        }
        let open_id = egui::Id::new("search-modal-was-open");
        let keyboard_id = egui::Id::new("search-keyboard");
        if !self.search_open {
            ctx.data_mut(|data| {data.remove::<bool>(open_id);data.remove::<SearchKeyboard>(keyboard_id);});
            return;
        }
        let newly_opened = ctx.data_mut(|data| {
            let previous = data.get_temp::<bool>(open_id).unwrap_or(false);
            data.insert_temp(open_id, true);
            !previous
        });
        use notdiscord_core::search;
        let scope=egui::Id::new((&state.selected_channel_id,state.notification_generation,
            state.current_user.as_ref().map(|person|person.id.as_str())));
        let mut keyboard=ctx.data(|data|data.get_temp::<SearchKeyboard>(keyboard_id)).unwrap_or_default();
        if newly_opened || keyboard.scope!=Some(scope) {
            keyboard=SearchKeyboard {scope:Some(scope),..Default::default()};
        }
        let ime_active=chat::composer_ime_active(ctx);
        let input_id=egui::Id::new("search-filter-input");
        let defer_header=newly_opened && ctx.data(|data|data.get_temp::<u64>(egui::Id::new("search-header-input-frame")))
            ==Some(ctx.cumulative_frame_nr());
        if newly_opened {
            let range=egui::TextEdit::load_state(ctx,egui::Id::new("message-search"))
                .and_then(|state|state.cursor.char_range())
                .unwrap_or_else(||egui::text::CCursorRange::one(egui::text::CCursor::new(self.search_cursor)));
            let mut edit=egui::TextEdit::load_state(ctx,input_id).unwrap_or_default();
            edit.cursor.set_char_range(Some(range));edit.store(ctx,input_id);
        }
        let keyboard_available=ctx.input(|input|input.focused && !input.pointer.any_down())
            && !egui::Popup::is_any_open(ctx);
        let focus=ctx.memory(|memory|memory.focused());
        if !defer_header && keyboard_available
            && (newly_opened || focus.is_none_or(|focus|focus==input_id) && ctx.input(search_editing_input)) {
            // Focus before TextEdit consumes this frame's input. The header
            // handoff is deferred when it already processed these same events.
            ctx.memory_mut(|memory|memory.request_focus(input_id));
        }
        let initial_focus=ctx.data(|data|data.get_temp::<(u64,Option<egui::Id>)>(egui::Id::new("composer-frame-focus")))
            .filter(|(frame,_)|*frame==ctx.cumulative_frame_nr()).and_then(|(_,focus)|focus);
        let editor_owned=ctx.memory(|memory|memory.has_focus(input_id)) || initial_focus==Some(input_id);
        let navigation=keyboard_available && editor_owned && !defer_header && !ime_active;
        let (down,up,tab,enter)=if navigation {ctx.input_mut(|input|(
            consume_search_key(input,egui::Key::ArrowDown),
            consume_search_key(input,egui::Key::ArrowUp),
            keyboard.selected.is_some() && consume_search_key(input,egui::Key::Tab),
            consume_search_key(input,egui::Key::Enter),
        ))}else{(false,false,false,false)};
        if down||up||tab||enter {
            // Focus traversal is computed from raw events at begin_pass.
            // Consuming Tab alone cannot undo it; keep this editor as owner
            // before it handles any text from the same batch.
            ctx.memory_mut(|memory|{memory.move_focus(egui::FocusDirection::None);memory.request_focus(input_id);});
        }
        let popup_rect = search_popup_rect(ctx.content_rect(), self.search_rect);
        let mut chosen = None;
        let popup = egui::Window::new("Filtros de búsqueda")
            .order(egui::Order::Foreground)
            .id(egui::Id::new("search-completion"))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .fixed_pos(popup_rect.min)
            .fixed_size(popup_rect.size())
            .constrain_to(ctx.content_rect().shrink(4.))
            .show(ctx, |ui| {
                let input = ui.add_sized([ui.available_width(), 32.], bordered(
                    egui::TextEdit::singleline(&mut self.search)
                        .id(input_id)
                        .hint_text("Escribe o combina filtros…"),
                ).focus_id(input_id));
                if defer_header { input.request_focus(); }
                self.search_focused = input.has_focus();
                if let Some(cursor) = egui::TextEdit::load_state(ctx, input.id)
                    .and_then(|state| state.cursor.char_range()) {
                    self.search_cursor = cursor.primary.index;
                }
                let reset_scroll=self.refresh_search_suggestions(state);
                if reset_scroll {keyboard.selected=None;}
                let suggestions=self.search_suggestions.clone();
                let basic=search::at(&self.search,search::char_to_byte(&self.search,self.search_cursor)).is_none();
                let more_id=ui.make_persistent_id("search-more-filters");
                let expanded=egui::collapsing_header::CollapsingState::load_with_default_open(ctx,more_id,false).is_open();
                let count=suggestions.len().min(if basic && !expanded {4}else{100});
                keyboard.selected=keyboard.selected.filter(|index|*index<count);
                if count>0 {
                    if down {keyboard.selected=Some(keyboard.selected.map_or(0,|index|(index+1).min(count-1)));}
                    if up {keyboard.selected=Some(keyboard.selected.map_or(count-1,|index|index.saturating_sub(1)));}
                }
                if (tab || enter) && let Some(suggestion)=keyboard.selected.and_then(|index|suggestions.get(index)) {
                    chosen=Some((suggestion.key.clone(),suggestion.value.clone()));
                }
                let submit=enter && chosen.is_none();
                ui.separator();
                ui.label(RichText::new("Filtros").strong().color(self.theme.muted));
                let footer_height=dialog_action_height(ui)+ui.spacing().item_spacing.y*3.+6.;
                let mut scroll = theme::vertical_scroll(ui)
                    .id_salt("search-filter-suggestions")
                    .max_height((ui.available_height() - footer_height).max(1.))
                    .auto_shrink([false, false]);
                if reset_scroll {
                    scroll = scroll.vertical_scroll_offset(0.);
                }
                scroll.show(ui, |ui| {
                    for (index, suggestion) in
                        suggestions
                            .iter()
                            .enumerate()
                            .take(if basic { 4 } else { 100 })
                    {
                        if index>0 {ui.separator();}
                        let response = self.search_suggestion_row(ui, suggestion, state, keyboard.selected==Some(index));
                        if (down||up) && keyboard.selected==Some(index) {response.scroll_to_me(Some(egui::Align::Center));}
                        if response.hovered() && ui.input(|input|input.pointer.delta()!=egui::Vec2::ZERO) {keyboard.selected=Some(index);}
                        if response.clicked() {
                            chosen = Some((suggestion.key.clone(), suggestion.value.clone()));
                        }
                    }
                    if basic {
                        ui.separator();
                        egui::CollapsingHeader::new(
                            "Más filtros · fechas, fijados y tipo de autor",
                        )
                        .id_salt("search-more-filters")
                        .show(ui, |ui| {
                            for (index,suggestion) in suggestions.iter().enumerate().skip(4).take(96) {
                                if index>4 {ui.separator();}
                                let response=self.search_suggestion_row(ui, suggestion, state, keyboard.selected==Some(index));
                                if (down||up) && keyboard.selected==Some(index) {response.scroll_to_me(Some(egui::Align::Center));}
                                if response.hovered() && ui.input(|input|input.pointer.delta()!=egui::Vec2::ZERO) {keyboard.selected=Some(index);}
                                if response.clicked() {
                                    chosen =
                                        Some((suggestion.key.clone(), suggestion.value.clone()));
                                }
                            }
                            ui.separator();
                            for (value, label) in [
                                ("user", "Personas"),
                                ("bot", "Bots"),
                                ("webhook", "Webhooks"),
                            ] {
                                if ui.button(format!("Tipo de autor: {label}")).clicked() {
                                    chosen = Some(("author".into(), value.into()));
                                }
                            }
                        });
                    }
                    if suggestions.is_empty() {
                        ui.label("Sin coincidencias. Escribe el nombre, ID o valor del filtro.");
                    }
                });
                ui.separator();
                if ui.add(theme::primary(&self.theme, "Buscar con estos filtros")).clicked() || submit {
                    self.send(
                        "search",
                        "",
                        self.search.clone(),
                        "",
                        &state.selected_channel_id,
                    );
                    self.search_open = false;
                }
            });
        if let Some((key, value)) = chosen {
            let (text, caret) = search::complete(
                &self.search,
                search::char_to_byte(&self.search, self.search_cursor),
                &key,
                &value,
            );
            self.search = text;
            self.search_cursor = search::byte_to_char(&self.search, caret);
            let id = egui::Id::new("search-filter-input");
            let mut edit = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
            edit.cursor
                .set_char_range(Some(egui::text::CCursorRange::one(
                    egui::text::CCursor::new(self.search_cursor),
                )));
            edit.store(ctx, id);
            ctx.memory_mut(|m| m.request_focus(id));
            self.search_signature.clear();
            keyboard.selected=None;
        }
        if ctx.input(|i| !ime_active && i.key_pressed(egui::Key::Escape) || !i.focused) {
            self.search_open = false;
        }
        if let Some(popup) = popup {
            if ctx.input(|i| {
                i.pointer.any_pressed()
                    && i.pointer.interact_pos().is_some_and(|p| {
                        !popup.response.rect.contains(p) && !self.search_rect.contains(p)
                    })
            }) {
                self.search_open = false;
            }
        }
        ctx.data_mut(|data| {
            if self.search_open {data.insert_temp(keyboard_id,keyboard);}
            else {data.remove::<bool>(open_id);data.remove::<SearchKeyboard>(keyboard_id);}
        });
    }
    fn search_suggestion_row(
        &mut self,
        ui: &mut egui::Ui,
        suggestion: &notdiscord_core::search::SearchSuggestion,
        state: &AppSnapshot,
        selected: bool,
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.), 56.),
            egui::Sense::click(),
        );
        let visuals = ui.style().interact(&response);
        ui.painter().rect_filled(rect, 5., if selected {self.theme.selected}else{visuals.weak_bg_fill});
        let person = if matches!(suggestion.key.as_str(), "from" | "mentions") {
            if suggestion.value == "me" {
                state.current_user.as_ref()
            } else {
                state
                    .search_people
                    .iter()
                    .find(|p| p.id == suggestion.value)
            }
        } else {
            None
        };
        let title = person
            .filter(|p| !p.name.is_empty())
            .map(|p| {
                if suggestion.value == "me" {
                    format!("Yo · {}", p.name)
                } else {
                    p.name.clone()
                }
            })
            .unwrap_or_else(|| suggestion.title.clone());
        let description = person
            .filter(|p| !p.username.is_empty())
            .map(|p| {
                if suggestion.value == "me" {
                    format!("@{} · Tu cuenta", p.username)
                } else {
                    format!("@{}", p.username)
                }
            })
            .unwrap_or_else(|| suggestion.description.clone());
        let mut left = rect.left() + 10.;
        if matches!(suggestion.key.as_str(), "from" | "mentions") && !suggestion.value.is_empty() {
            let avatar = egui::Rect::from_min_size(
                egui::pos2(left, rect.center().y - 18.),
                Vec2::splat(36.),
            );
            let placeholder = Person {
                id: suggestion.value.clone(),
                name: suggestion.title.clone(),
                ..Default::default()
            };
            self.pictures
                .paint_avatar(ui, avatar, person.unwrap_or(&placeholder));
            left = avatar.right() + 10.;
        }
        let text_rect = egui::Rect::from_min_max(
            egui::pos2(left, rect.top()),
            rect.right_bottom() - egui::vec2(8., 0.),
        );
        let painter = ui
            .painter()
            .with_clip_rect(text_rect.intersect(ui.clip_rect()));
        painter.text(
            egui::pos2(left, rect.top() + 10.),
            egui::Align2::LEFT_TOP,
            &title,
            egui::FontId::proportional(15.),
            self.theme.ink,
        );
        painter.text(
            egui::pos2(left, rect.top() + 32.),
            egui::Align2::LEFT_TOP,
            &description,
            egui::FontId::proportional(12.),
            self.theme.muted,
        );
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{title}\n{description}"))
    }
    fn person_selection_row(&mut self, ui: &mut egui::Ui, person: &Person) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().max(1.), 56.),
            egui::Sense::click(),
        );
        ui.painter()
            .rect_filled(rect, 5., ui.style().interact(&response).weak_bg_fill);
        let avatar = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 26., rect.center().y),
            Vec2::splat(36.),
        );
        self.pictures.paint_avatar(ui, avatar, person);
        let left = avatar.right() + 10.;
        self.fitted_identity(
            ui,
            egui::Rect::from_min_max(egui::pos2(left, rect.top() + 8.), egui::pos2(rect.right() - 7., rect.top() + 29.)),
            &person.name,
            15.,
            self.theme.ink,
            person.server_tag.as_deref(),
        );
        let username = if person.username.is_empty() {
            "Perfil de usuario".into()
        } else {
            format!("@{}", person.username)
        };
        ui.painter().text(
            egui::pos2(left, rect.top() + 32.),
            egui::Align2::LEFT_TOP,
            &username,
            egui::FontId::proportional(12.),
            self.theme.muted,
        );
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{}\n{username}", person.name))
    }
    fn gif_lookup_command(&mut self, refresh: bool) {
        let scope=self.paint_scope.clone();
        let opening=uuid::Uuid::new_v4().to_string();
        let stamp=crate::pickers::CatalogRequest{owner:scope.owner.clone(),generation:scope.generation,opening:opening.clone(),
            request:uuid::Uuid::new_v4().to_string(),mode:"favorites".into(),query:String::new(),limit:96};
        self.gif_favorites_opening=opening;
        self.gif_favorites=GifFavorites::Loading;
        self.send("picker-history","","",serde_json::json!({"owner":scope.owner,"generation":scope.generation}).to_string(),"");
        self.send("gif-catalog",if refresh { "refresh-links" } else { "" },"",serde_json::to_string(&stamp).unwrap_or_default(),"");
    }
    /// One demand per session, or one explicit check. Hovering and repainting
    /// only reach this guard; the read itself is a single request.
    pub(super) fn ensure_gif_favorites(&mut self,check:bool){
        if !self.paint_scope.suspended && self.gif_favorites != GifFavorites::Loading
            && (check || self.gif_favorites == GifFavorites::Unknown)
        {
            self.gif_lookup_command(check);
        }
    }
    pub(super) fn gif_favorite_state(&self,value:&PickerValue)->GifFavorite{
        let descriptor=value.descriptor();
        let remote=self.remote_gif_favorites.iter().find(|item|gif_value_descriptor(item).same_medium(&descriptor)).map(|item|s(item,"Url").to_owned());
        let local=self.picker_history.gif_favorites.iter().find(|item|item.descriptor().same_medium(&descriptor)).cloned();
        GifFavorite{saved:local.is_some()||remote.is_some(),remote:remote.filter(|url|!url.is_empty()),local}
    }
    pub(super) fn gif_favorites_status(&self)->GifFavorites{self.gif_favorites}
    pub(super) fn paint_scope_suspended(&self)->bool{self.paint_scope.suspended}
    fn gif_removal_pending(&self)->bool{
        let id=egui::Id::new(("gif-removal",&self.picker_account,self.paint_scope.generation));
        self.ctx.data(|memory|memory.get_temp::<(String,String)>(id).is_some())
    }
    /// Sole entry to the favorites writer for the catalog and the chat. New
    /// saves stay local; a copy already in Discord is removed there as well.
    pub(super) fn set_gif_favorite(&mut self,value:PickerValue,favorite:GifFavorite){
        let scope=self.paint_scope.clone();
        if let Some(remote_url)=favorite.remote{
            let operation=uuid::Uuid::new_v4().to_string();
            let pending_id=egui::Id::new(("gif-removal",&self.picker_account,scope.generation));
            self.ctx.data_mut(|memory|memory.insert_temp(pending_id,(remote_url.clone(),operation.clone())));
            let extra=serde_json::json!({"owner":scope.owner,"generation":scope.generation,"operation":operation}).to_string();
            self.send("gif-favorite-remove",remote_url,"",extra,"");
        }else{
            let saved=!favorite.saved;
            let value=favorite.local.unwrap_or(value);
            self.send("picker-favorite","","",serde_json::json!({"owner":scope.owner,"generation":scope.generation,"value":value,"saved":saved}).to_string(),"");
        }
    }
    /// Unknown remote state offers no action: it could silently duplicate or
    /// leave a Discord copy behind. Shared by the menu and the hover star.
    pub(super) fn gif_favorite_action(&self,favorite:&GifFavorite)->(bool,&'static str){
        if self.paint_scope.suspended{return (false,"Sin conexión con Discord");}
        if self.gif_removal_pending(){return (false,"Actualizando favoritos…");}
        match self.gif_favorites{
            GifFavorites::Ready if favorite.saved=>(true,"Quitar de favoritos"),
            GifFavorites::Ready=>(true,"Guardar GIF"),
            GifFavorites::Failed|GifFavorites::Uncertain=>(false,"Favoritos sin comprobar"),
            _=>(false,"Consultando favoritos…"),
        }
    }
    fn picker_scope(&self, state: &AppSnapshot) -> Value {
        serde_json::json!({"owner":state.current_user.as_ref().map_or("",|person|person.id.as_str()),"generation":state.notification_generation})
    }
    fn history_command(&mut self,kind:&str,mut extra:Value,state:&AppSnapshot){
        extra["owner"]=self.picker_scope(state)["owner"].clone();
        extra["generation"]=state.notification_generation.into();
        self.send(kind,"","",extra.to_string(),"");
    }
    pub(super) fn receive_picker_history(&mut self, data: &Value) {
        if s(data, "owner") != self.picker_account
            || data["generation"].as_u64() != Some(self.state.notification_generation)
        {
            return;
        }
        if let Ok(history) = serde_json::from_value::<PickerHistory>(data["history"].clone()) {
            self.picker_history = history;
            if let Some(picker) = &mut self.picker {
                picker.gif_view.local_dirty = true;
            }
        }
    }

    pub(super) fn receive_gif_catalog(&mut self, data: &Value) {
        let Ok(stamp) = serde_json::from_value::<CatalogRequest>(data["stamp"].clone()) else {
            return;
        };
        if stamp.owner != self.picker_account || stamp.generation != self.state.notification_generation {
            return;
        }
        let error = s(data, "error");
        if stamp.opening == self.gif_favorites_opening {
            self.gif_favorites_opening.clear();
            match serde_json::from_value::<GifPage>(data["page"].clone()) {
                Ok(page) if error.is_empty() => self.receive_gif_favorite_page(page),
                _ if self.gif_favorites != GifFavorites::Uncertain => self.gif_favorites = GifFavorites::Failed,
                _ => {}
            }
            return;
        }
        let Some(picker) = &mut self.picker else { return };
        if !picker.gif || picker.open_id != stamp.opening || !picker.gif_view.accepts(&stamp) {
            return;
        }
        let view = &mut picker.gif_view;
        view.pending = false;
        if !error.is_empty() {
            view.error = Some(error.to_owned());
            return;
        }
        let Ok(page) = serde_json::from_value::<GifPage>(data["page"].clone()) else {
            view.error = Some("El catálogo devolvió un formato desconocido.".into());
            return;
        };
        if view.mode == GifMode::Favorites {
            // Cache hits have no separate favorites update.
            self.receive_gif_favorite_page(page);
            return;
        }
        let mut seen = HashSet::new();
        view.variants.clear();
        view.items = page.items.into_iter().filter_map(|mut item| {
            let variants = std::mem::take(&mut item.variants);
            let value = gif_item_value(item);
            if !seen.insert(value.descriptor().logical_id) { return None; }
            if !variants.is_empty() {
                view.variants.insert(value.value.clone(), variants);
            }
            Some(value)
        }).collect();
        view.categories = page.categories;
        view.has_more = page.has_more;
    }

    pub(super) fn receive_gif_favorites(&mut self, data: &Value) {
        if s(data, "owner") != self.picker_account
            || data["generation"].as_u64() != Some(self.state.notification_generation)
        {
            return;
        }
        if let Ok(page) = serde_json::from_value::<GifPage>(data["page"].clone()) {
            self.receive_gif_favorite_page(page);
        }
    }

    fn receive_gif_favorite_page(&mut self, page: GifPage) {
        self.remote_gif_favorites = page.items.into_iter().take(400)
            .filter_map(|item| serde_json::to_value(item).ok()).collect();
        self.gif_favorites = GifFavorites::Ready;
        if let Some(picker) = &mut self.picker {
            picker.gif_view.local_dirty = true;
        }
    }

    pub(super) fn receive_gif_favorite_result(&mut self,data:&Value){
        if s(data,"owner")!=self.picker_account||data["generation"].as_u64()!=Some(self.state.notification_generation){return;}
        let id=egui::Id::new(("gif-removal",&self.picker_account,self.state.notification_generation));
        let matches=self.ctx.data(|memory|memory.get_temp::<(String,String)>(id)).is_some_and(|(url,operation)|url==s(data,"url")&&operation==s(data,"operation"));
        if !matches{return;}
        self.ctx.data_mut(|memory|memory.remove::<(String,String)>(id));
        if data["uncertain"]==true{self.gif_favorites=GifFavorites::Uncertain;}
        if !s(data,"error").is_empty(){self.error=s(data,"error").into();}
    }

    fn request_gif_catalog(&mut self, picker: &mut Picker) {
        let view = &mut picker.gif_view;
        let stamp = CatalogRequest {
            owner: view.scope.owner.clone(),
            generation: view.scope.generation,
            opening: picker.open_id.clone(),
            request: uuid::Uuid::new_v4().to_string(),
            mode: view.mode.wire_name().into(),
            query: view.submitted_query.clone(),
            limit: view.limit,
        };
        view.request_id = stamp.request.clone();
        view.pending = true;
        view.error = None;
        self.send("gif-catalog", "", stamp.query.as_str(), serde_json::to_string(&stamp).unwrap_or_default(), &view.channel);
    }

    fn cancel_picker_catalog(&mut self, picker: &Picker) {
        if picker.gif {
            let scope = &picker.gif_view.scope;
            let cancel = serde_json::json!({"owner":scope.owner,"generation":scope.generation,"opening":picker.open_id});
            self.send("gif-catalog-cancel", "", "", cancel.to_string(), "");
        }
    }

    pub(super) fn close_content_picker(&mut self) {
        if let Some(mut picker) = self.picker.take() {
            self.cancel_picker_catalog(&picker);
            self.stop_gif_picker_playback(&mut picker.gif_view);
        }
        self.emojis = Vec::new();
        if let Some(importer) = &mut self.txt_import {
            importer.cancel();
        }
    }

    fn rebuild_local_gif_items(&self, view: &mut GifPickerView, state: &AppSnapshot) {
        if !std::mem::take(&mut view.local_dirty) {
            return;
        }
        if !matches!(view.mode, GifMode::Recent | GifMode::Favorites) { return; }
        view.variants.clear();
        let mut values = match view.mode {
            GifMode::Recent => self.picker_history.gif_recent.clone(),
            GifMode::Favorites => {
                let mut values: Vec<_> = self.remote_gif_favorites.iter().map(|item| {
                    let value = gif_picker_value(item);
                    if let Some(variants) = item.get("Variants")
                        .and_then(|raw| serde_json::from_value::<GifVariants>(raw.clone()).ok())
                    {
                        view.variants.insert(value.value.clone(), variants);
                    }
                    value
                }).collect();
                for value in &self.picker_history.gif_favorites {
                    let descriptor = value.descriptor();
                    if !self.picker_history.gif_remote_removals.iter()
                        .any(|entry| entry.confirmed && descriptor.matches_url(&entry.url))
                        && !values.iter().any(|old| old.descriptor().same_medium(&descriptor))
                    {
                        values.push(value.clone());
                    }
                }
                values
            }
            _ => return,
        };
        let mut seen = HashSet::new();
        values.retain(|value| seen.insert(value.descriptor().logical_id));
        // A recent entry persists only its original link and two renditions.
        // Enrich this view from current metadata without rewriting history or
        // conflating unrelated pages that happen to use the same thumbnail.
        let index: HashMap<_,_> = values.iter().enumerate()
            .map(|(i, item)| (item.descriptor().logical_id, i)).collect();
        if view.mode == GifMode::Recent {
            for remote in &self.remote_gif_favorites {
                let item = gif_picker_value(remote);
                if let Some(&i) = index.get(&item.descriptor().logical_id) {
                    let variants = remote.get("Variants")
                        .and_then(|v| serde_json::from_value::<GifVariants>(v.clone()).ok())
                        .unwrap_or_default();
                    merge_gif_renditions(&mut values[i], &mut view.variants, &item, variants);
                }
            }
        }
        let mut in_chat = std::collections::HashSet::new();
        for file in state.messages.iter().rev().flat_map(|m| m.attachments.iter())
            .filter(|file| file.animated).take(96)
        {
            let descriptor = notdiscord_core::parsing::media_descriptor(file);
            if let Some(&i) = index.get(&descriptor.logical_id) && in_chat.insert(i) {
                let item = PickerValue {
                    value: file.url.clone(),
                    image_url: descriptor.poster_url.unwrap_or_default(),
                    animation_url: descriptor.animation_url.unwrap_or_default(),
                    ..Default::default()
                };
                let variants = GifVariants {
                    alternatives: file.animation_alternatives.clone(),
                    videos: file.animation_videos.clone(),
                };
                merge_gif_renditions(&mut values[i], &mut view.variants, &item, variants);
            }
        }
        view.items = values;
    }

    fn apply_gif_picker_action(&mut self, picker: &mut Picker, action: GifPickerAction) {
        let view = &mut picker.gif_view;
        match action {
            GifPickerAction::Navigate(mode) => {
                if !view.navigate(mode, String::new()) {
                    return;
                }
                self.stop_gif_picker_playback(view);
                if mode == GifMode::Recent {
                    self.cancel_picker_catalog(picker);
                    return;
                }
                if mode == GifMode::Favorites {
                    view.limit = 96;
                }
            }
            GifPickerAction::Search(query) => {
                if view.navigate(GifMode::Search, query) {
                    self.stop_gif_picker_playback(view);
                } else if view.error.is_none() {
                    return;
                }
            }
            GifPickerAction::More => {
                if view.pending || !view.has_more {
                    return;
                }
                view.limit = if view.limit < 50 { 50 } else { 96 };
            }
            GifPickerAction::Retry if view.pending => return,
            GifPickerAction::Retry => {}
        }
        self.request_gif_catalog(picker);
    }

    fn stop_gif_picker_playback(&mut self, view: &mut GifPickerView) {
        if let Some(playback) = view.playback.take() {
            self.pictures.stop_animation_for(&playback.source, resources::GifSurface::Picker);
        }
        self.pictures.stop_picker_hover();
    }

    fn toggle_gif_picker_playback(&mut self, view: &mut GifPickerView, next: GifPickerPlayback) {
        let stop = view.playback.as_ref().is_some_and(|playing| {
            playing.value == next.value
                && self.pictures.animation_active(&playing.source, resources::GifSurface::Picker)
        });
        self.stop_gif_picker_playback(view);
        self.ctx.request_repaint();
        if stop || !self.prefs.allow_gif_playback || self.pictures.visuals_suspended()
            || self.pictures.animation_occupied()
        {
            return;
        }
        self.pictures.play_gif(&next.source, resources::GifSurface::Picker);
        view.playback = Some(next);
    }

    pub(super) fn open_picker(&mut self, gif: bool, state: &AppSnapshot) {
        self.close_content_picker();
        let mut picker = Picker {
            gif,
            category: "all".into(),
            open_id: uuid::Uuid::new_v4().to_string(),
            gif_view: GifPickerView {
                scope: PaintScope::of(state),
                channel: state.selected_channel_id.clone(),
                limit: 20,
                reset_scroll: true,
                focus_search: true,
                ..Default::default()
            },
            ..Default::default()
        };
        self.history_command("picker-history", serde_json::json!({}), state);
        if gif {
            self.request_gif_catalog(&mut picker);
        }
        self.picker = Some(picker);
    }

    pub(super) fn anchor_gif_picker(&mut self, rect: egui::Rect) {
        if let Some(picker) = self.picker.as_mut().filter(|picker| picker.gif) {
            picker.gif_view.anchor = Some(rect);
        }
    }

    #[cfg(test)]
    pub(super) fn set_fixture_gif_picker(&mut self, state: &AppSnapshot) {
        let mut items = Vec::new();
        for (index, (name, color)) in [
            ("Aplausos", [65, 114, 143]),
            ("Excelente", [130, 83, 156]),
            ("Sorpresa", [158, 88, 71]),
            ("Qué alegría", [68, 130, 105]),
            ("Bien hecho", [149, 119, 58]),
            ("Muchas gracias", [99, 103, 169]),
            ("Genial", [143, 89, 124]),
            ("¡Vamos!", [74, 133, 145]),
        ].into_iter().enumerate() {
            let image_url = format!("https://media.tenor.com/demo-{index}.jpg");
            self.pictures.seed_sized_color_fixture(
                &self.ctx, &image_url, GIF_PREVIEW_SIDE,
                egui::Color32::from_rgb(color[0], color[1], color[2]),
            );
            items.push(PickerValue {
                value: format!("https://tenor.com/view/demo-{index}"),
                name: name.into(),
                image_url,
                animation_url: format!("https://media.tenor.com/demo-{index}.gif"),
                width: 160,
                height: 104,
            });
        }
        self.picker_account = PaintScope::of(state).owner;
        self.paint_scope = PaintScope::of(state);
        self.gif_favorites = GifFavorites::Ready;
        self.picker = Some(Picker {
            gif: true,
            open_id: uuid::Uuid::new_v4().to_string(),
            query: "reacciones".into(),
            gif_view: GifPickerView {
                mode: GifMode::Search,
                submitted_query: "reacciones".into(),
                scope: PaintScope::of(state),
                channel: state.selected_channel_id.clone(),
                limit: 20,
                items,
                has_more: true,
                ..Default::default()
            },
            ..Default::default()
        });
    }
    fn pick(
        &mut self,
        value: PickerValue,
        gif: bool,
        state: &AppSnapshot,
        react: Option<(String, String)>,
    ) {
        if let Some((channel, message)) = react {
            self.send("react-toggle", message, &value.value, "", &channel);
        } else {
            let editor_id = egui::Id::new(("composer", &state.selected_channel_id));
            let selection = egui::TextEdit::load_state(&self.ctx, editor_id)
                .and_then(|editor| editor.cursor.char_range())
                .map(|range| (range.primary.index.min(range.secondary.index),
                    range.primary.index.max(range.secondary.index)));
            let fallback = self.composer_cursor;
            if self.draft(&state.selected_channel_id).is_none() { return; }
            let mut draft = self.drafts.get(&state.selected_channel_id).cloned().unwrap_or_default();
            let previous_draft = draft.clone();
            let mut chars: Vec<_> = draft.text.chars().collect();
            let (start, end) = selection.unwrap_or((fallback, fallback));
            let start = start.min(chars.len());
            let end = end.min(chars.len()).max(start);
            let mut insertion = String::new();
            if gif && start > 0 && !chars[start - 1].is_whitespace() { insertion.push(' '); }
            insertion.push_str(&value.value);
            if gif && end < chars.len() && !chars[end].is_whitespace() { insertion.push(' '); }
            let cursor = start + insertion.chars().count();
            chars.splice(start..end, insertion.chars());
            let previous = std::mem::replace(&mut draft.text, chars.into_iter().collect());
            super::mentions::adjust(&previous, &draft.text, &mut draft.mentions);
            draft.revision += 1;
            if !self.accepts_draft_edit(&previous_draft,&draft,Some(&state.selected_channel_id),0) {
                self.error = super::text_budget::ERROR.into();
                return;
            }
            self.drafts.insert(state.selected_channel_id.clone(),draft);
            self.composer_cursor = cursor;
            let mut editor = egui::TextEdit::load_state(&self.ctx, editor_id).unwrap_or_default();
            editor.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(cursor))));
            editor.store(&self.ctx, editor_id);
        }
        self.history_command("picker-recent",serde_json::json!({"value":value,"gif":gif}),state);
    }
    fn draw_gif_picker(&mut self, ctx: &egui::Context, state: &AppSnapshot, mut picker: Picker) {
        let scope = PaintScope::of(state);
        let mut open = picker.gif_view.channel == state.selected_channel_id
            && picker.gif_view.scope.owner == scope.owner
            && picker.gif_view.scope.generation == scope.generation
            && !ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut action = None;
        let mut choice = None;
        let mut playback_action = None;
        self.rebuild_local_gif_items(&mut picker.gif_view, state);
        let view = &mut picker.gif_view;
        if !self.prefs.allow_gif_playback || view.playback.as_ref().is_some_and(|playback| {
            !view.items.iter().any(|item| item.value == playback.value)
        }) {
            self.stop_gif_picker_playback(view);
        }
        let discord_layout = self.prefs.discord_layout;
        let hover_preview = self.prefs.gif_hover_preview && self.prefs.animate_visuals()
            && !scope.suspended && self.viewer.is_none() && view.playback.is_none();
        if !hover_preview { self.pictures.stop_picker_hover(); }
        if open {
            let size = if discord_layout { egui::vec2(514., 618.) } else { egui::vec2(712., 584.) };
            let attached = discord_layout.then_some(view.anchor).flatten()
                .and_then(|anchor| gif_popup_rect(ctx.content_rect(), anchor, size));
            let window = if let Some(rect) = attached {
                sized_dialog(ctx, "Insertar GIF", "anchored-gif-picker", rect.size(), Some(rect.right_bottom()))
            } else {
                centered_dialog(ctx, "Insertar GIF", "content-picker", size)
            };
            window
                .open(&mut open)
                .vscroll(false)
                .resizable(attached.is_none())
                .show(ctx, |ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 88.).max(1.);
                        let response = ui.add(bordered(
                            egui::TextEdit::singleline(&mut picker.query)
                                .hint_text("Buscar GIF")
                                .char_limit(150)
                                .desired_width(width),
                        ));
                        if std::mem::take(&mut view.focus_search) {
                            response.request_focus();
                        }
                        let query = picker.query.trim();
                        let enter = response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter));
                        if (ui.add_enabled(!query.is_empty(), theme::primary(&self.theme,"Buscar")).clicked() || enter)
                            && !query.is_empty()
                        {
                            action = Some(GifPickerAction::Search(query.into()));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        for (mode, label) in [
                            (GifMode::Trending, "Populares"),
                            (GifMode::Categories, "Categorías"),
                            (GifMode::Recent, "Recientes"),
                            (GifMode::Favorites, "Guardados"),
                        ] {
                            if theme::tab(ui, &self.theme, label, view.mode == mode).clicked() {
                                action = Some(GifPickerAction::Navigate(mode));
                            }
                        }
                        if view.mode == GifMode::Favorites {
                            self.draw_gif_import(ui, state);
                        }
                    });
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let (label, count) = match view.mode {
                            GifMode::Trending => (String::from("GIF populares"), view.items.len()),
                            GifMode::Categories => (String::from("Explorar por tema"), view.categories.len()),
                            GifMode::Recent => (String::from("GIF recientes"), view.items.len()),
                            GifMode::Favorites => (String::from("GIF guardados"), view.items.len()),
                            GifMode::Search => (format!("Resultados para «{}»", view.submitted_query), view.items.len()),
                        };
                        if !discord_layout || view.mode == GifMode::Search {
                            ui.add(egui::Label::new(RichText::new(label).strong()).truncate());
                        }
                        if view.pending {
                            ui.spinner();
                            ui.label(RichText::new("Cargando…").color(self.theme.muted));
                        } else if count > 0 && !discord_layout {
                            ui.label(RichText::new(count.to_string()).color(self.theme.muted));
                        }
                        if view.mode != GifMode::Categories && !view.pending && !scope.suspended
                        {
                            if self.gif_favorites == GifFavorites::Loading {
                                ui.label(RichText::new("Consultando guardados…").color(self.theme.muted));
                            } else if (self.gif_favorites != GifFavorites::Ready || matches!(view.mode, GifMode::Recent | GifMode::Favorites))
                                && ui.small_button(if self.gif_favorites == GifFavorites::Ready { "Actualizar enlaces" } else { "Comprobar guardados" })
                                    .on_hover_text("Vuelve a consultar los guardados de Discord para actualizar las estrellas y los enlaces disponibles.")
                                    .clicked()
                            {
                                self.ensure_gif_favorites(true);
                            }
                        }
                    });
                    if let Some(error) = &view.error {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(error);
                            if ui.add_enabled(!scope.suspended, egui::Button::new("Reintentar")).clicked() {
                                action = Some(GifPickerAction::Retry);
                            }
                        });
                    }
                    if let Some(playback) = view.playback.as_ref()
                        && let Some(failure) = self.pictures.gif_error(&playback.source, resources::GifSurface::Picker)
                    {
                        ui.horizontal_wrapped(|ui| {
                            if ui.add_enabled(!scope.suspended && !self.pictures.visuals_suspended(), egui::Button::new("Reintentar GIF").small()).clicked()
                                && let Some(item) = view.items.iter().find(|item| item.value == playback.value)
                                && let Some(source) = gif_picker_animation(item)
                            {
                                view.remember_item(item);
                                playback_action = Some(GifPickerPlayback { value: item.value.clone(), source: source.into() });
                            }
                            if crate::pickers::safe_link(&playback.value) && ui.small_button("Abrir original").clicked()
                                && crate::platform::open_link(&playback.value).is_err()
                            {
                                self.error = "No se pudo abrir el enlace del GIF.".into();
                            }
                            ui.add(egui::Label::new(failure).truncate()).on_hover_text(failure);
                        });
                    }
                    let footer = if view.has_more { 40. } else { 0. };
                    let height = (ui.available_height() - footer).clamp(1., if discord_layout { 478. } else { 432. });
                    let count = if view.mode == GifMode::Categories { view.categories.len() } else { view.items.len() };
                    if count == 0 {
                        let text = if view.error.is_some() {
                            "El catálogo no está disponible."
                        } else if view.pending {
                            "Esperando el catálogo de GIF…"
                        } else {
                            match view.mode {
                                GifMode::Recent => "Los GIF que insertes aparecerán aquí.",
                                GifMode::Favorites => "Usa la estrella de un GIF o importa un archivo TXT.",
                                GifMode::Categories => "No hay categorías disponibles.",
                                GifMode::Search => "No se encontraron GIF. Prueba con otra búsqueda.",
                                GifMode::Trending => "No hay GIF populares disponibles.",
                            }
                        };
                        egui::Frame::new().fill(self.theme.surface).corner_radius(8).show(ui, |ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), height),
                                egui::Layout::centered_and_justified(egui::Direction::TopDown),
                                |ui| ui.label(RichText::new(text).color(self.theme.muted)),
                            );
                        });
                    } else {
                        let scroll_style = &ui.spacing().scroll;
                        let gutter = scroll_style.bar_width + scroll_style.bar_inner_margin + scroll_style.bar_outer_margin;
                        let width = (ui.available_width() - gutter).max(1.);
                        let (columns, tile_width, preview_height) = gif_gallery_grid(width, self.prefs.compact, discord_layout);
                        let mut scroll = theme::vertical_scroll(ui).id_salt("gif-gallery")
                            .max_height(height).auto_shrink([false, false]);
                        if std::mem::take(&mut view.reset_scroll) {
                            scroll = scroll.vertical_scroll_offset(0.);
                        }
                        scroll.show_rows(ui, preview_height + 32., count.div_ceil(columns), |ui, rows| {
                            for row in rows {
                                ui.horizontal(|ui| {
                                    for index in row * columns..((row + 1) * columns).min(count) {
                                        ui.push_id(index, |ui| {
                                            ui.allocate_ui_with_layout(
                                                egui::vec2(tile_width, preview_height + 32.),
                                                egui::Layout::top_down(egui::Align::Min),
                                                |ui| {
                                                    ui.set_width(tile_width);
                                                    ui.spacing_mut().item_spacing.y = 4.;
                                                    let size = egui::vec2(tile_width, preview_height);
                                                    if view.mode == GifMode::Categories {
                                                        let category = &view.categories[index];
                                                        let source = crate::pickers::thumbnail(&category.thumbnail_url);
                                                        let (selected, failed) = self.draw_gif_thumbnail(ui, source, None, None, &category.name, size, "Explorar categoría");
                                                        ui.horizontal(|ui| {
                                                            self.draw_gif_preview_retry(ui, source, failed);
                                                            ui.add(egui::Label::new(&category.name).truncate());
                                                        });
                                                        if selected {
                                                            picker.query = category.name.clone();
                                                            action = Some(GifPickerAction::Search(category.name.clone()));
                                                        }
                                                    } else {
                                                        let item = &view.items[index];
                                                        let source = gif_thumbnail_source(item, view.variants.get(&item.value), |url| {
                                                            self.pictures.preview_link_expired(url, GIF_PREVIEW_SIDE)
                                                        });
                                                        let title = if item.name.is_empty() { "GIF" } else { &item.name };
                                                        let playback_source = view.playback.as_ref()
                                                            .filter(|playing| playing.value == item.value && self.viewer.is_none())
                                                            .map(|playing| playing.source.as_str());
                                                        let playable = gif_picker_animation(item);
                                                        let hover_item = playable.filter(|_| hover_preview).map(|url| (&*view, item, url));
                                                        let (selected, failed) = self.draw_gif_thumbnail(ui, source, playback_source, hover_item, title, size, "Vista previa no disponible");
                                                        ui.horizontal(|ui| {
                                                            if let Some(playable) = playable {
                                                                let occupied = self.pictures.animation_occupied();
                                                                let playing = playback_source.is_some_and(|source| {
                                                                    self.pictures.animation_active(source, resources::GifSurface::Picker)
                                                                });
                                                                let locked = occupied && !view.playback.as_ref().is_some_and(|current|
                                                                    self.pictures.animation_active(&current.source, resources::GifSurface::Picker));
                                                                let label = if playing { "Detener vista previa" } else { "Reproducir vista previa" };
                                                                let disabled_reason = if !self.prefs.allow_gif_playback {
                                                                    resources::GIF_PLAYBACK_DISABLED
                                                                } else if locked {
                                                                    "Hay otro GIF en reproducción."
                                                                } else {
                                                                    "La reproducción multimedia está aplazada."
                                                                };
                                                                let enabled = self.prefs.allow_gif_playback
                                                                    && (playing || !self.pictures.visuals_suspended() && !locked);
                                                                let response = ui.add_enabled(enabled, egui::Button::new(if playing { "Ⅱ" } else { "▶" }).small())
                                                                    .on_hover_text(label).on_disabled_hover_text(disabled_reason);
                                                                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
                                                                if response.clicked() {
                                                                    view.remember_item(item);
                                                                    playback_action = Some(GifPickerPlayback {
                                                                        value: item.value.clone(),
                                                                        source: playable.into(),
                                                                    });
                                                                }
                                                            }
                                                            let favorite = self.gif_favorite_state(item);
                                                            let (enabled, label) = self.gif_favorite_action(&favorite);
                                                            if ui.add_enabled(enabled, egui::Button::new(if favorite.saved { "★" } else { "☆" }).small())
                                                                .on_disabled_hover_text(label).on_hover_text(label).clicked()
                                                            {
                                                                self.set_gif_favorite(item.clone(), favorite);
                                                            }
                                                            self.draw_gif_preview_retry(ui, source, failed);
                                                            ui.add(egui::Label::new(title).truncate());
                                                        });
                                                        if selected {
                                                            choice = Some(item.clone());
                                                        }
                                                    }
                                                },
                                            );
                                        });
                                    }
                                });
                            }
                        });
                    }
                    if view.has_more && view.error.is_none()
                        && ui.add_enabled(!view.pending && !scope.suspended, egui::Button::new("Cargar más")).clicked()
                    {
                        action = Some(GifPickerAction::More);
                    }
                });
        }
        if open && let Some(value) = choice {
            view.remember_item(&value);
            self.pick(value, true, state, None);
            open = false;
        }
        if open {
            if let Some(action) = action {
                self.apply_gif_picker_action(&mut picker, action);
            } else if let Some(playback) = playback_action {
                self.toggle_gif_picker_playback(&mut picker.gif_view, playback);
            }
            self.picker = Some(picker);
        } else {
            self.picker = Some(picker);
            self.close_content_picker();
        }
    }

    fn draw_gif_thumbnail(
        &mut self,
        ui: &mut egui::Ui,
        source: Option<&str>,
        playback: Option<&str>,
        hover_item: Option<(&GifPickerView, &PickerValue, &str)>,
        title: &str,
        size: Vec2,
        unavailable: &str,
    ) -> (bool, bool) {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), title));
        if !ui.is_rect_visible(rect) || !rect.intersect(ui.clip_rect()).is_positive() || ui.is_sizing_pass() {
            return (false, false);
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 8, if response.hovered() { self.theme.hover } else { self.theme.surface });
        let hover = hover_item.filter(|_| response.hovered()
            && ui.input(|input| input.focused) && !self.pictures.animation_occupied())
            .map(|(view, item, url)| {
                if !self.pictures.animation_active(url, resources::GifSurface::PickerHover) {
                    view.remember_item(item);
                }
                url
            });
        if let Some(url) = hover {
            self.pictures.play_gif(url, resources::GifSurface::PickerHover);
        }
        let texture = playback.and_then(|url| self.pictures.visible_gif(ui.ctx(), url, resources::GifSurface::Picker))
            .or_else(|| hover.and_then(|url| self.pictures.visible_gif(ui.ctx(), url, resources::GifSurface::PickerHover)))
            .or_else(|| source.and_then(|url| self.pictures.texture_sized(url, GIF_PREVIEW_SIDE)));
        let error = source.and_then(|url| self.pictures.image_error(url, GIF_PREVIEW_SIDE));
        let failed = error.is_some();
        if let Some(texture) = texture {
            let native = texture.size_vec2();
            let ratio = (rect.width() / native.x).min(rect.height() / native.y);
            painter.image(
                texture.id(),
                egui::Rect::from_center_size(rect.center(), native * ratio),
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
        } else {
            let label = if failed || source.is_none() {
                unavailable
            } else if self.pictures.visuals_suspended() {
                "Vista previa aplazada"
            } else {
                "Cargando vista previa…"
            };
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(11.), self.theme.muted);
        }
        if response.has_focus() || response.hovered() {
            painter.rect_stroke(rect, 8, egui::Stroke::new(2_f32, self.theme.accent), egui::StrokeKind::Inside);
        }
        let clicked = response.clicked();
        let tip = playback.and_then(|url| self.pictures.gif_error(url, resources::GifSurface::Picker))
            .or_else(|| hover.and_then(|url| self.pictures.gif_error(url, resources::GifSurface::PickerHover)))
            .or(error).unwrap_or(title);
        response.on_hover_text(tip);
        (clicked, failed)
    }

    fn draw_gif_preview_retry(&mut self, ui: &mut egui::Ui, source: Option<&str>, failed: bool) {
        if failed && let Some(url) = source {
            if ui.add_enabled(!self.pictures.visuals_suspended(), egui::Button::new("↻").small())
                .on_hover_text("Reintentar vista previa").clicked()
            {
                self.pictures.retry_preview(url, GIF_PREVIEW_SIDE);
            }
        }
    }

    fn draw_gif_import(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        let importing = self.txt_import.as_ref().is_some_and(super::txt_import::Importer::pending);
        if importing {
            ui.spinner();
            ui.label("Importando enlaces…");
            if ui.button("Cancelar importación").clicked() && let Some(importer) = &mut self.txt_import {
                importer.cancel();
            }
            return;
        }
        if !ui.button("Importar TXT")
            .on_hover_text("Archivo TXT UTF-8 de hasta 256 KiB.")
            .clicked()
        {
            return;
        }
        let Some(path) = rfd::FileDialog::new().add_filter("Lista de enlaces", &["txt"]).pick_file() else {
            return;
        };
        if self.txt_import.is_none() {
            match super::txt_import::Importer::new(ui.ctx().clone()) {
                Ok(importer) => self.txt_import = Some(importer),
                Err(error) => self.error = error,
            }
        }
        let owner = state.current_user.as_ref().map_or("", |person| person.id.as_str());
        if let Some(importer) = &mut self.txt_import
            && let Err(error) = importer.start(path, owner, state.notification_generation)
        {
            self.error = error;
        }
    }

    pub(super) fn draw_picker(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        let owner = state.current_user.as_ref().map_or("",|person|person.id.as_str());
        let picker_visible = self.picker.as_ref().is_some_and(|picker|picker.gif);
        if let Some(result) = self.txt_import.as_mut().and_then(|importer|
            importer.poll(owner,state.notification_generation,picker_visible)) {
            match result {
                Ok(values) => {
                    self.history_command("picker-import",serde_json::json!({"values":values}),state);
                }
                Err(error) => self.error = error,
            }
        }
        let Some(mut picker) = self.picker.take() else {
            if let Some(importer) = &mut self.txt_import { importer.cancel(); }
            self.emojis = Vec::new();
            return;
        };
        if picker.gif {
            self.draw_gif_picker(ctx, state, picker);
            return;
        }
        let mut open = !ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut choice = None;
        centered_dialog(ctx, "Elegir emoji", "content-picker", egui::vec2(640., 584.))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 88.).max(72.);
                    let response = ui.add(bordered(egui::TextEdit::singleline(&mut picker.query)
                        .hint_text("Buscar emoji").char_limit(150).desired_width(width)));
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        picker.category = "search".into();
                    }
                    if ui.add(theme::primary(&self.theme, "Buscar")).clicked() {
                        picker.category = "search".into();
                    }
                });
                {
                    if picker.query.is_empty() && !self.picker_history.emoji_recent.is_empty() {
                        ui.label(
                            RichText::new("USADOS RECIENTEMENTE")
                                .size(12.)
                                .color(self.theme.muted),
                        );
                        let recent = self.picker_history.emoji_recent.clone();
                        self.emoji_section(ui,"recent-emoji-section",|this,ui|ui.horizontal_wrapped(|ui| {
                            for value in recent {
                                let response = if value.image_url.is_empty() {
                                    this.emoji_button(ui, &value.value, 26.)
                                } else if let Some(emoji)=custom_text::emoji_token(&value.value,state) {
                                    this.emoji_at_resolution(ui,&emoji,30.,48).interact(egui::Sense::click())
                                } else {
                                    this.pictures.image(
                                        ui,
                                        &value.image_url,
                                        Vec2::splat(30.),
                                        false,
                                    )
                                };
                                if response.on_hover_text(&value.name).clicked() {
                                    choice = Some(value);
                                }
                            }
                        }));
                        ui.separator();
                    }
                    let previous = picker.guild.clone();
                    egui::ComboBox::from_label("Origen").truncate().width((ui.available_width()-108.).clamp(120.,240.))
                        .selected_text(if picker.guild.is_empty() {
                            "Windows · Unicode"
                        } else {
                            state
                                .guilds
                                .iter()
                                .find(|g| g.id == picker.guild)
                                .map(|g| g.name.as_str())
                                .unwrap_or("Servidor")
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut picker.guild,
                                String::new(),
                                "Windows · Unicode",
                            );
                            for guild in &state.guilds {
                                ui.selectable_value(
                                    &mut picker.guild,
                                    guild.id.clone(),
                                    &guild.name,
                                );
                            }
                        });
                    if previous != picker.guild && !picker.guild.is_empty() {
                        picker.items.clear();
                        self.send("guild-emojis", &picker.guild, "", "", "");
                        picker.pending = true;
                    }
                    if picker.guild.is_empty() {
                        if self.emojis.is_empty() {
                            self.emojis = load_emoji_catalog();
                        }
                        // Keep the catalogue outside self while drawing buttons;
                        // filtering can borrow rows instead of cloning every label.
                        let emojis = std::mem::take(&mut self.emojis);
                        let mut categories = Vec::new();
                        for (_, category, _) in &emojis {
                            if !categories.contains(category) { categories.push(*category); }
                        }
                        categories.sort_unstable();
                        egui::ComboBox::from_label("Categoría")
                            .width((ui.available_width()-108.).clamp(120.,240.)).truncate()
                            .selected_text(category_label(&picker.category))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut picker.category, "all".into(), "Todos");
                                for category in categories {
                                    ui.selectable_value(
                                        &mut picker.category,
                                        category.into(),
                                        category_label(category),
                                    );
                                }
                            });
                        let query = picker.query.to_lowercase();
                        let show_all = query.is_empty() && matches!(picker.category.as_str(), "all" | "search");
                        let filtered = (!show_all).then(|| emojis
                            .iter()
                            .filter(|e| {
                                (picker.category == "all"
                                    || picker.category == "search"
                                    || e.1 == picker.category)
                                    && (query.is_empty()
                                        || e.0.contains(&query)
                                        || e.2.to_lowercase().contains(&query))
                            })
                            .collect::<Vec<_>>());
                        let count = filtered.as_ref().map_or(emojis.len(), Vec::len);
                        let columns = (((ui.available_width()-16.) / 44.).floor() as usize).clamp(1, 16);
                        if count == 0 {
                            ui.label("No hay emojis que coincidan. Prueba otra categoría o palabra.");
                        }
                        theme::vertical_scroll(ui)
                            .id_salt("unicode-items")
                            .max_height(360.)
                            .show_rows(ui, 36., count.div_ceil(columns), |ui, range| {
                                for row in range {
                                    ui.horizontal(|ui| {
                                        for index in row * columns..((row + 1) * columns).min(count) {
                                            let e = filtered.as_ref().map_or(&emojis[index], |items| items[index]);
                                            let response = self.emoji_button(ui, &e.0, 26.);
                                            #[cfg(test)]
                                            if e.0 == "#️⃣" {
                                                ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("keycap-picker-hitbox"), response.rect));
                                            }
                                            if response.on_hover_ui(|ui| {
                                                for part in e.2.split('\t') { ui.label(part); }
                                            }).clicked() {
                                                choice = Some(PickerValue {
                                                    value: e.0.into(),
                                                    name: short(&e.2.replace('\t', " · "), 150),
                                                    image_url: String::new(),
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    });
                                }
                            });
                        self.emojis = emojis;
                    } else {
                        if picker.pending {
                            ui.spinner();
                        }
                        let query = picker.query.to_lowercase();
                        self.emoji_section(ui,("catalog-emoji-section",&picker.guild),|this,ui|theme::vertical_scroll(ui)
                            .max_height(360.)
                            .show(ui, |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    for item in picker
                                        .items
                                        .iter()
                                        .filter(|e| s(e, "Name").to_lowercase().contains(&query))
                                    {
                                        let id = s(item, "Id");
                                        let name = s(item, "Name");
                                        let animated = field(item, "Animated")
                                            .and_then(Value::as_bool)
                                            .unwrap_or(false);
                                        let url = format!(
                                            "https://cdn.discordapp.com/emojis/{}.webp?size=48",
                                            id
                                        );
                                        if this.emoji_at_resolution(ui,&StatusEmoji {id:id.into(),name:name.into(),animated},34.,48)
                                            .interact(egui::Sense::click())
                                            .on_hover_text(name)
                                            .clicked()
                                        {
                                            choice = Some(PickerValue {
                                                value: format!(
                                                    "<{}:{}:{}>",
                                                    if animated { "a" } else { "" },
                                                    name,
                                                    id
                                                ),
                                                name: name.into(),
                                                image_url: url,
                                                ..Default::default()
                                            });
                                        }
                                    }
                                });
                            }));
                    }
                }
            });
        if let Some(choice) = choice {
            let closes = picker.react.is_some();
            self.pick(choice, false, state, picker.react.clone());
            if closes { open = false; }
        }
        if open {
            self.picker = Some(picker);
        } else {
            self.emojis=Vec::new();
            if let Some(importer)=&mut self.txt_import{importer.cancel();}
        }
    }
    pub(super) fn draw_viewer(&mut self, ctx: &egui::Context) {
        let Some(mut viewer) = self.viewer.take() else { return; };
        let mut open = !ctx.input(|input| input.key_pressed(egui::Key::Escape));
        if open {
            centered_dialog(ctx, "Imagen / GIF", "media-viewer", egui::vec2(940., 730.))
                .vscroll(false)
                .open(&mut open)
                .resizable(true)
                .show(ctx, |ui| self.viewer_content(ui, &mut viewer));
        }
        if ctx.data_mut(|data| data.remove_temp::<bool>(egui::Id::new("close-viewer-for-image-settings"))).unwrap_or(false) {
            open = false;
        }
        if open {
            self.viewer = Some(viewer);
        } else {
            self.pictures.stop();
            self.pictures.release_viewer(&viewer.url, viewer.local_path.as_deref());
            if let Some(poster) = self.pictures.gif_poster(&viewer.url).map(str::to_owned) {
                self.pictures.release_viewer(&poster, None);
            }
            if let Some(path) = viewer.local_path { self.cleanup_unreferenced_temporary(&[path]); }
        }
    }
    fn viewer_content(&mut self, ui: &mut egui::Ui, viewer: &mut Viewer) {
        let ctx = ui.ctx().clone();
        let gif = viewer.local_path.is_none() && self.pictures.is_gif(&viewer.url);
        let surface = resources::GifSurface::Viewer;
        let visible = !ui.is_sizing_pass() && ui.available_rect_before_wrap().intersect(ui.clip_rect()).is_positive();
        let allow_play = gif && self.prefs.allow_gif_playback && visible;
        if allow_play {
            self.pictures.promote_animation_to_viewer(&viewer.url);
        }
        let active = allow_play && self.pictures.animation_active(&viewer.url, surface);
        let poster = if gif { self.pictures.gif_poster(&viewer.url).map(str::to_owned) } else { None };
        let preview = poster.as_deref().unwrap_or(&viewer.url);
        let texture = if !visible {
            None
        } else if let Some(path) = &viewer.local_path {
            self.pictures.texture_path(path, 1600)
        } else {
            allow_play.then(|| self.pictures.visible_gif(&ctx, &viewer.url, surface)).flatten()
                .or_else(|| active.then(|| self.pictures.cached_preview(preview, 384)).flatten())
                .or_else(|| self.pictures.texture_sized(preview, 1600))
                .or_else(|| gif.then(|| self.pictures.cached_preview(preview, 384)).flatten())
                .or_else(|| (poster.is_some() && self.pictures.image_error(preview, 1600).is_some())
                    .then(|| self.pictures.texture_sized(&viewer.url, 1600)).flatten())
        };
        let failed = if let Some(path) = &viewer.local_path {
            self.pictures.path_error(path, 1600)
        } else {
            self.pictures.image_error(preview, 1600)
                .or_else(|| self.pictures.image_error(&viewer.url, 1600))
        }.map(str::to_owned);
        let feedback = media_feedback(&ctx)
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let busy = feedback.url == viewer.url && feedback.busy;
        let mut zoom_factor = 1.;
        let mut fit = false;
        let mut original = false;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(texture.is_some(), |ui| {
                if ui.button("−").on_hover_text("Alejar").clicked() {
                    zoom_factor = 1. / 1.2;
                }
                if ui.button("+").on_hover_text("Acercar").clicked() {
                    zoom_factor = 1.2;
                }
                if ui.button("Ajustar").clicked() {
                    fit = true;
                }
                if ui.button("100 %").clicked() {
                    original = true;
                }
            });
            if let Some(path) = &viewer.local_path {
                let name = if self.owned_temporary.contains(path) { "Imagen pegada.png".into() }
                    else { path.file_name().unwrap_or_default().to_string_lossy() };
                ui.label(format!("{name} · adjunto sin enviar"));
            } else {
            if ui
                .add_enabled(!busy, theme::primary(&self.theme, "Guardar original…"))
                .clicked()
            {
                self.save_media(&viewer.url, "imagen");
            }
            if ui
                .add_enabled(!busy, egui::Button::new("Copiar imagen"))
                .clicked()
            {
                self.copy_image(&viewer.url);
            }
            if ui.button("Copiar enlace").clicked() {
                ctx.copy_text(viewer.url.clone());
                if !busy {
                    set_media_feedback(&ctx, &viewer.url, "Enlace copiado", false, false);
                }
            }
            if ui.button("Abrir original").clicked() {
                if crate::platform::open_link(&viewer.url).is_err() {
                    set_media_feedback(
                        &ctx,
                        &viewer.url,
                        "No se pudo abrir el original.",
                        false,
                        true,
                    );
                }
            }
            if gif {
                let playing = self.pictures.animation_playing(&viewer.url, surface);
                let playback = ui
                    .add_enabled(
                        self.prefs.allow_gif_playback,
                        egui::Button::new(if playing {
                            "Ⅱ Pausar GIF"
                        } else if active {
                            "Cancelar carga GIF"
                        } else if self.pictures.gif_error(&viewer.url, surface).is_some() {
                            "Reintentar GIF"
                        } else {
                            "▶ Reproducir GIF"
                        }),
                    );
                let playback = if self.prefs.allow_gif_playback { playback }
                    else { playback.on_disabled_hover_text(resources::GIF_PLAYBACK_DISABLED) };
                if playback.clicked() {
                    ctx.request_repaint();
                    if active {
                        self.pictures.stop_animation_for(&viewer.url, surface);
                    } else {
                        self.pictures.play_gif(&viewer.url, surface);
                    }
                }
            }
            }
        });
        if let Some(error)=gif.then(|| self.pictures.gif_error(&viewer.url, surface)).flatten().map(str::to_owned) {
            if self.media_error_link(ui, &error) {
                ctx.data_mut(|data| data.insert_temp(egui::Id::new("close-viewer-for-image-settings"), true));
            }
        }
        if viewer.local_path.is_none() && feedback.url == viewer.url && !feedback.text.is_empty() {
            ui.horizontal(|ui| {
                if feedback.busy {
                    ui.spinner();
                }
                if super::media_limit::is_limit_error(&feedback.text) {
                    if self.media_error_link(ui, &feedback.text) {
                        ctx.data_mut(|data| data.insert_temp(egui::Id::new("close-viewer-for-image-settings"), true));
                    }
                } else { ui.colored_label(
                    if feedback.error {
                        ui.visuals().error_fg_color
                    } else {
                        self.theme.muted
                    },
                    &feedback.text,
                ); }
            });
        }
        if let Some(error) = failed.as_ref().filter(|_| texture.is_none()) {
            ui.horizontal_wrapped(|ui| {
                if self.media_error_link(ui, error) {
                    ctx.data_mut(|data| data.insert_temp(egui::Id::new("close-viewer-for-image-settings"), true));
                }
                if ui.button("Reintentar").clicked() {
                    if let Some(path) = &viewer.local_path { self.pictures.retry_path(path, 1600); }
                    else {
                        self.pictures.retry_preview(preview, 1600);
                        if poster.is_some() { self.pictures.retry_preview(&viewer.url, 1600); }
                    }
                }
            });
        }
        ui.separator();
        let extent = ui.available_size().max(Vec2::splat(1.));
        let (canvas, response) = ui.allocate_exact_size(extent, egui::Sense::click_and_drag());
        let painter = ui
            .painter()
            .with_clip_rect(canvas.intersect(ui.clip_rect()));
        painter.rect_filled(canvas, 4., self.theme.rail);
        if let Some(texture) = texture {
            let natural = if viewer.local_path.is_none() {
                self.pictures.animation_canvas(&viewer.url).unwrap_or(texture.size_vec2())
            } else { texture.size_vec2() };
            // One slot for the one open viewer; no per-message geometry timers
            // or unbounded Context entries. A newly opened viewer starts at fit.
            let geometry_id = egui::Id::new("media-viewer-logical-canvas");
            let frame = ctx.cumulative_frame_nr();
            let previous = ctx.data_mut(|data| data.get_temp::<(String, Vec2, u64)>(geometry_id));
            if let Some((url, previous, seen)) = previous.filter(|(url, _, seen)|
                url == &viewer.url && frame.saturating_sub(*seen) <= 1) {
                let _ = (url, seen);
                rebase_viewer_geometry(viewer, previous, natural, canvas.size());
            }
            ctx.data_mut(|data| data.insert_temp(geometry_id, (viewer.url.clone(), natural, frame)));
            if fit || response.double_clicked() {
                viewer.zoom = 1.;
                viewer.pan = Vec2::ZERO;
            } else if original {
                let requested = 1. / viewer_fit(natural, canvas.size());
                zoom_viewer(viewer, natural, canvas.size(), requested, Vec2::ZERO);
            } else if zoom_factor != 1. {
                let requested = viewer.zoom * zoom_factor;
                zoom_viewer(viewer, natural, canvas.size(), requested, Vec2::ZERO);
            }
            if response.hovered() {
                let scroll = ctx.input(|i| i.raw_scroll_delta.y);
                if scroll != 0. {
                    let anchor = ctx
                        .input(|i| i.pointer.hover_pos())
                        .unwrap_or(canvas.center())
                        - canvas.center();
                    let requested = viewer.zoom * (scroll * 0.002).exp();
                    zoom_viewer(viewer, natural, canvas.size(), requested, anchor);
                }
            }
            if response.dragged() {
                viewer.pan += ctx.input(|i| i.pointer.delta());
            }
            clamp_viewer_pan(viewer, natural, canvas.size());
            let scale = viewer_fit(natural, canvas.size()) * viewer.zoom;
            let rect = egui::Rect::from_center_size(canvas.center() + viewer.pan, natural * scale);
            painter.image(
                texture.id(),
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
            let caption = format!(
                "{:.0} % · arrastra para desplazar · rueda para ampliar",
                scale * 100.
            );
            painter.text(
                canvas.left_bottom() + egui::vec2(10., -10.),
                egui::Align2::LEFT_BOTTOM,
                caption,
                egui::FontId::proportional(12.),
                self.theme.muted,
            );
            response.clone().on_hover_cursor(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        } else {
            painter.text(
                canvas.center(),
                egui::Align2::CENTER_CENTER,
                if failed.is_some() {
                    "Imagen no disponible"
                } else {
                    "Cargando imagen…"
                },
                egui::FontId::proportional(16.),
                self.theme.muted,
            );
            if failed.is_none() {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }
    pub(super) fn copy_image(&mut self, url: &str) {
        let limit = self.prefs.image_download_limit_bytes();
        let url = url.to_string();
        let ctx = self.ctx.clone();
        let command = self.command.clone();
        let Some(slot) = begin_media_operation(&ctx, &url, "Copiando imagen…") else {
            return;
        };
        std::thread::spawn(move || {
            let result = resources::decode_original(&url, limit)
                .and_then(|(w, h, p)| crate::platform::copy_image(w, h, &p));
            if let Err(error) = &result {
                let _ = command.send(UiAction {
                    kind: "local-error".into(),
                    text: error.clone(),
                    ..Default::default()
                });
            }
            let mut feedback = slot.lock().unwrap_or_else(|e| e.into_inner());
            if feedback.url == url {
                feedback.busy = false;
                feedback.error = result.is_err();
                feedback.text = result
                    .err()
                    .unwrap_or_else(|| "Imagen copiada al portapapeles".into());
            }
            drop(feedback);
            ctx.request_repaint();
        });
    }
    pub(super) fn save_media(&mut self, url: &str, name: &str) {
        let limit = self.prefs.image_download_limit_bytes();
        let name = media_file_name(url, name);
        let url = url.to_string();
        let ctx = self.ctx.clone();
        let command = self.command.clone();
        let Some(slot) = begin_media_operation(&ctx, &url, "Elige dónde guardar el original…")
        else {
            return;
        };
        std::thread::spawn(move || {
            let result = rfd::FileDialog::new()
                .set_title("Guardar imagen / GIF")
                .set_file_name(name)
                .add_filter(
                    "Imágenes y GIF",
                    &["png", "jpg", "jpeg", "gif", "webp", "bmp"],
                )
                .save_file()
                .map(|path| resources::save_original(&url, &path, limit));
            if let Some(Err(error)) = &result {
                let _ = command.send(UiAction {
                    kind: "local-error".into(),
                    text: error.clone(),
                    ..Default::default()
                });
            }
            let mut feedback = slot.lock().unwrap_or_else(|e| e.into_inner());
            if feedback.url == url {
                feedback.busy = false;
                feedback.error = result.as_ref().is_some_and(Result::is_err);
                feedback.text = match result {
                    Some(Ok(())) => "Original guardado".into(),
                    Some(Err(error)) => error,
                    None => "Guardado cancelado".into(),
                };
            }
            drop(feedback);
            ctx.request_repaint();
        });
    }
}

fn category_label(key: &str) -> &str {
    match key {
        "all" | "search" => "Todas",
        "Activities" => "Actividades",
        "Animals & Nature" => "Animales y naturaleza",
        "Flags" => "Banderas",
        "Food & Drink" => "Comida y bebida",
        "Objects" => "Objetos",
        "People & Body" => "Personas y cuerpo",
        "Smileys & Emotion" => "Caras y emociones",
        "Symbols" => "Símbolos",
        "Travel & Places" => "Viajes y lugares",
        other => other,
    }
}

fn gif_item_value(item: GifItem) -> PickerValue {
    PickerValue {
        value: item.url,
        name: short(&item.title, 150),
        image_url: item.thumbnail_url,
        animation_url: item.animation_url,
        width: item.width,
        height: item.height,
    }
}

fn gif_gallery_grid(width: f32, compact: bool, discord_layout: bool) -> (usize, f32, f32) {
    let target = match (discord_layout, compact) {
        (true, true) => 156.,
        (true, false) => 184.,
        (false, true) => 128.,
        (false, false) => 148.,
    };
    let columns = (((width + 8.) / (target + 8.)).floor() as usize)
        .clamp(1, if discord_layout { 3 } else { 5 });
    let tile = ((width - (columns - 1) as f32 * 8.) / columns as f32).floor().max(1.);
    let height = if discord_layout {
        (tile * 0.68).clamp(68., if compact { 106. } else { 148. })
    } else if compact {
        80.
    } else {
        104.
    };
    (columns, tile, height)
}

fn merge_gif_renditions(
    item: &mut PickerValue,
    sets: &mut HashMap<String, GifVariants>,
    fresh: &PickerValue,
    variants: GifVariants,
) {
    use notdiscord_core::parsing::{animation_rendition, gif_video_rendition, same_media_resource, prefer_media_url};
    if !same_media_resource(&item.value, &fresh.value) { return; }
    let mut merged = GifVariants::default();
    let previous = sets.remove(&item.value).unwrap_or_default();
    if let Some(image) = crate::pickers::thumbnail(&fresh.image_url) {
        item.image_url = if same_media_resource(&item.image_url, image) {
            prefer_media_url(&item.image_url, image).to_owned()
        } else {
            image.to_owned()
        };
    }
    let old = item.animation_url.clone();
    if animation_rendition(&fresh.animation_url) {
        item.animation_url = if same_media_resource(&old, &fresh.animation_url) {
            prefer_media_url(&old, &fresh.animation_url).to_owned()
        } else {
            fresh.animation_url.clone()
        };
    }
    for url in std::iter::once(fresh.animation_url.clone())
        .chain(variants.alternatives).chain([fresh.value.clone(), old]).chain(previous.alternatives)
    {
        if url != item.animation_url && url != item.value && animation_rendition(&url)
            && !merged.alternatives.contains(&url) {
            merged.alternatives.push(url);
            if merged.alternatives.len() == 3 { break; }
        }
    }
    for url in variants.videos.into_iter().chain(previous.videos) {
        if gif_video_rendition(&url) && !merged.videos.contains(&url) {
            merged.videos.push(url);
            if merged.videos.len() == 2 { break; }
        }
    }
    if !merged.is_empty() { sets.insert(item.value.clone(), merged); }
}

fn gif_thumbnail_source<'a>(
    value: &'a PickerValue,
    variants: Option<&'a GifVariants>,
    expired: impl Fn(&str) -> bool,
) -> Option<&'a str> {
    // Use at most two additional advertised images and then the provider
    // page. A pending, rate-limited or deferred request never advances.
    let mut stale = [""; 3];
    let mut count = 0;
    for candidate in [value.image_url.as_str(), value.animation_url.as_str(), value.value.as_str()]
        .into_iter().chain(variants.into_iter().flat_map(|v| v.alternatives.iter().take(3).map(String::as_str)))
        .filter_map(crate::pickers::thumbnail)
    {
        if stale.contains(&candidate) { continue; }
        if !expired(candidate) { return Some(candidate); }
        stale[count] = candidate;
        count += 1;
        if count == stale.len() { break; }
    }
    if crate::pickers::is_page(&value.value) {
        if count > 0 { resources::forget_expired_posters(&value.value, &stale[..count]); }
        Some(&value.value)
    } else {
        count.checked_sub(1).map(|i| stale[i])
    }
}

fn gif_picker_animation(value: &PickerValue) -> Option<&str> {
    use notdiscord_core::parsing::{animation_rendition, direct_animation, opaque_discord_attachment};
    if crate::pickers::is_page(&value.value)
        || (crate::pickers::safe_link(&value.value)
            && (direct_animation(&value.value) || opaque_discord_attachment(&value.value)))
    {
        Some(&value.value)
    } else if crate::pickers::safe_link(&value.animation_url) && animation_rendition(&value.animation_url) {
        Some(&value.animation_url)
    } else {
        None
    }
}

fn gif_picker_value(value:&Value)->PickerValue{
    let url=if s(value,"Url").is_empty(){s(value,"Value")}else{s(value,"Url")};
    let thumbnail=if s(value,"ThumbnailUrl").is_empty(){s(value,"ImageUrl")}else{s(value,"ThumbnailUrl")};
    let title=if s(value,"Title").is_empty(){s(value,"Name")}else{s(value,"Title")};
    PickerValue{value:url.into(),name:short(title,150),image_url:thumbnail.into(),animation_url:s(value,"AnimationUrl").into(),
        width:field(value,"Width").and_then(Value::as_i64).unwrap_or(0).clamp(0,8192)as i32,
        height:field(value,"Height").and_then(Value::as_i64).unwrap_or(0).clamp(0,8192)as i32}
}
fn gif_value_descriptor(value:&Value)->notdiscord_core::parsing::MediaDescriptor{gif_picker_value(value).descriptor()}
#[derive(Clone,Copy,Default,PartialEq,Eq)]
pub(super) enum GifFavorites{#[default]Unknown,Loading,Ready,Failed,Uncertain}
pub(super) struct GifFavorite{pub(super) saved:bool,pub(super) remote:Option<String>,local:Option<PickerValue>}
#[derive(Clone,Default)]
pub(super) struct PaintScope{owner:String,generation:u64,suspended:bool,pub(super) voice_active:bool}
impl PaintScope{
    pub(super) fn of(state:&AppSnapshot)->Self{
        Self{owner:state.current_user.as_ref().map_or(String::new(),|person|person.id.clone()),
            generation:state.notification_generation,suspended:state.connection_phase.suspended(),
            voice_active: !state.call_channel_id.is_empty() && (state.voice_connected || state.voice_connecting)}
    }
}
