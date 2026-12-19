use super::*;
use crate::sounds::SoundboardPlayer;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct Board {
    player: SoundboardPlayer,
    volume: Option<u8>,
    pub(super) suppressed: bool,
    preview: bool,
    playback: u64,
    source: String,
    items: Vec<Value>,
    permissions: Option<(bool, bool)>,
    error: String,
    status: String,
    loading: bool,
    sending: bool,
    send_number: u64,
    managing: bool,
    change_number: u64,
    management: (bool, bool),
    manage_cancel: CancellationToken,
    playing: bool,
    request: u64,
    load_cancel: CancellationToken,
    send_cancel: CancellationToken,
    last_send: Option<(String, Instant)>,
    last_effect: Option<Instant>,
}
impl Board {
    pub(super) fn reset(&mut self) {
        self.load_cancel.cancel();
        self.send_cancel.cancel();
        self.manage_cancel.cancel();
        self.player.stop();
        *self = Self::default();
    }
    fn stop(&mut self) {
        self.player.stop();
        self.preview = false;
        self.playing = false;
        self.playback += 1;
    }
    fn volume(&mut self, data: &std::path::Path) -> u8 {
        *self.volume.get_or_insert_with(|| {
            let saved: Value = storage::read_json(&data.join("soundboard.json"), 1024);
            saved["volume"].as_u64().unwrap_or(100).min(100) as u8
        })
    }
}

fn sound_id(value: &Value) -> Option<String> {
    let number = value.as_u64().or_else(|| {
        let id = value.as_str()?;
        parsing::valid_id(id).then(|| id.parse().ok()).flatten()
    })?;
    (number > 0).then(|| number.to_string())
}

fn catalog(items: &mut Vec<Value>, value: &Value, guild: &str) {
    for raw in value.as_array().into_iter().flatten().take(512) {
        let Some(id) = sound_id(&raw["sound_id"]) else {
            continue;
        };
        if (!raw["guild_id"].is_null() && s(raw, "guild_id") != guild)
            || items.iter().any(|old| old["id"] == id)
        {
            continue;
        }
        let name = parsing::limited(s(raw, "name").trim(), 64);
        if name.is_empty() {
            continue;
        }
        items.push(json!({
            "creator":s(&raw["user"],"id"),
            "id":id,"name":name,"emoji":parsing::limited(&s(raw,"emoji_name"),24),
            "emoji_id":sound_id(&raw["emoji_id"]).unwrap_or_default(),
            "guild_id":guild,"available":raw["available"].as_bool().unwrap_or(true),
            "volume":raw["volume"].as_f64().unwrap_or(1.).clamp(0.,1.)
        }));
    }
}

impl Controller {
    fn board_audible(&self) -> bool {
        self.state.voice_connected
            && !self.voice_channel.is_empty()
            && !self.state.self_deaf
            && !self
                .call_people
                .get(&self.me())
                .is_some_and(|p| p.server_deaf)
    }
    fn board_permissions(&self) -> (bool, bool) {
        let bits = self.voice_permission_bits();
        let required = (1 << 20) | (1 << 21) | (1 << 42);
        let allowed = self.board_audible()
            && !self.voice_lifecycle.board.suppressed
            && !self
                .call_people
                .get(&self.me())
                .is_some_and(|p| p.server_mute)
            && !self.media_transport_suspended()
            && self.gateway.as_ref().is_some_and(|g| g.is_ready())
            && bits & required == required;
        (allowed, allowed && bits & (1 << 45) != 0)
    }
    fn board_management(&self) -> (bool, bool) {
        if !self.voice_lifecycle.board.source.is_empty()
            || self.media_transport_suspended()
            || !self.state.voice_connected
        {
            return (false, false);
        }
        let Some((acl, _)) = self.voice_guild_access() else {
            return (false, false);
        };
        if acl.timed_out || acl.user_id != self.me() || acl.guild_id != self.voice_guild {
            return (false, false);
        }
        (
            acl.base_permissions & (1 << 43) != 0,
            acl.base_permissions & (1 << 30) != 0,
        )
    }
    fn manageable(&self, item: &Value, rights: (bool, bool)) -> bool {
        !self.voice_guild.is_empty()
            && item["guild_id"] == self.voice_guild
            && (rights.1 || (rights.0 && item["creator"] == self.me()))
    }
    fn manage_board(&mut self, a: &UiAction, api: Api) -> Result<(), String> {
        let rights = self.board_management();
        let board = &self.voice_lifecycle.board;
        if board.managing
            || board.loading
            || !board.source.is_empty()
            || self.voice_guild.is_empty()
        {
            return Err("Espera a que termine la carga del servidor de la llamada.".into());
        }
        let create = a.kind == "soundboard-create";
        let delete = a.kind == "soundboard-delete";
        if create && (!rights.0 || !a.id.is_empty())
            || !create
                && !board
                    .items
                    .iter()
                    .any(|v| v["id"] == a.id && self.manageable(v, rights))
        {
            return Err("No tienes permiso para modificar este sonido.".into());
        }
        let fields: Value = serde_json::from_str(&a.text).unwrap_or_default();
        let name = s(&fields, "name").trim().to_string();
        let volume = fields["volume"].as_f64().unwrap_or(-1.);
        let emoji = s(&fields, "emoji");
        let path = s(&fields, "path");
        if !delete && (!(2..=32).contains(&name.chars().count()) || !(0.0..=1.0).contains(&volume))
        {
            return Err("Revisa el nombre y el volumen del sonido.".into());
        }
        let guild = self.voice_guild.clone();
        let id = a.id.clone();
        let done = self.board_reply("soundboard-managed", board.change_number + 1);
        let board = &mut self.voice_lifecycle.board;
        board.manage_cancel = CancellationToken::new();
        let cancel = board.manage_cancel.clone();
        board.managing = true;
        board.change_number += 1;
        self.launch(done,None,async move {
            let operation=async {
                let response=if create {
                    let bytes=tokio::task::spawn_blocking(move||crate::sounds::read_board_upload(std::path::Path::new(&path)))
                        .await.map_err(|_|"No se pudo comprobar el archivo.".to_string())??;
                    api.create_board_sound(&guild,&name,volume,&emoji,bytes).await
                } else if delete {
                    api.delete_board_sound(&guild,&id).await
                } else {
                    api.edit_board_sound(&guild,&id,&name,volume,&emoji).await
                };
                response.map(|_|Value::Null).map_err(|e|e.to_string())
            };
            tokio::select!{biased;
                _=cancel.cancelled()=>Ok(Value::Null),
                result=tokio::time::timeout(Duration::from_secs(25),operation)=>Ok(wrapped(
                    result.unwrap_or_else(|_|Err("No se recibió confirmación. Recarga el catálogo antes de reintentar.".into()))))
            }
        });
        Ok(())
    }
    fn publish_board(&mut self) {
        let permissions = self.board_permissions();
        let rights = self.board_management();
        let mut items = self.voice_lifecycle.board.items.clone();
        for item in &mut items {
            item["manageable"] = json!(self.manageable(item, rights));
            if let Some(raw) = item.as_object_mut() {
                raw.remove("creator");
            }
        }
        let board = &mut self.voice_lifecycle.board;
        board.management = rights;
        board.permissions = Some(permissions);
        let volume = board.volume(&self.data);
        let data = json!({
            "channel_id":self.voice_channel,"instance":self.voice_attempt.to_string(),
            "guild_id":self.voice_guild,"source":board.source,"items":items,
            "can_create":rights.0,"managing":board.managing,
            "loading":board.loading,"sending":board.sending,
            "error":board.error,"status":board.status,"volume":volume,
            "can_send":permissions.0,"can_external":permissions.1
        });
        self.data("soundboard", data);
    }
    pub(in crate::controller) fn board_sync(&mut self) {
        if self.voice_lifecycle.board.playing
            && (!self.board_audible() || self.media_transport_suspended())
        {
            self.voice_lifecycle.board.stop();
        }
        if let Some(old) = self.voice_lifecycle.board.permissions {
            let current = self.board_permissions();
            let rights = self.board_management();
            if current != old || self.voice_lifecycle.board.management != rights {
                let board = &mut self.voice_lifecycle.board;
                if board.managing && board.management != rights {
                    board.manage_cancel.cancel();
                    board.managing = false;
                    board.error =
                        "El permiso cambió. Recarga el catálogo para comprobar el resultado."
                            .into();
                }
                if board.sending && (!current.0 || (old.1 && !current.1)) {
                    board.send_cancel.cancel();
                    board.sending = false;
                    board.error =
                        "Cambiaron los permisos o la conexión. No se repetirá el envío.".into();
                }
                self.publish_board();
            }
        }
    }
    fn board_reply(&self, kind: &str, request: u64) -> UiAction {
        let mut done = UiAction::id("__voice-data", kind);
        done.channel_id = self.voice_channel.clone();
        done.extra = self.voice_attempt.to_string();
        done.text = request.to_string();
        done
    }
    fn board_current(&self, a: &UiAction) -> bool {
        !self.voice_channel.is_empty()
            && a.channel_id == self.voice_channel
            && a.extra.parse::<u64>() == Ok(self.voice_attempt)
    }
    pub(super) fn board_action(&mut self, a: &UiAction) {
        if !self.board_current(a) {
            return;
        }
        let result = self.board_action_checked(a);
        if let Err(error) = result {
            if a.kind == "soundboard-open" {
                let board = &mut self.voice_lifecycle.board;
                board.load_cancel.cancel();
                board.items.clear();
                board.loading = false;
                board.source = a.id.clone();
            }
            self.voice_lifecycle.board.error = error;
        }
        self.publish_board();
    }
    fn board_action_checked(&mut self, a: &UiAction) -> Result<(), String> {
        let board = &mut self.voice_lifecycle.board;
        board.error.clear();
        board.status.clear();
        match a.kind.as_str() {
            "soundboard-stop" => {
                if board.preview {
                    board.stop();
                }
                return Ok(());
            }
            "soundboard-volume" => {
                let volume =
                    a.id.parse::<u8>()
                        .map_err(|_| "Volumen no válido.")?
                        .min(100);
                board.volume = Some(volume);
                board.stop();
                return storage::save_json(
                    &self.data.join("soundboard.json"),
                    &json!({"volume":volume}),
                )
                .map_err(|_| "El volumen se aplicó solo a esta llamada.".into());
            }
            _ => {}
        }
        if !self.state.voice_connected || self.media_transport_suspended() {
            return Err("Espera a que se restablezca la conexión de voz.".into());
        }
        let api = self.api()?;
        if matches!(
            a.kind.as_str(),
            "soundboard-create" | "soundboard-edit" | "soundboard-delete"
        ) {
            return self.manage_board(a, api);
        }
        if a.kind == "soundboard-open" {
            let source = if a.id == self.voice_guild {
                String::new()
            } else {
                a.id.clone()
            };
            if !source.is_empty() && !self.state.guilds.iter().any(|g| g.id == source) {
                return Err("Este servidor ya no está disponible.".into());
            }
            let guild = if source.is_empty() {
                self.voice_guild.clone()
            } else {
                source.clone()
            };
            let board = &mut self.voice_lifecycle.board;
            board.load_cancel.cancel();
            board.load_cancel = CancellationToken::new();
            let cancel = board.load_cancel.clone();
            board.request += 1;
            board.loading = true;
            board.source = source;
            board.items.clear();
            let request = board.request;
            let done = self.board_reply("soundboard-loaded", request);
            self.launch(done,None,async move{
                let fetch=async{
                    let mut items=Vec::new();
                    let mut errors=Vec::new();
                    for id in ["",guild.as_str()].into_iter().take(if guild.is_empty(){1}else{2}){
                        match tokio::time::timeout(Duration::from_secs(10),api.soundboard_sounds(id)).await {
                            Ok(Ok(list))=>catalog(&mut items,&list,id),
                            _=>errors.push(if id.is_empty(){"No se pudieron cargar los sonidos de Discord."}else{"No se pudieron cargar los sonidos del servidor."}),
                        }
                    }
                    json!({"items":items,"error":errors.join(" ")})
                };
                tokio::select!{ biased; _=cancel.cancelled()=>Ok(Value::Null), data=fetch=>Ok(data) }
            });
            return Ok(());
        }
        let board = &self.voice_lifecycle.board;
        let item = board
            .items
            .iter()
            .find(|v| v["id"] == a.id && v["available"] == true)
            .ok_or("Selecciona un sonido disponible del catálogo actual.")?;
        if a.kind == "soundboard-preview" {
            if !self.board_audible() {
                return Err("Activa el audio para escuchar la vista previa.".into());
            }
            let volume = item["volume"].as_f64().unwrap_or(1.) as f32;
            if self.voice_lifecycle.board.volume(&self.data) == 0 {
                return Err("Sube el volumen del panel para escuchar la vista previa.".into());
            }
            self.play_board(&a.id, volume, true);
            return Ok(());
        }
        if a.kind != "soundboard-send" {
            return Err("Acción no válida.".into());
        }
        let origin = s(item, "guild_id");
        let external = !origin.is_empty() && origin != self.voice_guild;
        let (send, other) = self.board_permissions();
        if !send || (external && (!other || !self.state.guilds.iter().any(|g| g.id == origin))) {
            return Err(
                "Comprueba la conexión, los permisos del canal y si estás ensordecido.".into(),
            );
        }
        if board.sending
            || board
                .last_send
                .as_ref()
                .is_some_and(|(id, at)| *id == a.id && at.elapsed() < Duration::from_secs(3))
        {
            return Err("Espera unos segundos antes de repetir el sonido.".into());
        }
        let done = self.board_reply("soundboard-sent", board.send_number + 1);
        let channel = self.voice_channel.clone();
        let sound = a.id.clone();
        let board = &mut self.voice_lifecycle.board;
        board.sending = true;
        board.send_number += 1;
        board.last_send = Some((sound.clone(), Instant::now()));
        board.send_cancel = CancellationToken::new();
        let cancel = board.send_cancel.clone();
        self.launch(done,None,async move{
            let send=api.send_soundboard_sound(&channel,&sound,if external{&origin}else{""});
            let result=tokio::select!{biased;
                _=cancel.cancelled()=>return Ok(Value::Null),
                result=tokio::time::timeout(Duration::from_secs(5),send)=>match result{
                    Ok(reply)=>reply.map_err(|e|e.to_string()),
                    Err(_)=>Err("Discord no confirmó el envío. No se repetirá automáticamente.".into()),
                }
            };
            Ok(wrapped(result))
        });
        Ok(())
    }

    fn play_board(&mut self, id: &str, volume: f32, preview: bool) {
        let board = &mut self.voice_lifecycle.board;
        let gain = volume.clamp(0., 1.) * f32::from(board.volume(&self.data)) / 100.;
        if gain <= 0. {
            return;
        }
        board.preview = preview;
        board.playing = true;
        board.playback += 1;
        let playback = board.playback;
        let play = board.player.play(id, gain);
        let done = self.board_reply("soundboard-played", playback);
        self.launch(done, None, async move {
            Ok(wrapped(play.await.map(|_| Value::Null)))
        });
    }

    pub(super) fn board_effect(&mut self, v: &Value) {
        if !self.board_audible()
            || self.media_transport_suspended()
            || s(v, "channel_id") != self.voice_channel
            || s(v, "guild_id") != self.voice_guild
        {
            return;
        }
        let Some(id) = sound_id(&v["sound_id"]) else {
            return;
        };
        let board = &mut self.voice_lifecycle.board;
        if board
            .last_effect
            .is_some_and(|at| at.elapsed() < Duration::from_millis(120))
        {
            return;
        }
        board.last_effect = Some(Instant::now());
        self.play_board(&id, v["sound_volume"].as_f64().unwrap_or(1.) as f32, false);
    }

    pub(super) fn board_complete(&mut self, a: &UiAction, value: Value) {
        if !self.board_current(a) || value.is_null() {
            return;
        }
        let board = &mut self.voice_lifecycle.board;
        match a.id.as_str() {
            "soundboard-loaded" if board.loading && a.text == board.request.to_string() => {
                board.loading = false;
                board.items = value["items"].as_array().cloned().unwrap_or_default();
                board.error = s(&value, "error");
            }
            "soundboard-managed" if board.managing && a.text == board.change_number.to_string() => {
                board.managing = false;
                match unwrapped(&value) {
                    Ok(_) => {
                        if board.source.is_empty() {
                            let reload = UiAction::new("soundboard-open");
                            if let Err(e) = self.board_action_checked(&reload) {
                                self.voice_lifecycle.board.error = e;
                            }
                        }
                        self.voice_lifecycle.board.status =
                            "Cambios guardados en el servidor.".into();
                    }
                    Err(e) => board.error = e,
                }
            }
            "soundboard-sent" if board.sending && a.text == board.send_number.to_string() => {
                board.sending = false;
                match unwrapped(&value) {
                    Ok(_) => board.status = "Sonido enviado".into(),
                    Err(error) => board.error = error,
                }
            }
            "soundboard-played" if a.text == board.playback.to_string() => {
                board.playing = false;
                let preview = std::mem::take(&mut board.preview);
                if !preview && board.permissions.is_none() {
                    return;
                }
                if let Err(error) = unwrapped(&value) {
                    board.error = error;
                } else {
                    return;
                }
            }
            _ => return,
        }
        self.publish_board();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn own_and_managed_sounds_require_distinct_rights_and_exact_guild() {
        let (mut c, _) = Controller::test_fixture();
        c.state.current_user = Some(Person {
            id: "100".into(),
            ..Default::default()
        });
        c.voice_guild = "500".into();
        c.voice_channel = "200".into();
        c.state.voice_connected = true;
        c.state.selected_guild_id = "500".into();
        c.channels
            .insert("200".into(), json!({"id":"200","type":2,"guild_id":"500"}));
        for (flags, own, others) in [
            (0, false, false),
            (1u64 << 43, true, false),
            (1u64 << 30, true, true),
        ] {
            c.guild_acl = Some(GuildAccess::from_values(
                &json!({"id":"500","roles":[{"id":"500","permissions":(flags|1024).to_string()}]}),
                &json!({}),
                "100",
            ));
            let rights = c.board_management();
            assert_eq!(
                c.manageable(&json!({"guild_id":"500","creator":"100"}), rights),
                own
            );
            assert_eq!(
                c.manageable(&json!({"guild_id":"500","creator":"101"}), rights),
                others
            );
            assert!(!c.manageable(&json!({"guild_id":"600","creator":"100"}), rights));
            assert!(!c.manageable(&json!({"guild_id":"","creator":"100"}), rights));
        }
    }
    #[tokio::test]
    async fn board_ignores_stale_results_wrong_channels_and_deafened_effects() {
        let (mut c, _) = Controller::test_fixture();
        c.voice_channel = "20".into();
        c.voice_attempt = 8;
        c.state.voice_connected = true;
        c.voice_lifecycle.board.loading = true;
        c.voice_lifecycle.board.request = 2;
        let mut old = c.board_reply("soundboard-loaded", 1);
        c.board_complete(&old, json!({"items":[{}]}));
        old.text = "2".into();
        old.extra = "7".into();
        c.board_complete(&old, json!({"items":[{}]}));
        assert!(c.voice_lifecycle.board.items.is_empty() && c.voice_lifecycle.board.loading);
        c.board_effect(&json!({"channel_id":"19","sound_id":1}));
        c.board_effect(&json!({"channel_id":"20","guild_id":"5","sound_id":1}));
        c.board_effect(&json!({"channel_id":"20","emoji":{"name":"test"}}));
        c.state.self_deaf = true;
        c.board_effect(&json!({"channel_id":"20","sound_id":1}));
        assert!(c.voice_lifecycle.board.last_effect.is_none());
        let cancel = c.voice_lifecycle.board.send_cancel.clone();
        c.stop_voice().await;
        assert!(cancel.is_cancelled() && !c.voice_lifecycle.board.loading);
    }
    #[test]
    fn catalog_accepts_numeric_defaults_but_never_reassigns_another_guild() {
        let mut items = vec![];
        catalog(
            &mut items,
            &json!([{"sound_id":1,"name":"Duck"},{"sound_id":"1","name":"Duplicate"},
            {"sound_id":"0","name":"Bad"},{"sound_id":"../2","name":"Bad"}]),
            "",
        );
        catalog(
            &mut items,
            &json!([{"sound_id":"99","name":"Other","guild_id":"600"},
            {"sound_id":"42","name":"Test","available":false,"volume":3.0}]),
            "500",
        );
        assert_eq!(items.len(), 2);
        assert_eq!(items[0]["id"], "1");
        assert_eq!(items[1]["guild_id"], "500");
        assert_eq!(items[1]["available"], false);
        assert_eq!(items[1]["volume"], 1.);
    }
}
