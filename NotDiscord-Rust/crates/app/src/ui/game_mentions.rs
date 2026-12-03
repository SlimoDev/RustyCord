//! Account-scoped, bounded presentation and demand queue. Drawing never does I/O.
use super::*;
use serde_json::json;

#[derive(Clone)]
pub(super) struct Results { pub owner:String,pub generation:u64,pub query:String,pub items:Vec<MentionGame>,pub error:String,pub loading:bool }
pub(super) fn results(ctx:&egui::Context,query:&str,state:&AppSnapshot)->Option<Results>{
    ctx.data(|d|d.get_temp::<Results>(egui::Id::new("game-completion-results"))).filter(|r|
        r.owner==state.current_user.as_ref().map(|p|p.id.as_str()).unwrap_or("")&&r.generation==state.notification_generation&&r.query==query)
}
struct Cached{game:MentionGame,at:Instant,bytes:usize,resolved:bool}
struct ProfileView { id: String, game: Option<MentionGame>, communities: bool, gallery: bool, index: usize, needs_lookup: bool }
struct Pending{stamp:Value,at:Instant}
struct Search{editor:String,query:String,revision:u64,opening:String,at:Instant,sent:bool,items:Vec<MentionGame>,error:String}
#[derive(Default)]
pub(super) struct State {
    owner:String,generation:u64,cache:VecDeque<Cached>,missing:HashMap<String,Instant>,
    visible_scope:(String,String),
    suspended: bool,
    failed: HashMap<String,String>,
    profile: Option<ProfileView>,
    wanted:Vec<String>,pending:HashMap<String,Pending>,search:Option<Search>,commands:Vec<(String,Value)>,
}
impl State{
    pub(super) fn close_profile(&mut self) { self.profile = None; }
    pub(super) fn sync(&mut self,ctx:&egui::Context,state:&AppSnapshot){
        let owner=state.current_user.as_ref().filter(|_|state.signed_in).map(|p|p.id.as_str()).unwrap_or("");
        if self.owner!=owner||self.generation!=state.notification_generation{
            *self=Self{owner:owner.into(),generation:state.notification_generation,..Default::default()};
            ctx.data_mut(|data|data.remove::<Results>(egui::Id::new("game-completion-results")));
        }
        let scope=(state.view.clone(),state.selected_channel_id.clone());
        let suspended = state.connection_phase.suspended();
        if self.visible_scope != scope { self.profile = None; }
        if self.visible_scope!=scope || suspended != self.suspended {
            self.suspended = suspended;
            self.failed.clear();
            self.cancel_search();
            self.visible_scope=scope;self.wanted.clear();self.missing.clear();
            let old:Vec<_>=self.pending.iter().filter(|(_,p)|s(&p.stamp,"editor")=="visible-game-mentions").map(|(id,_)|id.clone()).collect();
            for id in old{if let Some(p)=self.pending.remove(&id){self.commands.push(("game-catalog-cancel".into(),p.stamp));}}
            if !suspended && let Some(view) = &self.profile
                && view.needs_lookup {
                let id = view.id.clone();
                self.want(&id);
            }
        }
        if self.search.as_ref().is_some_and(|search|state.view!="chat"||search.editor!=state.selected_channel_id){self.cancel_search();}
        self.cache.retain(|entry|entry.at.elapsed()<Duration::from_secs(300));
        // An unavailable/rejected ID is not polled by repainting. A new view
        // intent or explicit message metadata can ask again; keep a bounded set.
        while self.missing.len()>256 {if let Some(id)=self.missing.iter().min_by_key(|(_,at)|**at).map(|(id,_)|id.clone()){self.missing.remove(&id);}else{break;}}
        let expired:Vec<_>=self.pending.iter().filter(|(_,p)|p.at.elapsed()>Duration::from_secs(40)).map(|(id,_)|id.clone()).collect();
        for id in expired{if let Some(pending)=self.pending.remove(&id){
            for id in pending.stamp["ids"].as_array().into_iter().flatten().filter_map(Value::as_str){
                self.mark_failed(id, "El catálogo tardó demasiado en responder.");
            }
            if let Some(search)=self.search.as_mut().filter(|search|search.opening==s(&pending.stamp,"opening")){search.error="El catálogo no respondió. Cambia la búsqueda para reintentar.".into();}
        }}
    }
    fn cache(&mut self,game:MentionGame,resolved:bool){
        self.cache.retain(|entry|entry.game.id!=game.id);self.missing.remove(&game.id);
        self.failed.remove(&game.id);
        let bytes = game.estimated_bytes() + 64;
        self.cache.push_back(Cached{game,at:Instant::now(),bytes,resolved});
        while self.cache.len()>256||self.cache.iter().map(|v|v.bytes).sum::<usize>()>1024*1024{self.cache.pop_front();}
    }
    fn mark_failed(&mut self, id: &str, error: &str) {
        if self.failed.len() < 256 {
            self.failed.insert(id.into(), error.chars().take(160).collect());
        }
    }
    pub(super) fn known<'a>(&'a self, id:&str, explicit:&'a [MentionGame])->Option<&'a MentionGame>{
        let cached = self.cache.iter().find(|e|e.game.id==id).map(|e| &e.game);
        cached.filter(|g|g.restricted).or_else(|| explicit.iter().find(|g|g.id==id)).or(cached)
    }
    fn want(&mut self,id:&str){
        if self.suspended || self.failed.contains_key(id) || self.failed.len()>=256 || self.missing.len()>=256 {return;}
        if self.owner.is_empty()||self.missing.contains_key(id)||self.wanted.len()>=20||self.wanted.iter().any(|v|v==id)
            ||self.pending.values().any(|p|p.stamp["ids"].as_array().is_some_and(|ids|ids.iter().any(|v|v.as_str()==Some(id)))){return;}
        self.wanted.push(id.into());
    }
    pub(super) fn receive(&mut self,data:&Value,state:&AppSnapshot,ctx:&egui::Context){
        self.sync(ctx,state);let stamp=&data["stamp"];let request=s(stamp,"request");
        let Some(pending)=self.pending.get(request) else{return;};
        if pending.stamp!=*stamp||s(stamp,"owner")!=self.owner||stamp["generation"].as_u64()!=Some(self.generation){return;}
        self.pending.remove(request);
        let items:Vec<MentionGame>=serde_json::from_value(data["items"].clone()).unwrap_or_default();
        let items:Vec<_>=items.into_iter().take(20).filter(|g|notdiscord_core::parsing::valid_id(&g.id)&&g.name.len()<=512
            &&g.icon_url.as_ref().is_none_or(|url|url.len()<=2048&&notdiscord_core::parsing::trusted_media(url))).collect();
        let error = s(data,"error");
        let resolved = s(stamp,"editor") == "visible-game-mentions";
        for game in &items{
            if !resolved && !game.restricted && self.cache.iter().any(|e| e.game.id == game.id && e.resolved) { continue; }
            if let Some(profile) = self.profile.as_mut().filter(|v| v.id == game.id) {
                if resolved || profile.game.is_none() || game.restricted {
                    let mut fresh = game.clone();
                    if let Some(old) = profile.game.take() {
                        fresh.icon_url = fresh.icon_url.or(old.icon_url);
                        fresh.profile = fresh.profile.or(old.profile);
                    }
                    profile.game = Some(fresh);
                    profile.needs_lookup = !resolved;
                }
            }
            self.cache(game.clone(),resolved);
        }
        for id in stamp["ids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !items.iter().any(|g| g.id == id) {
                if error.is_empty() { self.missing.insert(id.into(),Instant::now()); }
                else { self.mark_failed(id, &error); }
            }
        }
        if let Some(search)=self.search.as_mut().filter(|search|search.opening==s(stamp,"opening")&&search.query==s(stamp,"query")&&Some(search.revision)==stamp["revision"].as_u64()){
            search.items=items;search.error=s(data,"error").chars().take(240).collect();
        }
    }
    fn stamp(&self,editor:&str,opening:&str,revision:u64,query:&str,ids:&[String])->Value{
        json!({"owner":self.owner,"generation":self.generation,"editor":editor,"opening":opening,
            "request":uuid::Uuid::new_v4().to_string(),"revision":revision,"query":query,"ids":ids})
    }
    fn cancel_search(&mut self){if let Some(old)=self.search.take(){
        self.commands.push(("game-catalog-cancel".into(),json!({"owner":self.owner,"generation":self.generation,"editor":old.editor,"opening":old.opening})));
        self.pending.retain(|_,p|s(&p.stamp,"opening")!=old.opening);
    }}
    fn search(&mut self,ctx:&egui::Context,state:&AppSnapshot,editor:&str,revision:u64,query:Option<&str>){
        self.sync(ctx,state);let query=query.and_then(|s|s.strip_prefix("@game ")).map(str::trim).filter(|s|!s.is_empty());
        if let Some(query)=query{
            if self.search.as_ref().is_none_or(|s|s.editor!=editor||s.query!=query||s.revision!=revision){
                self.cancel_search();self.search=Some(Search{editor:editor.into(),query:query.into(),revision,opening:uuid::Uuid::new_v4().to_string(),at:Instant::now(),sent:false,items:Vec::new(),error:String::new()});
            }
            let search=self.search.as_ref().unwrap();
            if !self.suspended && !search.sent&&search.at.elapsed()>=Duration::from_millis(250)&&self.pending.len()<2{
                let stamp=self.stamp(editor,&search.opening,revision,&search.query,&[]);
                self.pending.insert(s(&stamp,"request").into(),Pending{stamp:stamp.clone(),at:Instant::now()});
                self.commands.push(("game-catalog".into(),stamp));self.search.as_mut().unwrap().sent=true;
            }
            let search=self.search.as_ref().unwrap();let loading=search.error.is_empty()&&(!search.sent||self.pending.values().any(|p|s(&p.stamp,"opening")==search.opening));
            if loading && !self.suspended {ctx.request_repaint_after(Duration::from_millis(100));}
            let result=Results{owner:self.owner.clone(),generation:self.generation,query:format!("@game {query}"),items:search.items.iter().filter(|game|!game.restricted||state.game_mentions_nsfw_allowed).cloned().collect(),error:search.error.clone(),loading};
            ctx.data_mut(|data|data.insert_temp(egui::Id::new("game-completion-results"),result));
        }else{self.cancel_search();ctx.data_mut(|data|data.remove::<Results>(egui::Id::new("game-completion-results")));}
    }
    fn flush(&mut self)->Vec<(String,Value)>{
        if !self.wanted.is_empty()&&self.pending.len()<2&&!self.owner.is_empty()
            &&!self.pending.values().any(|pending|s(&pending.stamp,"editor")=="visible-game-mentions"){
            let ids=std::mem::take(&mut self.wanted);let opening=uuid::Uuid::new_v4().to_string();
            let stamp=self.stamp("visible-game-mentions",&opening,0,"",&ids);
            self.pending.insert(s(&stamp,"request").into(),Pending{stamp:stamp.clone(),at:Instant::now()});self.commands.push(("game-catalog".into(),stamp));
        }
        std::mem::take(&mut self.commands)
    }
}
impl NotDiscordUi{
    pub(super) fn update_game_query(&mut self,ctx:&egui::Context,state:&AppSnapshot,editor:&str,revision:u64,query:Option<&str>){self.game_mentions.search(ctx,state,editor,revision,query);}
    pub(super) fn flush_game_queries(&mut self){
        for (kind,stamp) in self.game_mentions.flush(){let query=s(&stamp,"query");self.send(&kind,"",query,&stamp.to_string(),"");}
    }
    pub(super) fn message_game(&mut self,ui:&mut egui::Ui,id:&str,explicit:&[MentionGame],state:&AppSnapshot,size:f32,style:notdiscord_core::markdown::Style)->egui::Response {
        let game = self.game_mentions.known(id, explicit);
        let hidden = game.is_some_and(|g| g.restricted && !state.game_mentions_nsfw_allowed);
        let visible = game.filter(|_| !hidden);
        let name = visible.map(|g|g.name.as_str()).unwrap_or("Juego no disponible");
        let icon = visible.and_then(|g| g.icon_url.as_deref());
        let mut icon_click = false;
        if let Some(url) = icon {
            let side = size.ceil() + 2.;
            let (rect, hit) = ui.allocate_exact_size(egui::vec2(side+4.,side+2.),egui::Sense::click());
            if ui.is_rect_visible(rect) {
                ui.painter().rect_filled(rect, 3., self.theme.selected);
                if let Some(t) = self.pictures.texture_sized(url,64) {
                    egui::Image::new(&t).corner_radius(3).paint_at(ui,egui::Rect::from_center_size(rect.center(),egui::Vec2::splat(side)));
                } else {
                    ui.painter().text(rect.center(),egui::Align2::CENTER_CENTER,"@",egui::FontId::proportional(size),self.theme.ink);
                }
            }
            hit.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link,true,name));
            icon_click = hit.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Ver perfil del juego").clicked();
        }
        let (position, galley, response) = egui::Label::new(theme::markdown_text(name,size,self.theme.ink,style))
            .selectable(true).sense(egui::Sense::click_and_drag()).layout_in_ui(ui);
        let can_open = !hidden && notdiscord_core::parsing::valid_id(id);
        let pointer = response.interact_pointer_pos();
        let mut over_glyph = false;
        for row in &galley.rows {
            // The first wrapped row can start after ordinary text in this line.
            // Exclude that indentation from both the background and click area.
            let rect = row.rect_without_leading_space().translate(position.to_vec2()).intersect(ui.clip_rect());
            over_glyph |= pointer.is_some_and(|p| rect.contains(p));
            ui.painter().rect_filled(rect, 3., self.theme.selected);
        }
        if !super::chat::register_history_atom(ui, &response, position, galley.clone(), &format!("<@${id}>")) {
            egui::text_selection::LabelSelectionState::label_text_selection(ui,&response,position,galley,self.theme.ink,egui::Stroke::NONE);
        }
        if !can_open { return response; }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Link, true, name));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Ver perfil del juego");
        if icon_click || response.clicked() && (over_glyph || response.has_focus() && pointer.is_none()) {
            self.open_game_profile(id, explicit, state);
        } else if game.is_none() && ui.is_rect_visible(response.rect) {
            self.game_mentions.want(id);
        }
        response
    }

    pub(super) fn open_game_profile(&mut self, id: &str, explicit: &[MentionGame], state: &AppSnapshot) {
        self.game_mentions.sync(&self.ctx, state);
        if !notdiscord_core::parsing::valid_id(id) || !state.signed_in { return; }
        let game = self.game_mentions.known(id, explicit);
        let cached = self.game_mentions.known(id, &[]);
        if !state.game_mentions_nsfw_allowed && [game, cached].iter().flatten().any(|g| g.restricted) {
            return;
        }
        let full = self.game_mentions.cache.iter().find(|e| e.game.id == id && e.resolved);
        let game = full.map(|e| &e.game).filter(|g| g.profile.is_some())
            .or(game.filter(|g| g.profile.is_some())).or(cached).or(game).cloned();
        let needs_lookup = full.is_none() && game.as_ref().and_then(|g|g.profile.as_deref())
            .is_none_or(|p| p.gallery.is_empty());
        if needs_lookup {
            self.game_mentions.failed.remove(id);
            self.game_mentions.missing.remove(id);
            // An explicit click takes precedence over passive mentions.
            if self.game_mentions.wanted.len() == 20 { self.game_mentions.wanted.pop(); }
            self.game_mentions.want(id);
        }
        self.game_mentions.profile = Some(ProfileView { id: id.into(), game, communities: false,
            gallery: !self.prefs.lightweight_appearance, index: 0, needs_lookup });
        self.dialog = Some(Dialog::GameProfile(id.into()));
    }

    pub(super) fn draw_game_profile(&mut self, ctx: &egui::Context, state: &AppSnapshot, id: &str, open: &mut bool) {
        self.game_mentions.sync(ctx, state);
        let Some(mut view) = self.game_mentions.profile.take().filter(|v| v.id == id) else {
            *open = false;
            return;
        };
        if !state.game_mentions_nsfw_allowed &&
            (view.game.as_ref().is_some_and(|g| g.restricted)
                || self.game_mentions.known(id, &[]).is_some_and(|g|g.restricted)) {
            *open = false;
            return;
        }
        let status = &self.game_mentions;
        let loading = status.wanted.iter().any(|s| s==id)
            || status.pending.values().any(|p| p.stamp["ids"].as_array().into_iter().flatten().any(|v| v.as_str()==Some(id)));
        super::dialogs::centered_dialog(ctx, "Perfil del juego", "game-profile", egui::vec2(944., 668.))
            .opaque(ctx).open(open).show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8., 12.);
                if let Some(game) = view.game.take() {
                    self.game_details(ui, &mut view, &game, state, loading);
                    view.game = Some(game);
                }
                let status = &mut self.game_mentions;
                if status.suspended && view.needs_lookup { ui.label("Esperando conexión…"); }
                else if loading { ui.label("Consultando la ficha…"); }
                else if let Some(error) = status.failed.get(id) {
                    ui.label(error);
                    if ui.button("Reintentar").clicked() {
                        status.failed.remove(id);
                        status.want(id);
                    }
                } else if view.game.is_none() {
                    ui.label("El juego no está disponible para esta cuenta.");
                }
            });
        if *open { self.game_mentions.profile = Some(view); }
    }

    // A single visible slide, no carousel timer, prefetch or second image cache.
    fn profile_image(&mut self, ui: &mut egui::Ui, rect: egui::Rect, url: &str, limit: u32) {
        if !ui.is_rect_visible(rect) { return; }
        let scale = ui.ctx().pixels_per_point().max(0.5);
        let side = (rect.width().max(rect.height()) * scale).ceil() as u32;
        let side = side.clamp(64, limit);
        let source = notdiscord_core::game_mentions::profile_art_source(url, side);
        if let Some(texture) = self.pictures.texture_sized(&source, side) {
            let pixels = texture.size_vec2();
            let fit = (rect.width()/pixels.x).min(rect.height()/pixels.y).min(1./scale);
            let actual = egui::Rect::from_center_size(rect.center(), pixels * fit);
            egui::Image::new(&texture).corner_radius(8).paint_at(ui, actual);
        } else if self.pictures.image_error(&source, side).is_some() {
            let button = egui::Rect::from_center_size(rect.center(), egui::vec2(40.,32.));
            if ui.put(button, egui::Button::new("↻")).on_hover_text("Reintentar imagen").clicked() {
                self.pictures.retry(&source, side);
            }
        } else {
            ui.painter().rect_filled(rect, 8, self.theme.surface);
        }
    }

    fn game_details(&mut self, ui: &mut egui::Ui, view: &mut ProfileView, game: &MentionGame, state: &AppSnapshot, loading: bool) {
        let empty = notdiscord_core::models::GameProfile::default();
        let p = game.profile.as_deref().unwrap_or(&empty);
        let link = format!("https://discord.com/games/{}", view.id);
        ui.horizontal_wrapped(|ui| {
            if theme::tab(ui, &self.theme, "Resumen", !view.communities).clicked() { view.communities = false; }
            if theme::tab(ui, &self.theme, "Comunidades", view.communities).clicked() { view.communities = true; }
            let actions = |ui: &mut egui::Ui| {
                if ui.add(theme::primary(&self.theme,"Ver en Discord")).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(link.clone()));
                }
                if ui.button("Copiar enlace").clicked() { ui.ctx().copy_text(link.clone()); }
            };
            if ui.available_size_before_wrap().x >= 260. {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), actions);
            } else {
                actions(ui);
            }
        });
        let width = ui.available_width();
        let wide = width >= 610.;
        let portrait = p.cover.as_ref().or(game.icon_url.as_ref());
        let w = if wide { 96. } else { 56. };
        let art = egui::vec2(w, if p.cover.is_some() { w*1.32 } else { w });
        let indent = if portrait.is_some() && width >= 280. { art.x+16. } else { 0. };
        let text_width = (width-32.-indent).max(1.);
        let title = ui.painter().layout(game.name.clone(), theme::author_font_id(if wide {28.} else {19.}), self.theme.ink,text_width);
        let mut lines = vec![title];
        for line in [&p.genres, &p.companies].into_iter().filter(|l| !l.is_empty()) {
            lines.push(ui.painter().layout(line.clone(),egui::FontId::proportional(14.),self.theme.ink,text_width));
        }
        let height = lines.iter().map(|g|g.size().y+4.).sum::<f32>()-4.;
        let (hero,_) = ui.allocate_exact_size(egui::vec2(width,32.+height.max(if indent>0. {art.y} else {56.})),egui::Sense::hover());
        theme::gradient(ui, hero, self.theme.selected, self.theme.header);
        let mut at=hero.left_center()+egui::vec2(16.+indent,-height*0.5);
        for line in lines {
            let step = line.size().y+4.;
            ui.painter().galley(at, line, self.theme.ink);
            at.y += step;
        }
        if indent>0. && let Some(url)=portrait {
            let rect=egui::Rect::from_center_size(hero.left_center()+egui::vec2(16.+art.x/2.,0.),art);
            self.profile_image(ui,rect,url,384);
        }
        if view.communities {
            let mut found = false;
            for guild in &p.communities {
                if let Some(known) = state.guilds.iter().find(|item| item.id == *guild) {
                    ui.add(egui::Label::new(theme::author_text(&known.name,16.)).wrap());
                    found = true;
                }
            }
            if !found { ui.label("No hay comunidades identificadas entre tus servidores."); }
            ui.small("Puedes consultar otras comunidades en Discord.");
            return;
        }
        let slides = if !p.gallery.is_empty() { p.gallery.as_slice() } else { p.banner.as_slice() };
        let details = |ui: &mut egui::Ui| {
            if let Some(id) = p.steam_id && ui.add_sized([ui.available_width().min(344.),36.], egui::Button::new("Abrir en Steam")).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(format!("https://store.steampowered.com/app/{id}/")));
            }
            ui.label(theme::author_text("Acerca del juego",18.));
            if !p.description.is_empty() {
                ui.add(egui::Label::new(&p.description).selectable(true).wrap());
            } else if !loading { ui.label("Discord no incluyó una descripción."); }
            if let Some(total) = p.steam_reviews {
                ui.separator();
                ui.label(theme::author_text("Reseñas en Steam",16.));
                ui.label(format!("{total} en total"));
                if let Some(n) = p.steam_recent_reviews { ui.small(format!("{n} recientes")); }
            }
        };
        if slides.is_empty() { details(ui); return; }
        if !view.gallery {
            view.gallery = ui.button("Mostrar imágenes del juego").on_hover_text("Modo ligero · Cargar solo la imagen seleccionada").clicked();
            if !view.gallery { details(ui); return; }
        }
        view.index = view.index.min(slides.len()-1);
        let mut gallery = |ui: &mut egui::Ui| {
            let w=ui.available_width();
            let (rect,_) = ui.allocate_exact_size(egui::vec2(w,w*9./16.),egui::Sense::hover());
            ui.painter().rect_filled(rect,8,self.theme.rail);
            self.profile_image(ui,rect,&slides[view.index],768);
            ui.horizontal_wrapped(|ui|{
                if slides.len()>1 {
                    if ui.button("Anterior").clicked() { view.index=(view.index+slides.len()-1)%slides.len(); }
                    ui.label(format!("{} / {}",view.index+1,slides.len()));
                    if ui.button("Siguiente").clicked() { view.index=(view.index+1)%slides.len(); }
                }
                if self.prefs.lightweight_appearance && ui.button("Ocultar imágenes").clicked(){ view.gallery=false; }
            });
        };
        if wide {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui|{ui.set_width(width*0.59); gallery(ui);});
                ui.add_space(8.);
                ui.vertical(|ui| { ui.set_width(ui.available_width()); details(ui); });
            });
        } else {
            gallery(ui);
            details(ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_profile_is_enriched_once_and_not_replaced_by_a_late_suggestion() {
        let (mut app, _, _commands) = super::super::tests::harness();
        let ctx = app.ctx.clone();
        let mut state = super::super::tests::signed_in("100");
        state.view = "chat".into();
        state.selected_channel_id = "200".into();
        let partial = notdiscord_core::game_mentions::parse(&json!([{"id":"900","name":"Game","description":"Short"}]));
        app.open_game_profile("900", &partial, &state);
        let (_, stamp) = app.game_mentions.flush().pop().unwrap();
        assert_eq!(stamp["ids"],json!(["900"]));
        let full = notdiscord_core::game_mentions::parse(&json!([{"id":"900","name":"Game","description":"Long",
            "genres":["Indie"]}]));
        app.game_mentions.receive(&json!({"items":full,"stamp":stamp}),&state,&ctx);
        let late = app.game_mentions.stamp("200", "opening", 0, "game", &[]);
        app.game_mentions.pending.insert(s(&late,"request").into(),Pending{stamp:late.clone(),at:Instant::now()});
        app.game_mentions.receive(&json!({"items":partial,"stamp":late}),&state,&ctx);
        app.game_mentions.close_profile();
        app.open_game_profile("900", &partial, &state);
        assert!(app.game_mentions.flush().is_empty());
        let view = app.game_mentions.profile.as_ref().unwrap();
        assert_eq!(view.game.as_ref().unwrap().profile.as_ref().unwrap().genres, "Indie");
        state.game_mentions_nsfw_allowed = false;
        let mut restricted = full[0].clone();
        restricted.restricted = true;
        app.game_mentions.cache(restricted,true);
        assert!(app.game_mentions.known("900",&partial).unwrap().restricted);
        let mut open = true;
        app.draw_game_profile(&ctx,&state,"900",&mut open);
        assert!(!open);
    }

    #[test]
    fn transient_error_stops_until_reconnect_and_old_response_cannot_replace_a_new_request() {
        let ctx = egui::Context::default();
        let mut state = super::super::tests::signed_in("100");
        state.view = "chat".into();
        state.selected_channel_id = "200".into();
        let mut ui = State::default();
        ui.sync(&ctx, &state);
        ui.want("900");
        let (_, stamp) = ui.flush().pop().unwrap();
        let bad = json!({"stamp":stamp, "items":[], "error":"Fallo temporal"});
        ui.receive(&bad, &state, &ctx);
        for _ in 0..100 { ui.want("900"); }
        assert!(ui.flush().is_empty() && !ui.missing.contains_key("900"));
        state.connection_phase = ConnectionPhase::Recovering;
        ui.sync(&ctx, &state); ui.want("900"); assert!(ui.flush().is_empty());
        state.connection_phase = ConnectionPhase::Synchronized;
        ui.sync(&ctx, &state); ui.want("900");
        let (_, fresh) = ui.flush().pop().unwrap();
        ui.receive(&bad, &state, &ctx);
        assert!(ui.failed.is_empty());
        ui.receive(&json!({"stamp":fresh,"items":[]}), &state, &ctx);
        ui.want("900");
        assert!(ui.flush().is_empty() && ui.missing.contains_key("900"));
    }
}
