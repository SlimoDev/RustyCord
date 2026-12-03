//! Account-scoped, bounded presentation and demand queue. Drawing never does I/O.
use super::*;
use serde_json::json;

#[derive(Clone)]
pub(super) struct Results { pub owner:String,pub generation:u64,pub query:String,pub items:Vec<MentionGame>,pub error:String,pub loading:bool }
pub(super) fn results(ctx:&egui::Context,query:&str,state:&AppSnapshot)->Option<Results>{
    ctx.data(|d|d.get_temp::<Results>(egui::Id::new("game-completion-results"))).filter(|r|
        r.owner==state.current_user.as_ref().map(|p|p.id.as_str()).unwrap_or("")&&r.generation==state.notification_generation&&r.query==query)
}
struct Cached{game:MentionGame,at:Instant,bytes:usize}
struct ProfileView { id: String, game: Option<MentionGame>, communities: bool }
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
                && view.game.as_ref().is_none_or(|g|g.profile.is_none()) {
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
    fn cache(&mut self,game:MentionGame){
        self.cache.retain(|entry|entry.game.id!=game.id);self.missing.remove(&game.id);
        self.failed.remove(&game.id);
        let bytes = game.id.len() + game.name.len() + game.icon_url.as_ref().map_or(0, String::len)
            + game.profile.as_ref().map_or(0, |p| p.description.len() + p.banner.as_ref().map_or(0, String::len)
                + p.communities.iter().map(|id| id.len()+24).sum::<usize>() + 128) + 128;
        self.cache.push_back(Cached{game,at:Instant::now(),bytes});
        while self.cache.len()>256||self.cache.iter().map(|v|v.bytes).sum::<usize>()>1024*1024{self.cache.pop_front();}
    }
    fn mark_failed(&mut self, id: &str, error: &str) {
        if self.failed.len() < 256 {
            self.failed.insert(id.into(), error.chars().take(160).collect());
        }
    }
    fn known<'a>(&'a self, id:&str, explicit:&'a [MentionGame])->Option<&'a MentionGame>{
        explicit.iter().find(|g|g.id==id).or_else(|| self.cache.iter().find(|e|e.game.id==id).map(|e| &e.game))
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
        for game in &items{
            if let Some(profile) = self.profile.as_mut().filter(|v| v.id == game.id) {
                profile.game = Some(game.clone());
            }
            self.cache(game.clone());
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
        if response.clicked() && (over_glyph || response.has_focus() && pointer.is_none()) {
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
        let game = game.filter(|g| g.profile.is_some()).or(cached).or(game).cloned();
        if game.as_ref().is_none_or(|g| g.profile.is_none()) {
            self.game_mentions.failed.remove(id);
            self.game_mentions.want(id);
        }
        self.game_mentions.profile = Some(ProfileView { id: id.into(), game, communities: false });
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
        let status = &mut self.game_mentions;
        let loading = status.wanted.iter().any(|s| s==id)
            || status.pending.values().any(|p| p.stamp["ids"].as_array().into_iter().flatten().any(|v| v.as_str()==Some(id)));
        super::dialogs::centered_dialog(ctx, "Perfil del juego", "game-profile", egui::vec2(760., 456.))
            .open(open).show(ctx, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8., 12.);
                if let Some(game) = view.game.as_ref() {
                    let p = game.profile.as_deref();
                    ui.horizontal_wrapped(|ui| {
                        if theme::tab(ui, &self.theme, "Resumen", !view.communities).clicked() { view.communities = false; }
                        if theme::tab(ui, &self.theme, "Comunidades", view.communities).clicked() { view.communities = true; }
                    });
                    let banner = p.and_then(|g| g.banner.as_ref())
                        .filter(|_| !self.prefs.lightweight_appearance);
                    let image = banner.or(game.icon_url.as_ref());
                    let wide = ui.available_width() >= 560.;
                    let cover = if banner.is_some() && wide { egui::vec2(300., 148.) }
                        else if image.is_some() { egui::vec2(72., 72.) }
                        else { egui::Vec2::ZERO };
                    let indent = if image.is_some() { cover.x + 16. } else { 0. };
                    let title = ui.painter().layout(game.name.clone(),
                        theme::author_font_id(if wide { 24. } else { 18. }),
                        self.theme.ink, (ui.available_width()-32.-indent).max(36.));
                    let (hero, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 32. + title.size().y.max(cover.y).max(56.)), egui::Sense::hover());
                    theme::gradient(ui, hero, self.theme.selected, self.theme.header);
                    ui.painter().galley(hero.left_center()+egui::vec2(16.+indent, -title.size().y/2.), title, self.theme.ink);
                    if let Some(url) = image {
                        let rect = egui::Rect::from_center_size(hero.left_center()+egui::vec2(16.+cover.x/2.,0.),cover);
                        if ui.is_rect_visible(rect) && let Some(t) = self.pictures.texture_sized(url, if banner.is_some(){256}else{64}) {
                            let shape = t.size_vec2();
                            let fit = (cover.x/shape.x.max(1.)).min(cover.y/shape.y.max(1.));
                            egui::Image::new(&t).corner_radius(8).paint_at(ui,egui::Rect::from_center_size(rect.center(),shape*fit));
                        }
                    }
                    if view.communities {
                        let mut found = false;
                        if let Some(p) = p {
                            for guild in &p.communities {
                                if let Some(known) = state.guilds.iter().find(|item|item.id == *guild) {
                                    ui.label(theme::author_text(&known.name, 16.));
                                    found = true;
                                }
                            }
                        }
                        if !found { ui.label("No hay comunidades identificadas entre tus servidores."); }
                        ui.small("Puedes consultar otras comunidades en Discord.");
                    } else {
                        ui.label(theme::author_text("Acerca del juego", 18.));
                        if let Some(description) = p.map(|p| &p.description).filter(|s|!s.is_empty()) {
                            ui.add(egui::Label::new(description).selectable(true).wrap());
                        } else if !loading { ui.label("Discord no incluyó una descripción del juego."); }
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        let url = format!("https://discord.com/games/{id}");
                        if ui.add(theme::primary(&self.theme,"Ver en Discord")).clicked() { ctx.open_url(egui::OpenUrl::new_tab(url.clone())); }
                        if let Some(product) = p.and_then(|p|p.steam_id) && ui.button("Abrir en Steam").clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(format!("https://store.steampowered.com/app/{product}/")));
                        }
                        if ui.button("Copiar enlace").clicked() { ctx.copy_text(url); }
                    });
                }
                if status.suspended { ui.label("Esperando conexión…"); }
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
        if *open { status.profile = Some(view); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
