//! Resolves provider pages without confusing their poster with their animation.
//! The shared HTTP client never contains a Discord token or browser cookies.
use super::*;
use notdiscord_core::parsing::{animation_rendition, gif_page, gif_video_rendition,
    opaque_discord_attachment, provider_animation_sources};
#[path = "gif_playback.rs"]
mod playback;
pub(super) use playback::play;

const PAGE_BYTES: u64 = 2 * 1024 * 1024;
#[derive(Default, Clone)]
struct Sources {
    poster: Option<String>,
    animation: Option<String>,
    video_only: bool,
    extra: Vec<String>,
}
#[derive(Default)]
struct Entry {
    sources: Sources,
    checked: Option<Instant>,
    error: Option<String>,
    failed_rendition: Option<String>,
    // Keep the advertised URLs even after a failure. A page can be blocked
    // independently of its CDN. The preferred rendition must have decoded.
    advertised: Vec<String>,
    preferred: Option<String>,
    pending: bool,
}
#[derive(Default)]
struct Cache {
    entries: Mutex<HashMap<String, Entry>>,
    changed: Condvar,
}
static CACHE: OnceLock<Cache> = OnceLock::new();
fn cache() -> &'static Cache {
    CACHE.get_or_init(Cache::default)
}
#[derive(Clone, Copy)]
pub(super) enum Want {
    Poster,
    Animation,
}
impl Sources {
    fn choose(&self, want: Want) -> Option<String> {
        match want {
            Want::Animation => self.animation.clone(),
            Want::Poster => self.poster.as_ref().or(self.animation.as_ref()).cloned(),
        }
    }
}
pub(super) fn clear_session() {
    cache().entries.lock().unwrap_or_else(|e| e.into_inner()).clear();
    cache().changed.notify_all();
}
pub fn known_animation(url: &str) -> Option<String> {
    let entries = cache().entries.lock().unwrap_or_else(|e| e.into_inner());
    let entry = entries.get(url)?;
    entry.preferred.as_ref().filter(|s| animation_rendition(s))
        .or(entry.sources.animation.as_ref()).cloned()
}
pub fn remember_source(page: &str, media: &str) -> bool {
    remember_variants(page, media, &[], &[], "")
}
pub fn remember_variants(page: &str, media: &str, alternatives: &[String], videos: &[String], poster: &str) -> bool {
    if !gif_page(page) && !(allowed(page) && (animation_rendition(page) || opaque_discord_attachment(page))) {
        return false;
    }
    let mut advertised = Vec::<String>::new();
    let mut add = |url: &str, video: bool| {
        if !url.is_empty() && allowed(url)
            && (if video { gif_video_rendition(url) } else { animation_rendition(url) })
            && !advertised.iter().any(|old| old == url) {
            advertised.push(url.to_owned());
        }
    };
    add(media, false);
    for rendition in alternatives.iter().take(3) { add(rendition, false); }
    for video in videos.iter().take(2) { add(video, true); }
    // A thumbnail with an animated file format is only a candidate. A
    // single-frame response can never become a successful playback.
    let declared = animation_rendition(media).then_some(media);
    add(poster, false);
    if advertised.is_empty() || (advertised.len() == 1 && advertised[0] == page) {
        return false;
    }
    let mut entries = cache()
        .entries
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if entries.len() >= 128 && !entries.contains_key(page) {
        if let Some(old) = entries
            .iter()
            .filter(|(_, entry)| !entry.pending)
            .min_by_key(|(_, entry)| entry.checked)
            .map(|(key, _)| key.clone())
        {
            entries.remove(&old);
        } else {
            return false;
        }
    }
    let entry = entries.entry(page.into()).or_default();
    if advertised.iter().all(|url| entry.advertised.contains(url))
        && declared.is_none_or(|url| entry.sources.animation.as_deref() == Some(url)
            || entry.failed_rendition.as_deref() == Some(url)) {
        return false;
    }
    // A later view may only have a poster. Keep the alternatives previously
    // supplied for the same item, within the original per-item bound.
    for old in &entry.advertised {
        if advertised.len() == 7 { break; }
        if !advertised.contains(old) { advertised.push(old.clone()); }
    }
    if let Some(primary) = declared.filter(|url| entry.failed_rendition.as_deref() != Some(*url)) {
        entry.sources.animation = Some(primary.into());
    }
    if entry.preferred.as_ref().is_some_and(|url| !advertised.contains(url)) {
        entry.preferred = None;
    }
    entry.advertised = advertised;
    entry.checked = Some(Instant::now());
    entry.error = None;
    cache().changed.notify_all();
    true
}
/// Used by explicit retry, without deleting a usable poster or a known rendition.
pub(super) fn retry(page: &str) {
    let mut entries = cache()
        .entries
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(entry) = entries.get_mut(page) {
        if entry.error.take().is_some() {
            entry.checked = None;
        }
    }
}
pub(super) fn invalidate(page: &str, source: &str, error: &str) {
    let mut entries = cache()
        .entries
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if let Some(entry) = entries.get_mut(page) {
        if entry.preferred.as_deref() == Some(source) {
            entry.preferred = None;
        }
        if entry.sources.animation.as_deref() == Some(source) {
            entry.sources.animation = None;
            entry.failed_rendition = Some(source.into());
            entry.error = Some(error.into());
        }
        if entry.sources.poster.as_deref() == Some(source) {
            entry.sources.poster = None;
        }
    }
}
/// Once the gallery has already tried a CDN URL, a provider page must not
/// redirect the same preview request back to that cached dead rendition.
pub(in crate::ui) fn forget_expired_posters(page: &str, stale: &[&str]) {
    let mut entries = cache().entries.lock().unwrap_or_else(|e| e.into_inner());
    let Some(entry) = entries.get_mut(page) else { return; };
    if entry.sources.poster.as_deref().is_some_and(|s| stale.contains(&s)) {
        entry.sources.poster = None;
    }
    if entry.sources.animation.as_deref().is_some_and(|s| stale.contains(&s)) {
        entry.failed_rendition = entry.sources.animation.take();
    }
    if entry.preferred.as_deref().is_some_and(|s| stale.contains(&s)) {
        entry.preferred = None;
    }
}
pub fn resolved_url(value: &str) -> Option<String> {
    if allowed(value) {
        Some(value.into())
    } else {
        resolve(value, Want::Animation, || false).ok()
    }
}
pub(super) fn resolve(
    value: &str,
    want: Want,
    cancelled: impl Fn() -> bool,
) -> Result<String, String> {
    if allowed(value) {
        return if matches!(want, Want::Poster) || animation_rendition(value)
            || notdiscord_core::parsing::opaque_discord_attachment(value)
        {
            Ok(value.into())
        } else {
            Err("El enlace no contiene una animación GIF o WebP compatible; MP4/WebM no se envían al decodificador de GIF.".into())
        };
    }
    if !notdiscord_core::parsing::gif_page(value) {
        return Err("Origen multimedia no permitido o no disponible.".into());
    }
    let cache = cache();
    loop {
        if cancelled() {
            return Err("Carga de animación cancelada.".into());
        }
        let mut entries = cache
            .entries
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if entries.len() >= 128 && !entries.contains_key(value) {
            if let Some(old) = entries
                .iter()
                .filter(|(_, entry)| !entry.pending)
                .min_by_key(|(_, entry)| entry.checked)
                .map(|(key, _)| key.clone())
            {
                entries.remove(&old);
            } else {
                return Err("Hay demasiadas páginas GIF pendientes; vuelve a intentarlo cuando termine una carga.".into());
            }
        }
        let entry = entries.entry(value.into()).or_default();
        if let Some(source) = entry.sources.choose(want) {
            return Ok(source);
        }
        if let Some(error) = &entry.error {
            return Err(error.clone());
        }
        if entry.pending {
            drop(
                cache
                    .changed
                    .wait_timeout(entries, Duration::from_millis(100)),
            );
            continue;
        }
        entry.pending = true;
        drop(entries);
        break;
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        read_page(value, &cancelled)
    }))
    .unwrap_or_else(|_| {
        Err("No se pudo leer el origen de la animación. Puedes reintentar.".into())
    });
    let mut entries = cache
        .entries
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if cancelled() {
        if let Some(entry) = entries.get_mut(value) { entry.pending = false; }
        cache.changed.notify_all();
        return Err("Carga de animación cancelada.".into());
    }
    let entry = entries.entry(value.into()).or_default();
    entry.pending = false;
    entry.checked = Some(Instant::now());
    match result {
        Ok(sources) => {
            if entry.sources.animation.is_none() {
                entry.sources.animation = sources.animation;
            }
            if entry.sources.poster.is_none() {
                entry.sources.poster = sources.poster;
            }
            entry.sources.video_only = sources.video_only;
            entry.sources.extra = sources.extra;
            entry.error=entry.sources.animation.is_none().then(||if entry.sources.video_only{
                "El proveedor solo publicó vídeo. No hay una versión GIF o WebP disponible.".into()
            }else{"La página no publicó una animación compatible. Puedes abrir el original.".into()});
        }
        Err(error) => entry.error = Some(error),
    }
    let output = entry.sources.choose(want).ok_or_else(|| {
        entry
            .error
            .clone()
            .unwrap_or_else(|| "El proveedor no entregó una imagen compatible.".into())
    });
    // Keep the existing bounded session cache; concurrent waiters only refer to
    // entries that are pending and are never evicted while resolving.
    if entries.len() > 128 {
        if let Some(old) = entries
            .iter()
            .filter(|(key, entry)| key.as_str() != value && !entry.pending)
            .min_by_key(|(_, entry)| entry.checked)
            .map(|(key, _)| key.clone())
        {
            entries.remove(&old);
        }
    }
    cache.changed.notify_all();
    output
}
/// Redirects are followed explicitly so each target is revalidated before any
/// request. No arbitrary host, HTTP downgrade, credentials or unbounded loop.
pub(super) fn provider_error(status: reqwest::StatusCode) -> Option<String> {
    (!status.is_success()).then(|| {
        let code = status.as_u16();
        match code {
            401|403=>format!("El proveedor rechazó la carga (HTTP {code}). Reintenta o abre el original."),
            404|410=>format!("El proveedor devolvió HTTP {code}: el enlace multimedia puede haber caducado. Puedes reintentar o abrir el original."),
            429=>"El proveedor limitó las consultas multimedia (HTTP 429). Espera antes de reintentar.".into(),
            _=>format!("El proveedor multimedia devolvió HTTP {code}. Puedes reintentar."),
        }
    })
}

pub(super) fn follow(
    value: &str,
    cancelled: &impl Fn() -> bool,
) -> Result<reqwest::blocking::Response, String> {
    let client = client().ok_or("No se pudo preparar la conexión multimedia.")?;
    let mut current = value.to_owned();
    for _ in 0..=4 {
        if cancelled() {
            return Err("Carga multimedia cancelada.".into());
        }
        if !admission::cdn_ready() { return Err("Descarga aplazada: sigue vigente la espera indicada por el servidor.".into()); }
        if !allowed(&current) && !notdiscord_core::parsing::gif_page(&current) {
            return Err("El proveedor redirigió a un origen no permitido.".into());
        }
        let response = client.get(&current).send().map_err(|error| {
            if error.is_timeout() {
                "La consulta multimedia tardó demasiado. Puedes reintentar.".to_owned()
            } else {
                "No se pudo conectar con el proveedor multimedia.".into()
            }
        })?;
        if response.status().is_redirection() {
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or("El proveedor devolvió una redirección sin destino.")?;
            current = url::Url::parse(&current)
                .ok()
                .and_then(|base| base.join(next).ok())
                .map(String::from)
                .ok_or("El proveedor devolvió una redirección no válida.")?;
            continue;
        }
        if response.status().as_u16()==429 { admission::rate_limited(response.headers()); }
        return Ok(response);
    }
    Err("El proveedor superó el límite de redirecciones multimedia.".into())
}
fn read_page(page: &str, cancelled: &impl Fn() -> bool) -> Result<Sources, String> {
    let response = follow(page, cancelled)?;
    if let Some(error) = provider_error(response.status()) { return Err(error); }
    if allowed(response.url().as_str()) && animation_rendition(response.url().as_str()) {
        return Ok(Sources {
            animation: Some(response.url().to_string()),
            ..Default::default()
        });
    }
    let length = response.content_length();
    let page = response.url().as_str().to_owned();
    let bytes = response_bytes_cancellable(response, length, PAGE_BYTES, cancelled)?;
    if cancelled() {
        return Err("Carga de animación cancelada.".into());
    }
    Ok(from_html(&String::from_utf8_lossy(&bytes), &page))
}
fn unescape(value: &str) -> String {
    value
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("\\/", "/")
        .replace("\\u002F", "/")
        .replace("\\u002f", "/")
        .replace("\\u0026", "&")
}
fn from_html(html: &str, page: &str) -> Sources {
    let mut sources = Sources::default();
    // Parse meta attributes independent of attribute order. An og:image is only
    // a poster; KLIPY documents preview GIFs as single-frame images.
    let meta = regex::Regex::new(r"(?is)<meta\b[^>]{0,8192}>").unwrap();
    let attr =
        regex::Regex::new(r#"(?is)\b(property|name|content)\s*=\s*["']([^"']*)["']"#).unwrap();
    for tag in meta.find_iter(html).take(64) {
        let mut key = String::new();
        let mut content = String::new();
        for field in attr.captures_iter(tag.as_str()) {
            if field[1].eq_ignore_ascii_case("content") {
                content = unescape(&field[2]);
            } else {
                key = field[2].to_ascii_lowercase();
            }
        }
        if !allowed(&content) {
            continue;
        }
        match key.as_str() {
            "og:image" | "og:image:url" | "twitter:image" if !notdiscord_core::parsing::explicit_video(&content) => {
                if sources.poster.is_none() {
                    sources.poster = Some(content);
                }
            }
            "og:video" | "og:video:url" | "og:video:secure_url" | "twitter:player:stream" => {
                if animation_rendition(&content) {
                    sources.animation.get_or_insert(content);
                } else if notdiscord_core::parsing::explicit_video(&content) {
                    sources.video_only = true;
                    if gif_video_rendition(&content) && sources.extra.len() < 2 && !sources.extra.contains(&content) {
                        sources.extra.push(content);
                    }
                }
            }
            _ => {}
        }
    }
    let scripts = regex::Regex::new(r"(?is)<script\b([^>]{0,8192})>(.*?)</script\s*>").unwrap();
    for script in scripts.captures_iter(html).take(128) {
        let attributes = script[1].to_ascii_lowercase();
        let text = script[2].trim();
        if text.len() > PAGE_BYTES as usize {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
            let mut budget = 4096;
            find_page_media(
                &value,
                page,
                attributes.contains("ld+json") || page.is_empty(),
                0,
                &mut budget,
                &mut sources,
            );
        }
    }
    sources
}
fn find_page_media(
    value: &serde_json::Value,
    page: &str,
    main_entity: bool,
    depth: u8,
    budget: &mut usize,
    sources: &mut Sources,
) {
    if depth > 16 || *budget == 0 {
        return;
    }
    *budget -= 1;
    match value {
        serde_json::Value::Object(object) => {
            let slug = url::Url::parse(page)
                .ok()
                .and_then(|url| {
                    url.path_segments()
                        .and_then(|mut parts| parts.next_back())
                        .map(str::to_owned)
                })
                .unwrap_or_default();
            let matches = object
                .get("slug")
                .and_then(|v| v.as_str())
                .is_some_and(|s| s == slug)
                || ["itemurl", "url", "@id"]
                    .iter()
                    .filter_map(|key| object.get(*key).and_then(|v| v.as_str()))
                    .any(|url| notdiscord_core::parsing::same_media_resource(url, page));
            let content = object.get("contentUrl").and_then(|v| v.as_str());
            if matches || main_entity {
                for source in provider_animation_sources(value) {
                    if sources.animation.is_none() {
                        sources.animation = Some(source);
                    } else if sources.extra.len() < 5 && sources.animation.as_ref() != Some(&source)
                        && !sources.extra.contains(&source) {
                        sources.extra.push(source);
                    }
                }
                if content.is_some_and(|url| allowed(url) && notdiscord_core::parsing::explicit_video(url)) {
                    sources.video_only = true;
                    if let Some(url) = content.filter(|url| gif_video_rendition(url) && sources.extra.len() < 5
                        && !sources.extra.iter().any(|s| s == url)) {
                        sources.extra.push(url.into());
                    }
                }
            }
            for (key, child) in object {
                let lower = key.to_ascii_lowercase();
                if lower.contains("preview")
                    || lower.contains("thumbnail")
                    || lower.ends_with("_still")
                {
                    continue;
                }
                if matches!(
                    lower.as_str(),
                    "related"
                        | "recommendations"
                        | "related_items"
                        | "suggestions"
                        | "itemlistelement"
                ) {
                    continue;
                }
                find_page_media(
                    child,
                    page,
                    main_entity || matches,
                    depth + 1,
                    budget,
                    sources,
                );
            }
        }
        serde_json::Value::Array(values) => {
            for child in values.iter().take(128) {
                find_page_media(child, page, main_entity, depth + 1, budget, sources);
            }
        }
        _ => {}
    }
}
#[cfg(test)]
pub(super) fn media_from_html(html: &str) -> Option<String> {
    from_html(html, "").animation
}
