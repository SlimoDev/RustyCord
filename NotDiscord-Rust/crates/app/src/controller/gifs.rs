//! Bounded catalog work and the sole per-account picker-history writer.
use super::*;
use crate::pickers::{CatalogRequest, GifPage};

#[derive(Default)]
pub(super) struct GifState {
    cache: VecDeque<Cached>,
    job: Option<Job>,
    queued: VecDeque<CatalogRequest>,
    removals: HashSet<String>,
    revision: u64,
    favorite_epoch: u64,
}
struct Cached {
    mode: String,
    query: String,
    limit: usize,
    at: Instant,
    page: GifPage,
    bytes: usize,
}
struct Job {
    id: String,
    endpoint: String,
    request: CatalogRequest,
    watchers: Vec<CatalogRequest>,
    started: Instant,
    favorite_epoch: u64,
}
impl GifState {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.cache.is_empty() && self.job.is_none() && self.queued.is_empty()
    }
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
    fn cancel_opening(&mut self, opening: &str) {
        self.queued.retain(|request| request.opening != opening);
        if let Some(job) = &mut self.job {
            job.watchers.retain(|request| request.opening != opening);
        }
    }
    fn invalidate_favorites(&mut self) {
        self.cache.retain(|entry| entry.mode != "favorites");
        self.favorite_epoch = self.favorite_epoch.wrapping_add(1);
    }
    fn cached(&mut self, request: &CatalogRequest) -> Option<GifPage> {
        self.cache
            .retain(|entry| entry.at.elapsed() < Duration::from_secs(60));
        let index = self.cache.iter().position(|entry| {
            entry.mode == request.mode
                && entry.query == request.query
                && entry.limit >= request.limit
        })?;
        let entry = self.cache.remove(index)?;
        let mut page = entry.page.clone();
        if matches!(request.mode.as_str(), "trending" | "search") {
            page.has_more |= page.items.len() > request.limit;
            page.items.truncate(request.limit);
        }
        self.cache.push_back(entry);
        Some(page)
    }
    fn insert(&mut self, request: &CatalogRequest, page: GifPage) {
        let bytes = serde_json::to_vec(&page).map_or(usize::MAX, |value| value.len());
        if bytes > 1024 * 1024 {
            return;
        }
        self.cache.retain(|entry| {
            entry.mode != request.mode
                || entry.query != request.query
                || entry.limit != request.limit
        });
        self.cache.push_back(Cached {
            mode: request.mode.clone(),
            query: request.query.clone(),
            limit: request.limit,
            at: Instant::now(),
            page,
            bytes,
        });
        while self.cache.len() > 8
            || self.cache.iter().map(|entry| entry.bytes).sum::<usize>() > 4 * 1024 * 1024
        {
            self.cache.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canceling_a_picker_removes_observers_without_releasing_the_active_read() {
        let old = CatalogRequest { opening: "old".into(), ..Default::default() };
        let retained = CatalogRequest { opening: "other".into(), ..Default::default() };
        let mut state = GifState {
            job: Some(Job {
                id: "read".into(),
                endpoint: "gifs/trending-gifs".into(),
                request: old.clone(),
                watchers: vec![old.clone(), retained.clone()],
                started: Instant::now(),
                favorite_epoch: 0,
            }),
            queued: VecDeque::from([old, retained.clone()]),
            ..Default::default()
        };
        state.cancel_opening("old");
        assert_eq!(state.queued, VecDeque::from([retained.clone()]));
        assert_eq!(state.job.as_ref().unwrap().watchers, vec![retained]);
        state.cancel_opening("other");
        assert!(state.queued.is_empty());
        assert!(state.job.as_ref().unwrap().watchers.is_empty());
    }

    #[test]
    fn a_cached_favorites_read_keeps_all_confirmed_results() {
        let mut state = GifState::default();
        let request = CatalogRequest { mode: "favorites".into(), limit: 96, ..Default::default() };
        state.insert(&request, GifPage {
            items: vec![pickers::GifItem::default(); 120],
            ..Default::default()
        });
        let cached = state.cached(&request).unwrap();
        assert_eq!(cached.items.len(), 120);
        assert!(!cached.has_more);
    }
}

impl Controller {
    fn gif_scope(&self, value: &Value) -> bool {
        s(value, "owner") == self.me()
            && value["generation"].as_u64() == Some(self.state.notification_generation)
    }
    pub(super) fn gif_reply(&self, request: &CatalogRequest, page: Option<GifPage>, error: &str) {
        self.gif_reply_metrics(request, page, error, Value::Null);
    }
    fn gif_reply_metrics(
        &self,
        request: &CatalogRequest,
        page: Option<GifPage>,
        error: &str,
        metrics: Value,
    ) {
        self.data(
            "gif-catalog",
            json!({"stamp":request,"page":page,"error":error,"metrics":metrics}),
        );
    }
    pub(super) fn gif_catalog_action(&mut self, action: UiAction) -> Result<(), String> {
        let request: CatalogRequest =
            serde_json::from_str(&action.extra).map_err(|_| "Consulta GIF sin correlación")?;
        let scope = serde_json::to_value(&request).unwrap_or_default();
        if !self.gif_scope(&scope) {
            return Ok(());
        }
        if uuid::Uuid::parse_str(&request.opening).is_err()
            || uuid::Uuid::parse_str(&request.request).is_err()
            || request.query != action.text
            || !(1..=96).contains(&request.limit)
        {
            return Err("Consulta GIF inválida".into());
        }
        let endpoint = pickers::endpoint(&request.mode, &request.query, request.limit)?;
        self.gif_state.cancel_opening(&request.opening);
        if action.id == "refresh-links" && request.mode == "favorites"
            && !self.transport_suspended() && self.gif_state.removals.is_empty()
        {
            // Keep coalescing active requests and don't invalidate pending changes.
            self.gif_state.cache.retain(|entry| entry.mode != "favorites");
        }
        if self.reply_gif_if_available(&request) {
            return Ok(());
        }
        if let Some(job) = &mut self.gif_state.job
            && job.endpoint == endpoint
            && job.request.limit == request.limit
            && (request.mode != "favorites" || job.favorite_epoch == self.gif_state.favorite_epoch)
            && job.watchers.len() < 8
        {
            job.watchers.push(request);
            return Ok(());
        }
        if self.gif_state.queued.len() >= 8 {
            self.gif_reply(&request, None, "Hay demasiadas consultas GIF pendientes. Reintenta.");
            return Ok(());
        }
        self.gif_state.queued.push_back(request);
        self.start_next_gif_catalog();
        Ok(())
    }
    fn reply_gif_if_available(&mut self, request: &CatalogRequest) -> bool {
        if request.mode == "favorites" && !self.gif_state.removals.is_empty() {
            self.gif_reply(request, None, "Se está confirmando un cambio de favoritos. Reintenta al terminar.");
            return true;
        }
        if let Some(page) = self.gif_state.cached(request) {
            let metrics = json!({"cache_hit":true,"coalesced_job":false,"job_elapsed_ms":0,"items":page.items.len(),"estimated_cache_bytes":self.gif_state.cache.iter().map(|entry|entry.bytes).sum::<usize>()});
            self.gif_reply_metrics(request, Some(page), "", metrics);
            return true;
        }
        if self.transport_suspended() {
            self.gif_reply(request, None, super::connection::OFFLINE);
            return true;
        }
        false
    }
    fn start_next_gif_catalog(&mut self) {
        while self.gif_state.job.is_none() {
            let Some(request) = self.gif_state.queued.pop_front() else { return };
            if request.owner != self.me()
                || request.generation != self.state.notification_generation
                || self.reply_gif_if_available(&request)
            {
                continue;
            }
            let endpoint = match pickers::endpoint(&request.mode, &request.query, request.limit) {
                Ok(endpoint) => endpoint,
                Err(error) => {
                    self.gif_reply(&request, None, &error);
                    continue;
                }
            };
            let api = match self.api() {
                Ok(api) => api,
                Err(error) => {
                    self.gif_reply(&request, None, &error);
                    continue;
                }
            };
            let id = uuid::Uuid::new_v4().to_string();
            let action = UiAction {
                kind: "__gifs".into(),
                id: id.clone(),
                ..Default::default()
            };
            self.gif_state.job = Some(Job {
                id,
                endpoint: endpoint.clone(),
                request: request.clone(),
                watchers: vec![request],
                started: Instant::now(),
                favorite_epoch: self.gif_state.favorite_epoch,
            });
            // Changing views discards delivery to the previous observer. It
            // does not free the request slot before the active read finishes.
            self.launch(action, None, async move {
                Ok(match api.get_once(&endpoint).await {
                    Ok(value) => json!({"result":value}),
                    Err(error) => json!({"error":error.to_string()}),
                })
            });
        }
    }
    pub(super) fn cancel_gif_catalog(&mut self, extra: &str) {
        let value: Value = serde_json::from_str(extra).unwrap_or_default();
        if self.gif_scope(&value) {
            self.gif_state.cancel_opening(&s(&value, "opening"));
        }
    }
    pub(super) fn complete_gif_catalog(
        &mut self,
        action: &UiAction,
        value: &Value,
    ) -> Result<(), String> {
        if self.gif_state.job.as_ref().is_none_or(|job| job.id != action.id) {
            return Ok(());
        }
        let job = self.gif_state.job.take().unwrap();
        self.deliver_gif_catalog(job, value);
        self.start_next_gif_catalog();
        Ok(())
    }
    fn deliver_gif_catalog(&mut self, job: Job, envelope: &Value) {
        let request = &job.request;
        if request.owner != self.me() || request.generation != self.state.notification_generation {
            return;
        }
        let error = s(envelope, "error");
        let page = if !error.is_empty() {
            Err(error)
        } else if request.mode == "favorites" && job.favorite_epoch != self.gif_state.favorite_epoch {
            Err("Los guardados cambiaron durante la carga. Puedes reintentar.".into())
        } else {
            pickers::parse(&envelope["result"], &request.mode, request.limit)
        };
        let page = match page {
            Ok(page) => page,
            Err(error) => {
                for request in job.watchers {
                    self.gif_reply(&request, None, &error);
                }
                return;
            }
        };
        if request.mode == "favorites" {
            self.reconcile_picker_favorites(&s(&envelope["result"], "settings"));
            self.data("gif-favorites-update",json!({"owner":self.me(),"generation":self.state.notification_generation,"page":page}));
        }
        self.gif_state.insert(request, page.clone());
        let metrics = json!({"cache_hit":false,"coalesced_job":job.watchers.len()>1,"job_elapsed_ms":job.started.elapsed().as_millis().min(u64::MAX as u128)as u64,"items":page.items.len(),"estimated_cache_bytes":self.gif_state.cache.iter().map(|entry|entry.bytes).sum::<usize>()});
        for request in job.watchers {
            self.gif_reply_metrics(&request, Some(page.clone()), "", metrics.clone());
        }
    }
    pub(super) fn gif_failed(&mut self, action: &UiAction) {
        if action.kind == "__gifs" {
            let _ = self.complete_gif_catalog(
                action,
                &json!({"error":"No se pudo cargar el catálogo. Puedes reintentar."}),
            );
        } else if action.kind == "__gif-remote-remove" {
            self.gif_state.removals.remove(&action.id);
            self.data("gif-favorite-result",json!({"owner":self.me(),"generation":self.state.notification_generation,"url":action.id,"operation":serde_json::from_str::<Value>(&action.extra).unwrap_or_default()["operation"],"confirmed":false,"error":"No se confirmó la eliminación. Se consultará de nuevo antes de otra escritura."}));
        }
    }
    pub(super) fn publish_picker_history(&mut self) {
        self.gif_state.revision = self.gif_state.revision.wrapping_add(1);
        if let Some(history) = &self.picker {
            self.data("picker-history",json!({"owner":self.me(),"generation":self.state.notification_generation,"revision":self.gif_state.revision,"history":history.data}));
        }
    }
    pub(super) fn picker_history_action(&mut self, action: UiAction) -> Result<(), String> {
        let extra: Value = serde_json::from_str(&action.extra).unwrap_or_default();
        if !self.gif_scope(&extra) {
            return Ok(());
        }
        let history = self.picker.as_mut().ok_or("Historial no disponible")?;
        if let Some(error) = history.load_error() {
            return Err(format!(
                "El historial local se conserva sin modificar: {error}"
            ));
        }
        match action.kind.as_str() {
            "picker-history" => (),
            "picker-recent" => {
                let value = serde_json::from_value(extra["value"].clone())
                    .map_err(|_| "Elemento no válido")?;
                history.recent(value, extra["gif"].as_bool().unwrap_or(false))?;
            }
            "picker-favorite" => {
                let value = serde_json::from_value(extra["value"].clone())
                    .map_err(|_| "Elemento no válido")?;
                history.set_favorite(
                    value,
                    extra["saved"]
                        .as_bool()
                        .ok_or("Falta la intención de guardado")?,
                )?;
            }
            "picker-import" => {
                let values = serde_json::from_value(extra["values"].clone())
                    .map_err(|_| "Importación no válida")?;
                history.import_values(values)?;
            }
            _ => return Err("Operación de historial inválida".into()),
        }
        self.publish_picker_history();
        Ok(())
    }
    fn reconcile_picker_favorites(&mut self, encoded: &str) {
        if let Some(history) = &mut self.picker
            && history.data.gif_remote_removals.iter().any(|entry| {
                !entry.confirmed
                    || history
                        .data
                        .gif_favorites
                        .iter()
                        .any(|value| value.descriptor().matches_url(&entry.url))
            })
        {
            if let Err(error) = history.reconcile_remote(encoded) {
                self.error(format!(
                    "La lectura de Discord se confirmó; limpieza local pendiente: {error}"
                ));
            }
            self.publish_picker_history();
        }
    }
    pub(super) fn remove_remote_gif(&mut self, mut action: UiAction) -> Result<(), String> {
        let extra: Value = serde_json::from_str(&action.extra).unwrap_or_default();
        if !self.gif_scope(&extra) {
            return Ok(());
        }
        if uuid::Uuid::parse_str(&s(&extra, "operation")).is_err() {
            return Err("La intención de favorito no tiene una identidad válida".into());
        }
        if !pickers::safe_link(&action.id) || action.id.len() > 4096 {
            return Err("Favorito GIF inválido".into());
        }
        if !self.gif_state.removals.is_empty() {
            return Err("Espera a que termine la conciliación del favorito anterior".into());
        }
        if self.transport_suspended() {
            return Err(super::connection::OFFLINE.into());
        }
        let api = self.api()?;
        self.picker
            .as_mut()
            .ok_or("Historial no disponible")?
            .prepare_remote_removal(&action.id)?;
        self.gif_state.invalidate_favorites();
        self.gif_state.removals.insert(action.id.clone());
        let url = action.id.clone();
        action.kind = "__gif-remote-remove".into();
        self.launch(action,None,async move{
            let before=api.get("users/@me/settings-proto/2").await.map_err(|error|error.to_string())?;
            let patch=pickers::favorites_wire::remove(&s(&before,"settings"),&url)?;
            let mut out_of_date=false;
            if patch.changed {
                match api.request(Method::PATCH,"users/@me/settings-proto/2",Some(json!({"settings":patch.encoded,"required_data_version":patch.data_version}))).await{
                    Ok(value)=>out_of_date=value["out_of_date"].as_bool().unwrap_or(false),
                    // Stop here: the journal survives, and only an explicit
                    // check may read again. A PATCH is never repeated.
                    Err(_)=>return Ok(json!({"uncertain":true})),
                }
            }
            let after=api.get("users/@me/settings-proto/2").await.map_err(|error|error.to_string())?;
            let encoded=after.get("settings").and_then(Value::as_str).ok_or("Discord no entregó un estado canónico de guardados")?;
            let confirmed=!pickers::favorites_wire::contains(encoded,&url)?;
            Ok(json!({"canonical":after,"confirmed":confirmed,"conflict":out_of_date}))
        });
        Ok(())
    }
    pub(super) fn complete_remote_gif(
        &mut self,
        action: &UiAction,
        value: &Value,
    ) -> Result<(), String> {
        self.gif_state.removals.remove(&action.id);
        self.gif_state.invalidate_favorites();
        if value["uncertain"].as_bool() == Some(true) {
            self.data("gif-favorite-result",json!({"owner":self.me(),"generation":self.state.notification_generation,"url":action.id,"operation":serde_json::from_str::<Value>(&action.extra).unwrap_or_default()["operation"],"confirmed":false,"uncertain":true,"error":"No se pudo confirmar si Discord lo quitó. Usa «Comprobar estado» antes de volver a intentarlo."}));
            return Ok(());
        }
        let page = pickers::parse(&value["canonical"], "favorites", 96)?;
        self.reconcile_picker_favorites(&s(&value["canonical"], "settings"));
        self.data(
            "gif-favorites-update",
            json!({"owner":self.me(),"generation":self.state.notification_generation,"page":page}),
        );
        let confirmed = value["confirmed"].as_bool().unwrap_or(false);
        let error = if confirmed {
            ""
        } else if value["conflict"].as_bool() == Some(true) {
            "Discord informó un conflicto. Se conservó el estado canónico; vuelve a decidir si quieres eliminarlo."
        } else {
            "No se confirmó la eliminación en Discord. Se conservó el favorito; reintentar comenzará con otra lectura."
        };
        self.data("gif-favorite-result",json!({"owner":self.me(),"generation":self.state.notification_generation,"url":action.id,"operation":serde_json::from_str::<Value>(&action.extra).unwrap_or_default()["operation"],"confirmed":confirmed,"error":error}));
        Ok(())
    }
    pub(super) fn gif_settings_update(&mut self, value: &Value) {
        if i(&value["settings"], "type") != 2 {
            return;
        }
        self.gif_state.invalidate_favorites();
        let encoded = s(&value["settings"], "proto");
        if encoded.is_empty() {
            return;
        }
        if b(value, "partial") && !pickers::favorites_wire::has_favorites(&encoded).unwrap_or(false)
        {
            return;
        }
        if let Ok(page) = pickers::parse(&json!({"settings":encoded}), "favorites", 96) {
            self.reconcile_picker_favorites(&encoded);
            self.data("gif-favorites-update",json!({"owner":self.me(),"generation":self.state.notification_generation,"page":page}));
        }
    }
}
