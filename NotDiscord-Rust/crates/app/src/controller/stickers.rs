use super::*;
use notdiscord_core::stickers::{self as catalog, GuildCatalogue, StickerChoice};
use serde::{Deserialize, Serialize};

const MAX_UNCONFIRMED: usize = 16;
const CATALOGUE_VALIDITY: Duration = Duration::from_secs(120);
const CHECK_INTERVAL: Duration = Duration::from_secs(30);
const UNKNOWN: &str = "Discord aún no confirmó el envío. Puedes comprobarlo en este chat.";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Scope {
    pub owner: String,
    pub generation: u64,
    pub channel: String,
    pub opening: String,
}

impl Scope {
    pub fn matches(&self, state: &AppSnapshot) -> bool {
        state.signed_in
            && state.notification_generation == self.generation
            && state
                .current_user
                .as_ref()
                .is_some_and(|user| user.id == self.owner)
            && state.view == "chat"
            && state.selected_channel_id == self.channel
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Destination {
    nav: u64,
    guild: String,
    can_send_official: bool,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Sources {
    pub guild: Vec<StickerChoice>,
    pub official: Vec<StickerChoice>,
    pub external: Vec<StickerChoice>,
    pub warning: String,
}

impl Sources {
    pub(crate) fn iter(&self) -> impl Iterator<Item = &StickerChoice> {
        self.guild
            .iter()
            .chain(&self.official)
            .chain(&self.external)
    }

    fn contains_sendable(&self, id: &str) -> bool {
        self.guild
            .iter()
            .chain(&self.official)
            .any(|choice| choice.sticker.id == id && choice.sendable)
    }

    fn drop_ambiguous_ids(&mut self) {
        let mut seen = HashSet::new();
        let mut duplicates = HashSet::new();
        for choice in self.iter() {
            let id = &choice.sticker.id;
            if !seen.insert(id) {
                duplicates.insert(id.clone());
            }
        }
        let unique = |choice: &StickerChoice| !duplicates.contains(&choice.sticker.id);
        self.guild.retain(unique);
        self.official.retain(unique);
        self.external.retain(unique);
    }
}

struct Read {
    scope: Scope,
    destination: Destination,
    invalidated: bool,
}

struct Selection {
    scope: Scope,
    destination: Destination,
    sources: Sources,
    at: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Sending,
    Unknown,
    Checking,
}

struct Pending {
    scope: Scope,
    sticker: String,
    nonce: String,
    phase: Phase,
    check_after: Option<Instant>,
}

impl Pending {
    fn matches(&self, message: &ChatMessage) -> bool {
        parsing::valid_id(&message.id)
            && self.nonce == message.nonce
            && self.scope.owner == message.author.id
            && self.scope.channel == message.channel_id
            && message.stickers.len() == 1
            && message.stickers[0].id == self.sticker
    }
}

#[derive(Default)]
pub(super) struct State {
    observer: Option<Scope>,
    read: Option<Read>,
    selection: Option<Selection>,
    pending: Vec<Pending>,
    used_openings: VecDeque<String>,
    observed_guilds: HashMap<String, Vec<StickerChoice>>,
}

async fn read_sources(api: Api, destination: Destination) -> Sources {
    let mut result = Sources::default();
    let mut warnings = Vec::new();
    if !destination.guild.is_empty() {
        let route = format!("guilds/{}/stickers", destination.guild);
        match api.get_once_bounded(&route, catalog::CATALOGUE_BYTES).await {
            Ok(value) => match catalog::guild_choices(&value, &destination.guild) {
                Ok(stickers) => result.guild = stickers,
                Err(error) => warnings.push(error.to_owned()),
            },
            Err(error) => warnings.push(format!("Stickers del servidor: {error}")),
        }
    }
    match api
        .get_once_bounded("sticker-packs", catalog::OFFICIAL_CATALOGUE_BYTES)
        .await
    {
        Ok(value) => match catalog::official_choices(&value, destination.can_send_official) {
            Ok(stickers) => result.official = stickers,
            Err(error) => warnings.push(error.to_owned()),
        },
        Err(error) => warnings.push(format!("Packs de Discord: {error}")),
    }
    result.warning = warnings.join("\n");
    result
}

impl Controller {
    pub(super) fn seed_sticker_guilds(&mut self, value: Option<Value>) {
        self.invalidate_sticker_catalogue(None);
        self.stickers.observed_guilds.clear();
        let entries = value
            .and_then(|value| serde_json::from_value::<Vec<GuildCatalogue>>(value).ok())
            .unwrap_or_default();
        for entry in entries {
            self.store_observed_stickers(&entry.id, entry.choices);
        }
    }

    fn store_observed_stickers(&mut self, id: &str, choices: Vec<StickerChoice>) {
        let guilds = &mut self.stickers.observed_guilds;
        guilds.remove(id);
        let used: usize = guilds.values().map(Vec::len).sum();
        if parsing::valid_id(id)
            && !choices.is_empty()
            && choices.len() <= catalog::MAX_OBSERVED_GUILD_STICKERS.saturating_sub(used)
        {
            guilds.insert(id.to_owned(), choices);
        }
    }

    pub(super) fn observe_sticker_catalogue(&mut self, id: &str, source: &Value) {
        let choices = catalog::guild_choices(source, id).unwrap_or_default();
        self.store_observed_stickers(id, choices);
        self.invalidate_observed_stickers(id);
    }

    pub(super) fn forget_sticker_catalogue(&mut self, id: &str) {
        self.stickers.observed_guilds.remove(id);
        self.invalidate_observed_stickers(id);
    }

    fn invalidate_observed_stickers(&mut self, id: &str) {
        let visible_source_changed = self.stickers.selection.as_ref().is_some_and(|selection| {
            selection.destination.guild != id
                && self.state.guilds.iter().any(|guild| guild.id == id)
        });
        self.invalidate_sticker_catalogue((!visible_source_changed).then_some(id));
    }

    fn observed_stickers(&self, current_guild: &str) -> Vec<StickerChoice> {
        self.state
            .guilds
            .iter()
            .filter(|guild| guild.id != current_guild)
            .filter_map(|guild| {
                self.stickers
                    .observed_guilds
                    .get(&guild.id)
                    .map(|choices| (guild, choices))
            })
            .flat_map(|(guild, choices)| {
                let name: String = guild.name.chars().take(64).collect();
                choices.iter().cloned().map(move |mut choice| {
                    choice.pack = name.clone();
                    choice.sendable = false;
                    choice
                })
            })
            .take(catalog::MAX_OBSERVED_GUILD_STICKERS)
            .collect()
    }

    fn sticker_destination(&self, scope: &Scope) -> Result<Destination, String> {
        if !scope.matches(&self.state) || self.state.demo || self.state.busy {
            return Err("El chat cambió o aún se está cargando.".into());
        }
        if self.transport_suspended() {
            return Err(super::connection::OFFLINE.into());
        }
        self.require("send")?;
        let guild = &self.state.selected_guild_id;
        let external = if guild.is_empty() {
            if !self
                .state
                .direct_messages
                .iter()
                .any(|item| item.id == scope.channel)
                || !matches!(self.state.selected_channel_kind.as_str(), "dm" | "group")
            {
                return Err("No se pudo confirmar la conversación.".into());
            }
            true
        } else {
            let acl = self
                .guild_acl
                .as_ref()
                .filter(|acl| acl.guild_id == *guild && acl.user_id == scope.owner)
                .ok_or("No se pudieron confirmar los permisos del servidor.")?;
            let channel = self
                .channels
                .get(&scope.channel)
                .filter(|channel| {
                    matches!(
                        channel["type"].as_i64(),
                        Some(0 | 2 | 5 | 10 | 11 | 12 | 13)
                    )
                })
                .ok_or("No se pudo confirmar el canal de texto.")?;
            let parent = self.channels.get(&s(channel, "parent_id"));
            if !parsing::valid_id(guild)
                || !acl.evaluate(channel, parent).allows("send")
                || !self.state.guilds.iter().any(|item| item.id == *guild)
            {
                return Err("No se pudieron confirmar los permisos de escritura.".into());
            }
            acl.can_use_external_stickers(channel, parent)
        };
        self.api()?
            .safety()
            .check()
            .map_err(|error| error.to_string())?;
        Ok(Destination {
            nav: self.nav,
            guild: guild.clone(),
            can_send_official: catalog::official_packs_allowed(
                self.state.upload_limit.premium_type,
                external,
            ),
        })
    }

    fn sticker_reply(&self, scope: &Scope, phase: &str, message: &str) {
        if self.stickers.observer.as_ref() == Some(scope) && scope.matches(&self.state) {
            self.data(
                "sticker-picker",
                json!({"scope":scope,"phase":phase,"message":message}),
            );
        }
    }

    fn sticker_channel_reply(&self, attempt: &Scope, phase: &str, message: &str) {
        if let Some(observer) = self.stickers.observer.as_ref().filter(|observer| {
            observer.owner == attempt.owner
                && observer.generation == attempt.generation
                && observer.channel == attempt.channel
        }) {
            self.sticker_reply(observer, phase, message);
        }
    }

    pub(super) fn sticker_action(&mut self, action: UiAction) -> Result<(), String> {
        let scope: Scope = serde_json::from_str(&action.extra)
            .map_err(|_| "Selector de stickers sin contexto.")?;
        if scope.channel != action.channel_id
            || !parsing::valid_id(&scope.channel)
            || scope.opening.len() != 32
            || !scope.opening.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("El contexto del selector de stickers no es válido.".into());
        }
        if action.kind == "sticker-close" {
            if self.stickers.observer.as_ref() == Some(&scope) {
                self.stickers.observer = None;
                self.stickers.selection = None;
            }
            return Ok(());
        }
        if !scope.matches(&self.state) {
            return Ok(());
        }
        if action.kind == "sticker-catalogue" {
            if self.stickers.observer.as_ref() == Some(&scope)
                || self.stickers.used_openings.contains(&scope.opening)
            {
                return Ok(());
            }
            self.stickers.observer = Some(scope.clone());
            self.stickers.selection = None;
        } else if self.stickers.observer.as_ref() != Some(&scope) {
            return Ok(());
        }
        let destination = match self.sticker_destination(&scope) {
            Ok(destination) => destination,
            Err(error) => {
                self.sticker_reply(
                    &scope,
                    if action.kind == "sticker-check" {
                        "unknown"
                    } else {
                        "reload"
                    },
                    &error,
                );
                return Ok(());
            }
        };
        if let Some(index) = self
            .stickers
            .pending
            .iter()
            .position(|pending| pending.scope.channel == scope.channel)
        {
            let pending = &self.stickers.pending[index];
            match pending.phase {
                Phase::Sending => self.sticker_reply(&scope, "sending", "Enviando sticker…"),
                Phase::Checking => {
                    self.sticker_reply(&scope, "checking", "Comprobando los mensajes recientes…")
                }
                Phase::Unknown if action.kind == "sticker-check" => {
                    self.check_sticker_attempt(&scope, index)?
                }
                Phase::Unknown => self.sticker_reply(&scope, "unknown", UNKNOWN),
            }
            return Ok(());
        }
        match action.kind.as_str() {
            "sticker-catalogue" => self.request_sticker_catalogue(scope, destination)?,
            "sticker-send" => self.send_sticker(&scope, destination, &action.id)?,
            "sticker-check" => {
                self.sticker_reply(&scope, "reload", "El envío anterior ya se resolvió.")
            }
            _ => {}
        }
        Ok(())
    }

    fn request_sticker_catalogue(
        &mut self,
        scope: Scope,
        destination: Destination,
    ) -> Result<(), String> {
        if self.stickers.read.is_some() {
            self.sticker_reply(
                &scope,
                "reload",
                "Espera a que termine la consulta anterior y vuelve a cargar.",
            );
            return Ok(());
        }
        let api = self.api()?;
        let action = UiAction::id("__sticker-catalogue", &scope.opening);
        self.stickers.read = Some(Read {
            scope,
            destination: destination.clone(),
            invalidated: false,
        });
        self.launch(action, None, async move {
            serde_json::to_value(read_sources(api, destination).await)
                .map_err(|error| error.to_string())
        });
        Ok(())
    }

    pub(super) fn complete_sticker_catalogue(&mut self, action: &UiAction, value: Option<Value>) {
        if self
            .stickers
            .read
            .as_ref()
            .is_none_or(|read| read.scope.opening != action.id)
        {
            return;
        }
        let Some(read) = self.stickers.read.take() else {
            return;
        };
        if self.stickers.observer.as_ref() != Some(&read.scope) {
            return;
        }
        if read.invalidated
            || self.sticker_destination(&read.scope).as_ref() != Ok(&read.destination)
        {
            self.sticker_reply(
                &read.scope,
                "reload",
                "El catálogo o los permisos cambiaron. Vuelve a cargar.",
            );
            return;
        }
        let Some(mut sources) =
            value.and_then(|value| serde_json::from_value::<Sources>(value).ok())
        else {
            self.sticker_reply(&read.scope, "reload", "No se pudo cargar el catálogo.");
            return;
        };
        sources.external = self.observed_stickers(&read.destination.guild);
        sources.drop_ambiguous_ids();
        let recents = self
            .picker
            .as_ref()
            .map(|picker| &picker.data.sticker_recent);
        self.data(
            "sticker-picker",
            json!({"scope":read.scope,"phase":"ready","sources":sources,"recents":recents}),
        );
        self.stickers.selection = Some(Selection {
            scope: read.scope,
            destination: read.destination,
            sources,
            at: Instant::now(),
        });
    }

    pub(super) fn invalidate_sticker_catalogue(&mut self, guild: Option<&str>) {
        let affected =
            |destination: &Destination| guild.is_none_or(|guild| destination.guild == guild);
        if let Some(read) = self
            .stickers
            .read
            .as_mut()
            .filter(|read| affected(&read.destination))
        {
            read.invalidated = true;
        }
        if self
            .stickers
            .selection
            .as_ref()
            .is_some_and(|selection| affected(&selection.destination))
            && let Some(selection) = self.stickers.selection.take()
        {
            self.sticker_reply(
                &selection.scope,
                "reload",
                "Cambió el catálogo de stickers. Vuelve a cargar.",
            );
        }
    }

    fn send_sticker(
        &mut self,
        scope: &Scope,
        destination: Destination,
        id: &str,
    ) -> Result<(), String> {
        let authorized = self.stickers.selection.as_ref().is_some_and(|selection| {
            selection.scope == *scope
                && selection.destination == destination
                && selection.at.elapsed() < CATALOGUE_VALIDITY
                && selection.sources.contains_sendable(id)
        });
        if !authorized {
            self.sticker_reply(
                scope,
                "reload",
                "Este sticker ya no está confirmado para el chat. Vuelve a cargar.",
            );
            return Ok(());
        }
        if self.stickers.pending.len() >= MAX_UNCONFIRMED {
            self.sticker_reply(
                scope,
                "reload",
                "Hay demasiados envíos sin confirmar. Comprueba alguno antes de continuar.",
            );
            return Ok(());
        }
        let nonce = scope.opening[..24].to_owned();
        let api = self.api()?;
        let channel = scope.channel.clone();
        let sticker = id.to_owned();
        // A selection is single-use even if HTTP acknowledges before a duplicate
        // UI action is serviced. This same nonce remains bound to the attempt.
        self.stickers.selection = None;
        self.stickers.used_openings.push_back(scope.opening.clone());
        if self.stickers.used_openings.len() > 128 {
            self.stickers.used_openings.pop_front();
        }
        self.stickers.pending.push(Pending {
            scope: scope.clone(),
            sticker: sticker.clone(),
            nonce: nonce.clone(),
            phase: Phase::Sending,
            check_after: None,
        });
        let action = UiAction::id("__sticker-sent", &scope.opening);
        self.launch(action, None, async move {
            Ok(api
                .send_sticker(&channel, &sticker, &nonce)
                .await
                .unwrap_or_else(|error| json!({"sendError":outgoing::failure(&error)})))
        });
        Ok(())
    }

    pub(super) fn observe_sticker_send(&mut self, message: &ChatMessage) {
        if let Some(index) = self
            .stickers
            .pending
            .iter()
            .position(|entry| entry.matches(message))
        {
            self.confirm_sticker(index);
        }
    }

    fn confirm_sticker(&mut self, index: usize) {
        let attempt = self.stickers.pending.swap_remove(index);
        let error = self
            .picker
            .as_mut()
            .and_then(|picker| picker.recent_sticker(&attempt.sticker).err());
        self.publish();
        self.flush_snapshot(true);
        if let Some(error) = error {
            self.sticker_channel_reply(
                &attempt.scope,
                "sent",
                "Sticker enviado. No se pudo guardar en Recientes.",
            );
            self.error(format!(
                "No se pudo guardar el historial de stickers: {error}"
            ));
        } else {
            self.sticker_channel_reply(&attempt.scope, "sent", "Sticker enviado.");
        }
    }

    pub(super) fn complete_sticker_send(&mut self, action: &UiAction, value: Option<&Value>) {
        let Some(index) = self
            .stickers
            .pending
            .iter()
            .position(|attempt| attempt.scope.opening == action.id)
        else {
            return;
        };
        let attempt = &self.stickers.pending[index];
        if let Some(message) = value
            .map(parsing::message)
            .filter(|message| attempt.matches(message))
        {
            self.store_sent(message);
            self.confirm_sticker(index);
        } else if let Some(failure) = value.and_then(|value| value.get("sendError"))
            && s(failure, "class") != "unknown"
        {
            let attempt = self.stickers.pending.swap_remove(index);
            self.sticker_channel_reply(&attempt.scope, "reload", &s(failure, "message"));
        } else {
            self.stickers.pending[index].phase = Phase::Unknown;
            let scope = self.stickers.pending[index].scope.clone();
            self.sticker_channel_reply(&scope, "unknown", UNKNOWN);
        }
    }

    fn check_sticker_attempt(&mut self, scope: &Scope, index: usize) -> Result<(), String> {
        if self.stickers.pending[index]
            .check_after
            .is_some_and(|next| Instant::now() < next)
        {
            self.sticker_reply(scope, "unknown", "Espera 30 segundos entre comprobaciones.");
            return Ok(());
        }
        if let Err(error) = self.require("history") {
            self.sticker_reply(scope, "unknown", &error);
            return Ok(());
        }
        let api = self.api()?;
        let attempt = &mut self.stickers.pending[index];
        attempt.phase = Phase::Checking;
        attempt.check_after = Some(Instant::now() + CHECK_INTERVAL);
        let action = UiAction::id("__sticker-check", &attempt.scope.opening);
        let route = format!("channels/{}/messages?limit=20", scope.channel);
        self.launch(action, None, async move {
            api.get_once_bounded(&route, 2 * 1024 * 1024)
                .await
                .map_err(|error| error.to_string())
        });
        Ok(())
    }

    pub(super) fn complete_sticker_check(&mut self, action: &UiAction, value: Option<&Value>) {
        let Some(index) = self
            .stickers
            .pending
            .iter()
            .position(|attempt| attempt.scope.opening == action.id)
        else {
            return;
        };
        let attempt = &self.stickers.pending[index];
        if let Some(message) = value
            .into_iter()
            .flat_map(items)
            .map(parsing::message)
            .find(|message| attempt.matches(message))
        {
            self.store_sent(message);
            self.confirm_sticker(index);
            return;
        }
        self.stickers.pending[index].phase = Phase::Unknown;
        let scope = self.stickers.pending[index].scope.clone();
        self.sticker_channel_reply(
            &scope,
            "unknown",
            if value.is_some() {
                "El envío sigue sin confirmar. No aparece entre los últimos 20 mensajes."
            } else {
                "Falló la consulta de mensajes recientes. El envío sigue sin confirmar."
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Controller, std::sync::mpsc::Receiver<UiUpdate>, Scope) {
        let (mut controller, updates) = Controller::test_fixture();
        controller.state.current_user = Some(Person {
            id: "1".into(),
            ..Default::default()
        });
        controller.state.signed_in = true;
        controller.state.view = "chat".into();
        controller.state.selected_channel_id = "10".into();
        controller.state.channel_access = ChannelAccess::private();
        controller.picker = Some(PickerHistory::new(&controller.data, "1"));
        let scope = Scope {
            owner: "1".into(),
            generation: controller.state.notification_generation,
            channel: "10".into(),
            opening: "0123456789abcdef0123456789abcdef".into(),
        };
        controller.stickers.observer = Some(scope.clone());
        (controller, updates, scope)
    }

    fn pending(scope: &Scope) -> Pending {
        Pending {
            scope: scope.clone(),
            sticker: "20".into(),
            nonce: scope.opening[..24].into(),
            phase: Phase::Sending,
            check_after: None,
        }
    }

    fn incoming(scope: &Scope) -> Value {
        json!({"channel_id":scope.channel,"id":"41","author":{"id":scope.owner},
            "nonce":&scope.opening[..24],"sticker_items":[{"id":"20","name":"Saludos","format_type":1}]})
    }

    fn sent_count(updates: &std::sync::mpsc::Receiver<UiUpdate>) -> usize {
        updates.try_iter().filter(|update| {
            matches!(update, UiUpdate::Data(kind, value) if kind == "sticker-picker" && value["phase"] == "sent")
        }).count()
    }

    #[tokio::test]
    async fn http_and_gateway_confirm_once_in_either_order() {
        for http_first in [false, true] {
            let (mut controller, updates, scope) = fixture();
            controller.stickers.pending.push(pending(&scope));
            let message = incoming(&scope);
            let done = UiAction::id("__sticker-sent", &scope.opening);
            if http_first {
                controller.complete_sticker_send(&done, Some(&message));
                controller.observe_own_send(&message);
            } else {
                controller.observe_own_send(&message);
                controller
                    .complete_sticker_send(&done, Some(&json!({"sendError":{"class":"unknown"}})));
            }
            assert!(controller.stickers.pending.is_empty());
            assert_eq!(sent_count(&updates), 1);
            assert_eq!(
                controller.picker.as_ref().unwrap().data.sticker_recent,
                ["20"]
            );
        }
    }

    #[tokio::test]
    async fn mismatched_ack_is_unknown_and_only_a_matching_read_confirms() {
        let (mut controller, updates, scope) = fixture();
        controller.stickers.pending.push(pending(&scope));
        let mut message = incoming(&scope);
        message["channel_id"] = json!("11");
        let done = UiAction::id("__sticker-sent", &scope.opening);
        controller.complete_sticker_send(&done, Some(&message));
        assert!(controller.stickers.pending[0].phase == Phase::Unknown);
        message["channel_id"] = json!("10");
        message["sticker_items"][0]["id"] = json!("21");
        controller.observe_own_send(&message);
        assert!(controller.stickers.pending[0].phase == Phase::Unknown);
        let read = UiAction::id("__sticker-check", &scope.opening);
        controller.complete_sticker_check(&read, Some(&json!([message])));
        assert_eq!(sent_count(&updates), 0);
        controller.complete_sticker_check(&read, Some(&json!([incoming(&scope)])));
        assert_eq!(sent_count(&updates), 1);
        assert!(controller.stickers.pending.is_empty());
    }

    #[tokio::test]
    async fn deletion_and_changed_navigation_retire_the_read_before_it_can_grant_selection() {
        let (mut controller, _, scope) = fixture();
        let destination = Destination {
            nav: controller.nav,
            guild: "50".into(),
            can_send_official: false,
        };
        controller.stickers.read = Some(Read {
            scope: scope.clone(),
            destination,
            invalidated: false,
        });
        controller
            .dispatch(
                "GUILD_STICKERS_UPDATE",
                json!({"guild_id":"50","stickers":[]}),
            )
            .await
            .unwrap();
        assert!(controller.stickers.read.as_ref().unwrap().invalidated);
        controller.state.selected_channel_id = "11".into();
        let reply = UiAction::id("__sticker-catalogue", &scope.opening);
        controller.complete_sticker_catalogue(&reply, Some(json!(Sources::default())));
        assert!(controller.stickers.selection.is_none());
        assert!(controller.stickers.read.is_none());
        assert!(controller.sticker_destination(&scope).is_err());
    }

    #[tokio::test]
    async fn other_servers_are_read_only_and_removed_when_the_guild_leaves() {
        let (mut controller, _, _) = fixture();
        controller.state.guilds = vec![NavItem {
            id: "50".into(),
            name: "Servidor de pruebas".into(),
            ..Default::default()
        }];
        let stickers = json!([{"id":"41","name":"Hi","type":2,"format_type":1,"available":true}]);
        for id in ["50", "51"] {
            controller
                .dispatch(
                    "GUILD_STICKERS_UPDATE",
                    json!({"guild_id":id,"stickers":stickers}),
                )
                .await
                .unwrap();
        }
        let mut sources = Sources {
            external: controller.observed_stickers("60"),
            ..Default::default()
        };
        assert_eq!(sources.external.len(), 1);
        assert_eq!(sources.external[0].pack, "Servidor de pruebas");
        assert!(!sources.external[0].sendable);
        assert!(!sources.contains_sendable("41"));
        assert!(controller.observed_stickers("50").is_empty());

        sources.guild = catalog::guild_choices(&stickers, "60").unwrap();
        assert!(sources.contains_sendable("41"));
        sources.drop_ambiguous_ids();
        assert_eq!(sources.iter().count(), 0);

        controller
            .dispatch("GUILD_DELETE", json!({"id":"50"}))
            .await
            .unwrap();
        assert!(controller.observed_stickers("60").is_empty());
        assert!(!controller.stickers.observed_guilds.contains_key("50"));
    }

    #[test]
    fn replaying_a_consumed_opening_cannot_start_a_new_catalogue_or_send() {
        let (mut controller, updates, scope) = fixture();
        controller.stickers.observer = None;
        controller
            .stickers
            .used_openings
            .push_back(scope.opening.clone());
        for kind in ["sticker-catalogue", "sticker-send"] {
            controller
                .sticker_action(UiAction {
                    kind: kind.into(),
                    channel_id: scope.channel.clone(),
                    id: "20".into(),
                    extra: serde_json::to_string(&scope).unwrap(),
                    ..Default::default()
                })
                .unwrap();
        }
        assert!(controller.stickers.observer.is_none());
        assert!(controller.stickers.read.is_none() && controller.stickers.pending.is_empty());
        assert_eq!(updates.try_iter().count(), 0);
    }
}
