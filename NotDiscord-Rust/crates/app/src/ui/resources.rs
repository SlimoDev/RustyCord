use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions, Vec2};
use image::AnimationDecoder;
#[path = "avatar_cache.rs"]
mod avatar_cache;
#[path = "image_spool.rs"]
mod image_spool;
#[path = "resources/custom_animation.rs"]
mod custom_animation;
#[path = "resources/sticker_lottie.rs"]
mod sticker_lottie;
const STICKER_PREVIEW_SUFFIX: &str = "\tsticker-preview";
#[path = "resources/admission.rs"]
mod admission;
pub(super) fn cdn_ready() -> bool { admission::cdn_ready() }
pub(super) fn cdn_rate_limited(headers: &reqwest::header::HeaderMap) { admission::rate_limited(headers); }
#[path = "resources/gif_source.rs"]
mod gif_source;
#[path = "resources/gif_video.rs"]
mod gif_video;
#[path = "resources/gif_body.rs"]
mod gif_body;
#[path = "resources/webp_animation.rs"]
mod webp_animation;
#[path = "resources/animation_clock.rs"]
mod animation_clock;
pub use gif_source::{known_animation, remember_source, remember_variants, resolved_url};
pub(super) use gif_source::forget_expired_posters;
#[cfg(test)]
use gif_source::media_from_html;
#[path = "resources/deleted_preview.rs"]
mod deleted_preview;
use avatar_cache::AvatarCache;
use image_spool::{DecodeGate, DecodePermit, EncodedSpool};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
const BUDGET: usize = 8 * 1024 * 1024;
pub(super) const GIF_PLAYBACK_DISABLED: &str =
    "Activa «Permitir animaciones GIF y emojis personalizados» en Apariencia.";
const MAX_TEXTURES: usize = 256;
const AVATAR_SIDE: u32 = 384;
const MAX_AVATAR_USERS: usize = 512;
const MAX_ENCODED: u64 = super::media_limit::MAX_BYTES;
#[cfg(test)]
#[path = "resources/p2_offline_soak.rs"]
mod p2_offline_soak;
#[cfg(test)]
#[path = "resources/p2_emoji_cold.rs"]
mod p2_emoji_cold;
type Pixels = (u32, u32, Vec<u8>);
type PictureResult = Result<Pixels, String>;
type AnimationFrames = Vec<(u32, u32, Vec<u8>, Duration)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GifSurface {
    Chat,
    Picker,
    PickerHover,
    Viewer,
}

impl GifSurface {
    fn frame_size(self, width: u32, height: u32, count: usize) -> (u32, u32) {
        let (max_width, max_height, budget) = match self {
            Self::Chat => (360., 220., BUDGET),
            Self::Picker => (192., 192., BUDGET),
            Self::PickerHover => (192., 192., BUDGET / 4),
            Self::Viewer => (f64::INFINITY, f64::INFINITY, BUDGET),
        };
        let (width, height) = (f64::from(width), f64::from(height));
        let scale = (budget as f64 / (4. * width * height * count as f64))
            .sqrt()
            .min(1.)
            .min(max_width / width)
            .min(max_height / height);
        (((width * scale) as u32).max(1), ((height * scale) as u32).max(1))
    }
}

struct GifIntent {
    url: String,
    surface: GifSurface,
    start_after: Instant,
}
/// The validated source canvas is independent of the bounded playback bitmap.
/// Keeping it outside each frame adds no per-frame image allocation.
#[derive(Debug, Default)]
struct DecodedAnimation {
    canvas: (u32, u32),
    frames: AnimationFrames,
}
#[cfg(test)]
impl std::ops::Deref for DecodedAnimation {
    type Target = [(u32, u32, Vec<u8>, Duration)];
    fn deref(&self) -> &Self::Target { &self.frames }
}
struct MediaGeometry {
    slot: Option<(u32, u32)>,
    card_natural: Option<Vec2>,
    canvas: Option<(u32, u32)>,
    poster: Option<String>,
    seen: u64,
}
#[derive(Clone)]
enum PictureSource {
    Remote(String),
    Local(PathBuf),
    StickerPreview(String),
}
struct PictureRequest {
    generation: u64,
    key: String,
    source: PictureSource,
    side: u32,
}
pub struct PastedAttachment {
    pub channel: String,
    pub account: String,
    pub generation:u64,
    pub operation:String,
    result: Result<Option<PathBuf>, String>,
}
impl PastedAttachment {
    pub fn take_result(&mut self) -> Result<Option<PathBuf>, String> {
        std::mem::replace(&mut self.result, Ok(None))
    }
}
impl Drop for PastedAttachment {
    fn drop(&mut self) {
        if let Ok(Some(path)) = &self.result {
            let _ = std::fs::remove_file(path);
        }
    }
}
pub type EmojiRequest = (u64, (String, u32));
pub type EmojiResult = (u64, (String, u32), Option<(u32, u32, Vec<u8>)>);
pub fn emoji_worker(
    ctx: egui::Context,
    suspended: Arc<AtomicBool>,
    epoch: Arc<AtomicU64>,
) -> (mpsc::SyncSender<EmojiRequest>, mpsc::Receiver<EmojiResult>) {
    let (request, receive) = mpsc::sync_channel::<EmojiRequest>(64);
    let (done, ready) = mpsc::sync_channel(2);
    std::thread::spawn(move || {
        // Construct on this worker, not on the UI thread. Factories and the
        // current surface initialize only after its first valid request.
        let mut renderer = crate::platform::EmojiRenderer::new();
        while let Ok((generation, key)) = receive.recv() {
            if suspended.load(Ordering::Acquire) || generation != epoch.load(Ordering::Acquire) { continue; }
            let result = renderer.render(&key.0, key.1);
            if suspended.load(Ordering::Acquire) || generation != epoch.load(Ordering::Acquire) { continue; }
            if done.send((generation, key, result)).is_err() { break; }
            ctx.request_repaint();
        }
    });
    (request, ready)
}
struct EmojiSectionPaint {
    painter: egui::Painter,
    shape: egui::layers::ShapeIdx,
    rect: egui::Rect,
    url: String,
}
#[derive(Default)]
struct EmojiSection {
    paints: Vec<EmojiSectionPaint>,
    external_hover: bool,
}
pub struct Pictures {
    download_limit: Arc<AtomicU64>,
    visual_suspended: Arc<AtomicBool>,
    animation_intent: Option<GifIntent>,
    custom_animations: custom_animation::Cache,
    message_animation: Option<bool>,
    emoji_sections: Vec<EmojiSection>,
    textures: HashMap<String, (TextureHandle, usize, u64)>,
    deleted_previews: deleted_preview::Cache,
    pending: HashSet<String>,
    failed: HashMap<String, (Instant, String)>,
    failures: admission::Failures,
    request: mpsc::SyncSender<PictureRequest>,
    ready: mpsc::Receiver<(u64, String, PictureResult, DecodePermit)>,
    local_sources: HashMap<String, PathBuf>,
    paste_request: mpsc::SyncSender<(String, String, u64, String, PathBuf)>,
    paste_ready: mpsc::Receiver<PastedAttachment>,
    image_generation: Arc<AtomicU64>,
    clock: u64,
    used: usize,
    animation: Option<Animation>,
    animation_request: mpsc::SyncSender<(u64, String, GifSurface)>,
    animation_ready: mpsc::Receiver<(u64, String, Result<DecodedAnimation, String>)>,
    animation_pending: Option<(u64, String)>,
    animation_failed: Option<(String, String)>,
    animation_generation: Arc<AtomicU64>,
    animation_seen: bool,
    // A bounded session cache retains geometry and poster URLs for the viewer.
    // It holds no pixels.
    media_geometry: HashMap<String, MediaGeometry>,
    large: Option<(String, TextureHandle)>,
    avatar_sources: HashMap<String, (String, u64)>,
    avatar_cache: Arc<Mutex<Option<Arc<AvatarCache>>>>,
    #[cfg(test)]
    decode_gate: Arc<DecodeGate>,
}
fn avatar_source(person: &notdiscord_core::models::Person) -> String {
    let Some(raw) = person.avatar_url.as_deref().filter(|url| allowed(url)) else {
        return String::new();
    };
    let Ok(mut url) = url::Url::parse(raw) else {
        return String::new();
    };
    // Canonical identity is independent of requested display resolution.
    if matches!(
        url.host_str(),
        Some("cdn.discordapp.com" | "media.discordapp.net")
    ) && (url.path().contains("/avatars/") || url.path().starts_with("/embed/avatars/"))
    {
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(key, _)| key != "size")
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();
        url.set_query(None);
        url.query_pairs_mut()
            .extend_pairs(pairs)
            .append_pair("size", "256");
    }
    url.into()
}
fn avatar_uv(source: Vec2) -> egui::Rect {
    let longest = source.x.max(source.y).max(1.);
    let extent = egui::vec2(
        (source.y / longest).max(0.0001),
        (source.x / longest).max(0.0001),
    );
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), extent)
}
fn avatar_color(id: &str) -> egui::Color32 {
    let hash = id.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    let colors = [
        (88, 101, 242),
        (62, 95, 138),
        (115, 67, 150),
        (35, 109, 94),
        (148, 70, 93),
        (137, 88, 38),
    ];
    let (r, g, b) = colors[hash as usize % colors.len()];
    egui::Color32::from_rgb(r, g, b)
}
struct Animation {
    url: String,
    canvas: (u32, u32),
    frames: AnimationFrames,
    texture: Option<TextureHandle>,
    timeline: animation_clock::Timeline,
    index: usize,
    next: Instant,
    started: Instant,
}
impl Drop for Pictures {
    fn drop(&mut self) {
        self.stop();
    }
}
fn allowed(value: &str) -> bool {
    if value.len() > 4096 || value.chars().any(char::is_control) {
        return false;
    }
    let Ok(u) = url::Url::parse(value) else {
        return false;
    };
    if u.scheme() != "https" || u.port().is_some() || !u.username().is_empty() || u.password().is_some() {
        return false;
    }
    u.host_str().is_some_and(|host| {
        notdiscord_core::parsing::is_media_host(host)
            || matches!(host, "cdn.discordapp.com" | "media.discordapp.net")
            || notdiscord_core::parsing::discord_external_proxy(&u)
            || host == "i.scdn.co" && u.path().starts_with("/image/")
    })
}
pub fn is_image_url(value: &str) -> bool {
    if notdiscord_core::parsing::gif_page(value) {
        return true;
    }
    if !allowed(value) {
        return false;
    }
    url::Url::parse(value).is_ok_and(|u| {
        let image = |format: &str| ["png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "ico", "avif"]
            .iter().any(|kind| format.eq_ignore_ascii_case(kind));
        let mut formats = u.query_pairs().filter(|(key, _)| key.eq_ignore_ascii_case("format")).peekable();
        if formats.peek().is_some() {
            return formats.all(|(_, format)| image(&format));
        }
        u.path().rsplit_once('.').is_some_and(|(_, format)| image(format))
    })
}
static HTTP: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
static SAVING: (Mutex<usize>, Condvar) = (Mutex::new(0), Condvar::new());
struct SaveSlot;
impl Drop for SaveSlot {
    fn drop(&mut self) {
        let mut active = SAVING.0.lock().unwrap_or_else(|e| e.into_inner());
        *active = active.saturating_sub(1);
        SAVING.1.notify_one();
    }
}
pub fn save_original(source: &str, destination: &Path, limit: u64) -> Result<(), String> {
    let limit = limit.clamp(1, MAX_ENCODED);
    #[cfg(feature = "offline-probes")]
    if probe_forbids_network() {
        return Err("Red desactivada de forma irreversible para la prueba offline.".into());
    }
    let mut active = SAVING
        .0
        .lock()
        .map_err(|_| "No se pudo iniciar la descarga.")?;
    while *active >= 2 {
        active = SAVING
            .1
            .wait(active)
            .map_err(|_| "No se pudo iniciar la descarga.")?;
    }
    *active += 1;
    drop(active);
    let _slot = SaveSlot;
    let source = resolved_url(source).ok_or("Origen multimedia no disponible o no permitido.")?;
    let client = reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| "No se pudo iniciar la descarga.")?;
    if !cdn_ready() { return Err("Descarga aplazada: sigue vigente la espera indicada por el servidor.".into()); }
    let mut response = client
        .get(source)
        .send()
        .map_err(|_| "No se pudo descargar el original.")?;
    if response.status().as_u16()==429 { cdn_rate_limited(response.headers()); }
    let kind = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if response.status() != reqwest::StatusCode::OK
        || !kind.starts_with("image/")
        || kind.contains("svg")
    {
        return Err("El servidor no devolvió una imagen o un GIF compatible.".into());
    }
    if response.content_length().is_some_and(|n| n > limit) {
        return Err(super::media_limit::error(limit));
    }
    let name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let temporary =
        destination.with_file_name(format!("{name}.{}.download", uuid::Uuid::new_v4().simple()));
    let result = (|| -> Result<(), String> {
        let mut output = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temporary)
            .map_err(|_| "No se pudo crear el archivo de destino.")?;
        let mut buffer = [0u8; 32768];
        let mut total = 0u64;
        loop {
            let count = response
                .read(&mut buffer)
                .map_err(|_| "La descarga se interrumpió.")?;
            if count == 0 {
                break;
            }
            total += count as u64;
            if total > limit {
                return Err(super::media_limit::error(limit));
            }
            output
                .write_all(&buffer[..count])
                .map_err(|_| "No se pudo guardar la imagen.")?;
        }
        output
            .flush()
            .map_err(|_| "No se pudo guardar la imagen.")?;
        drop(output);
        std::fs::rename(&temporary, destination)
            .map_err(|_| "No se pudo guardar el archivo de destino.")?;
        Ok(())
    })();
    let _ = std::fs::remove_file(temporary);
    result
}
#[cfg(feature = "offline-probes")]
static PROBE_NO_NETWORK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(feature = "offline-probes")]
static PROBE_NETWORK_ATTEMPTS: AtomicU64 = AtomicU64::new(0);
#[cfg(feature = "offline-probes")]
pub(super) fn forbid_network_for_probe() {
    // One-way for the lifetime of this diagnostic process, before UI workers.
    PROBE_NO_NETWORK.store(true, Ordering::Release);
}
#[cfg(feature = "offline-probes")]
pub(super) fn probe_network_attempts() -> u64 { PROBE_NETWORK_ATTEMPTS.load(Ordering::Acquire) }
#[cfg(feature = "offline-probes")]
fn probe_forbids_network() -> bool {
    if PROBE_NO_NETWORK.load(Ordering::Acquire) {
        PROBE_NETWORK_ATTEMPTS.fetch_add(1, Ordering::AcqRel);
        true
    } else { false }
}
pub(super) fn client() -> Option<&'static reqwest::blocking::Client> {
    #[cfg(feature = "offline-probes")]
    if probe_forbids_network() { return None; }
    HTTP.get_or_init(|| {
        reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(15))
            .build()
            .ok()
    })
    .as_ref()
}
#[cfg(test)]
fn response_bytes(
    response: impl Read,
    advertised: Option<u64>,
    limit: u64,
) -> Result<Vec<u8>, String> {
    response_bytes_cancellable(response, advertised, limit, || false)
}
fn response_bytes_cancellable(
    response: impl Read,
    advertised: Option<u64>,
    limit: u64,
    cancelled: impl Fn() -> bool,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    read_body_chunks(response, advertised, limit, cancelled, |chunk| {
        out.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(out)
}
fn read_body_chunks(
    mut response: impl Read,
    advertised: Option<u64>,
    limit: u64,
    cancelled: impl Fn() -> bool,
    mut write: impl FnMut(&[u8]) -> Result<(), String>,
) -> Result<(), String> {
    if advertised.is_some_and(|n| n > limit) {
        return Err(super::media_limit::error(limit));
    }
    let mut length = 0;
    let mut buffer = [0u8; 32 * 1024];
    loop {
        if cancelled() { return Err("Carga de imagen cancelada.".into()); }
        let remaining = (limit + 1 - length).min(buffer.len() as u64) as usize;
        let count = response.read(&mut buffer[..remaining])
            .map_err(|_| "La descarga de la imagen se interrumpió.".to_string())?;
        if cancelled() { return Err("Carga de imagen cancelada.".into()); }
        if count == 0 { return Ok(()); }
        length += count as u64;
        if length > limit { return Err(super::media_limit::error(limit)); }
        write(&buffer[..count])?;
    }
}
fn http_image_error(status: reqwest::StatusCode) -> Option<String> {
    if status.is_success() {
        return None;
    }
    Some(match status.as_u16() {
        401 | 403 => "HTTP 401/403: acceso denegado o enlace caducado. Vuelve a cargar el chat para obtener un enlace actualizado.",
        404 | 410 => "HTTP 404/410: el servidor no entregó la imagen; puede ser un enlace caducado o un recurso no disponible. Vuelve a cargar el chat antes de darlo por eliminado.",
        429 => "El servidor limitó las descargas. Inténtalo de nuevo en unos segundos.",
        _ => "No se pudo descargar la imagen del servidor.",
    }.into())
}
fn animation_response(url: &str, cancelled: impl Fn() -> bool) -> Result<reqwest::blocking::Response, String> {
    if cancelled() { return Err("Carga de imagen cancelada.".into()); }
    let source = gif_source::resolve(url,gif_source::Want::Animation,&cancelled)?;
    let response = gif_source::follow(&source, &cancelled)?;
    let status = response.status();
    if let Some(error) = gif_source::provider_error(status) {
        if !cancelled() && matches!(status.as_u16(), 401 | 403 | 404 | 410) {
            gif_source::invalidate(url, &source, &error);
        }
        return Err(error);
    }
    Ok(response)
}
fn download_bytes_cancellable(url: &str, limit: u64, cancelled: impl Fn() -> bool) -> Result<Vec<u8>, String> {
    let response = animation_response(url, &cancelled)?;
    let length = response.content_length();
    response_bytes_cancellable(response, length, limit, cancelled)
}
/// Clipboard receives the original pixels; display thumbnails use a separate, smaller decode.
pub fn decode_original(value: &str, limit: u64) -> PictureResult {
    let (spool, _) = download_spool(value, limit.clamp(1, MAX_ENCODED), || false)?;
    decode_file(spool.path(), 8192)
}
static DECODING: Mutex<()> = Mutex::new(());
#[cfg(test)]
fn decode_encoded(data: &[u8], max_side: u32) -> PictureResult {
    if data.is_empty() || data.len() as u64 > MAX_ENCODED || !(1..=8192).contains(&max_side) {
        return Err("Imagen vacía o demasiado grande.".into());
    }
    // This lock only bounds simultaneous decoding; it protects no mutable
    // decoder state. A rejected image must not disable all later images.
    let _decoding = DECODING.lock().unwrap_or_else(|error| error.into_inner());
    // Ask WIC first. An image crate header check used to reject Windows-supported
    // formats before WIC had a chance to decode them (for example BMP/TIFF).
    if let Some(pixels) = crate::platform::decode_system_image(data, max_side) {
        return Ok(pixels);
    }
    let reader = image::ImageReader::new(Cursor::new(data))
        .with_guessed_format()
        .map_err(|_| "El archivo no contiene una imagen compatible.")?;
    let (width, height) = reader
        .into_dimensions()
        .map_err(|_| "El archivo no contiene una imagen compatible.")?;
    if !crate::platform::valid_image_dimensions(width, height) {
        return Err("La imagen supera 8192 píxeles por lado o 24 millones de píxeles.".into());
    }
    // WebP is not installed as a WIC codec on every Windows version.
    if image::guess_format(data).ok() != Some(image::ImageFormat::WebP) {
        return Err("Windows no pudo decodificar esta imagen.".into());
    }
    let im = image::load_from_memory(data)
        .map_err(|_| "La imagen está dañada.")?
        .thumbnail(max_side, max_side)
        .into_rgba8();
    Ok((im.width(), im.height(), im.into_raw()))
}
fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|v| v.as_secs())
        .unwrap_or(0)
}
fn download_spool(
    url: &str,
    limit: u64,
    cancelled: impl Fn() -> bool,
) -> Result<(EncodedSpool, reqwest::header::HeaderMap), String> {
    let source = gif_source::resolve(url,gif_source::Want::Poster,&cancelled)?;
    let response = gif_source::follow(&source, &cancelled)?;
    if let Some(error) = http_image_error(response.status()) {
        if !cancelled() && matches!(response.status().as_u16(), 401 | 403 | 404 | 410)
            && notdiscord_core::parsing::gif_page(url) {
            gif_source::invalidate(url, &source, &error);
        }
        return Err(error);
    }
    let length = response.content_length();
    let headers = response.headers().clone();
    let spool = EncodedSpool::copy_cancellable(
        response,
        length,
        limit,
        &std::env::temp_dir(),
        cancelled,
    )?;
    Ok((spool, headers))
}
fn decode_file(path: &Path, side: u32) -> PictureResult {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    if !(1..=8192).contains(&side) {
        return Err("Imagen vacía o demasiado grande.".into());
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .custom_flags(0x00200000)
        .open(path)
        .map_err(|_| "No se pudo leer el adjunto preparado.")?;
    let m = file
        .metadata()
        .map_err(|_| "No se pudo leer el adjunto preparado.")?;
    if !m.is_file() || m.file_attributes() & 0x400 != 0 || m.len() == 0 || m.len() > MAX_ENCODED {
        return Err("Imagen vacía o demasiado grande.".into());
    }
    let _decoding = DECODING.lock().unwrap_or_else(|error| error.into_inner());
    if let Some(pixels) = crate::platform::decode_system_image_file(path, side) {
        return Ok(pixels);
    }
    let reader = image::ImageReader::new(std::io::BufReader::new(
        file.try_clone()
            .map_err(|_| "No se pudo leer el adjunto preparado.")?,
    ))
    .with_guessed_format()
    .map_err(|_| "El archivo no contiene una imagen compatible.")?;
    if reader.format() != Some(image::ImageFormat::WebP) {
        return Err("Windows no pudo decodificar esta imagen.".into());
    }
    let (width, height) = reader
        .into_dimensions()
        .map_err(|_| "La imagen está dañada.")?;
    if !crate::platform::valid_image_dimensions(width, height) {
        return Err("La imagen supera 8192 píxeles por lado o 24 millones de píxeles.".into());
    }
    let reader = image::ImageReader::open(path)
        .map_err(|_| "No se pudo leer el adjunto preparado.")?
        .with_guessed_format()
        .map_err(|_| "La imagen está dañada.")?;
    let image = reader
        .decode()
        .map_err(|_| "La imagen está dañada.")?
        .thumbnail(side, side)
        .into_rgba8();
    Ok((image.width(), image.height(), image.into_raw()))
}
enum PreparedImage {
    Local(PathBuf),
    Cached(avatar_cache::CachedAvatar, String),
    Download(EncodedSpool, String, reqwest::header::HeaderMap),
    StickerPreview(EncodedSpool),
    LottieSticker(EncodedSpool),
}
fn prepare_source(
    source: &PictureSource,
    cache: Option<&AvatarCache>,
    limit: u64,
    cancelled: impl Fn() -> bool,
) -> Result<PreparedImage, String> {
    match source {
        PictureSource::Local(path) => Ok(PreparedImage::Local(path.clone())),
        PictureSource::StickerPreview(url) => {
            let (spool, _) = download_spool(url, limit.min(sticker_lottie::MAX_BYTES), cancelled)?;
            if url.ends_with(".json") {
                Ok(PreparedImage::LottieSticker(spool))
            } else {
                Ok(PreparedImage::StickerPreview(spool))
            }
        }
        PictureSource::Remote(url) => {
            if let Some(cached) = cache.and_then(|cache| cache.lookup(url, unix_now())) {
                return Ok(PreparedImage::Cached(cached, url.clone()));
            }
            let (spool, headers) = download_spool(url, limit, cancelled)?;
            Ok(PreparedImage::Download(spool, url.clone(), headers))
        }
    }
}
fn decode_prepared(
    prepared: PreparedImage,
    side: u32,
    cache: Option<&AvatarCache>,
) -> PictureResult {
    match prepared {
        PreparedImage::Local(path) => decode_file(&path, side),
        PreparedImage::StickerPreview(spool) => decode_sticker_preview(spool.path(), side),
        PreparedImage::LottieSticker(spool) => sticker_lottie::render(spool.path(), side),
        PreparedImage::Cached(cached, url) => {
            let result = decode_file(cached.path(), side);
            drop(cached);
            if result.is_err()
                && let Some(cache) = cache
            {
                cache.invalidate(&url, unix_now());
            }
            result
        }
        PreparedImage::Download(spool, url, headers) => {
            let result = decode_file(spool.path(), side);
            if result.is_ok()
                && let Some(cache) = cache
            {
                let _ = cache.store(&url, &headers, spool.path(), unix_now());
            }
            result
        }
    }
}
fn decode_sticker_preview(path: &Path, side: u32) -> PictureResult {
    let mut reader = image::ImageReader::open(path).and_then(image::ImageReader::with_guessed_format)
        .map_err(|_| "No se pudo leer la vista previa del sticker.")?;
    if !matches!(reader.format(), Some(image::ImageFormat::Png | image::ImageFormat::Gif)) {
        return Err("Formato de vista previa no disponible.".into());
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(512);
    limits.max_image_height = Some(512);
    limits.max_alloc = Some(2 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader.decode().map_err(|_| "Vista previa dañada o demasiado grande.")?
        .thumbnail(side, side).into_rgba8();
    Ok((pixels.width(), pixels.height(), pixels.into_raw()))
}
fn avatar_download_url(url: &str, width: u32) -> String {
    let Ok(mut value) = url::Url::parse(url) else {
        return url.into();
    };
    if !matches!(
        value.host_str(),
        Some("cdn.discordapp.com" | "media.discordapp.net")
    ) || !(value.path().contains("/avatars/") || value.path().starts_with("/embed/avatars/"))
    {
        return url.into();
    }
    // CDN sizes are powers of two. A large viewer must not silently request
    // the same 512px file used by an ordinary thumbnail.
    let side = width.clamp(16,4096).next_power_of_two().min(4096);
    let pairs: Vec<_> = value
        .query_pairs()
        .filter(|(key, _)| key != "size")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    value.set_query(None);
    value
        .query_pairs_mut()
        .extend_pairs(pairs)
        .append_pair("size", &side.to_string());
    value.into()
}
fn avatar_decode_side(physical:u32,full:bool)->u32 {
    // Ordinary rows need at most half the old 256px avatar source. Match the
    // actual physical display size, including DPI, instead of halving a small
    // already rendered face and making it unnecessarily blurry.
    if full {512} else {physical.clamp(32,128).next_power_of_two().min(128)}
}
fn avatar_texture_key(source:&str,side:u32,full:bool)->String{
    format!("{source}\tavatar-{}-{side}",if full{"profile"}else{"compact"})
}
fn side_bucket(width: u32) -> u32 {
    match width {
        0..=64 => 64,
        65..=128 => 128,
        129..=384 => 384,
        385..=768 => 768,
        _ => 1600,
    }
}
fn image_key(url: &str, width: u32) -> String {
    format!("{url}\t{}", side_bucket(width))
}
impl Pictures {
    fn record_failure(&mut self, key: String, error: String) {
        self.failures.failed(&key);
        if self.failed.len() >= 256 && !self.failed.contains_key(&key) {
            if let Some(old) = self.failed.iter().min_by_key(|(_, (at, _))| *at).map(|(key, _)| key.clone()) { self.failed.remove(&old); }
        }
        self.failed.insert(key,(Instant::now(),error));
    }
    pub(super) fn set_download_limit(&mut self, limit: u64) {
        let limit = limit.clamp(1, MAX_ENCODED);
        if self.download_limit.swap(limit, Ordering::AcqRel) == limit { return; }
        // Discard completions admitted under the previous setting. Retrying
        // the visible sources must not wait for a cached size-limit failure.
        self.image_generation.fetch_add(1, Ordering::AcqRel);
        self.pending.clear();
        self.failed.clear();
        self.stop();
    }
    #[cfg(any(test, feature = "offline-probes"))]
    pub(super) fn seed_sized_fixture(&mut self, ctx: &egui::Context, url: &str, side: u32) -> egui::TextureId {
        self.seed_sized_color_fixture(ctx, url, side, egui::Color32::from_rgb(30, 180, 70))
    }
    #[cfg(any(test, feature = "offline-probes"))]
    pub(super) fn seed_sized_color_fixture(&mut self, ctx: &egui::Context, url: &str, side: u32, color: egui::Color32) -> egui::TextureId {
        let pixels = ColorImage::new([2, 2], vec![color; 4]);
        let texture = ctx.load_texture("synthetic-custom-emoji", pixels, TextureOptions::NEAREST);
        let id = texture.id();
        if let Some((_, bytes, _)) = self.textures.insert(image_key(url, side), (texture, 16, self.clock)) {
            self.used = self.used.saturating_sub(bytes);
        }
        self.used += 16;
        id
    }
    #[cfg(test)]
    pub(super) fn seed_avatar_fixture(
        &mut self, ctx: &egui::Context, person: &notdiscord_core::models::Person, pixels: ColorImage,
    ) -> egui::TextureId {
        let bytes = pixels.pixels.len() * 4;
        let key = avatar_texture_key(&avatar_source(person), pixels.size[0] as u32, false);
        let texture = ctx.load_texture("test-avatar", pixels, TextureOptions::LINEAR);
        let id = texture.id();
        assert!(self.textures.insert(key, (texture, bytes, self.clock)).is_none());
        self.used += bytes;
        id
    }
    #[cfg(test)]
    pub(super) fn seed_card(&mut self, ctx: &egui::Context, url: &str, image: ColorImage) -> egui::TextureId {
        let bytes = image.pixels.len() * 4;
        let texture = ctx.load_texture("synthetic-attachment", image, TextureOptions::LINEAR);
        let id = texture.id();
        assert!(self.textures.insert(image_key(url, 384), (texture, bytes, self.clock)).is_none());
        self.used += bytes;
        id
    }
    #[cfg(any(test, feature = "offline-probes"))]
    pub(super) fn pending_fixture_requests(&self) -> usize { self.pending.len() }
    #[cfg(any(test, feature = "offline-probes"))]
    pub(super) fn seed_emoji_animation_fixture(&mut self, ctx: &egui::Context, url: &str, count: usize) -> Vec<egui::TextureId> {
        self.custom_animations.fixture(ctx, url, count)
    }
    #[cfg(any(test, feature = "offline-probes"))]
    pub(super) fn seed_emoji_animation_sized_fixture(&mut self, ctx: &egui::Context, url: &str, count: usize, side: usize) -> Vec<egui::TextureId> {
        self.custom_animations.fixture_sized(ctx, url, count, side)
    }
    #[cfg(any(test, feature = "offline-probes"))]
    pub(super) fn custom_animation_metrics(&self) -> serde_json::Value { self.custom_animations.metrics() }
    #[cfg(any(test, debug_assertions, feature = "offline-probes"))]
    pub(super) fn seed_fixture(&mut self, ctx: &egui::Context, url: &str) {
        let pixels = ColorImage::from_rgba_unmultiplied(
            [2, 2],
            &[
                240, 30, 40, 255, 30, 220, 80, 255, 30, 70, 240, 255, 230, 200, 30, 255,
            ],
        );
        let texture = ctx.load_texture("synthetic-viewer-pixels", pixels, TextureOptions::NEAREST);
        let key = image_key(url, 1600);
        if let Some((_, bytes, _)) = self.textures.insert(key, (texture, 16, self.clock)) {
            self.used = self.used.saturating_sub(bytes);
        }
        self.used += 16;
    }
    #[cfg(any(debug_assertions, feature = "offline-probes"))]
    pub(super) fn seed_fixture_file(&mut self, url: &str, path: PathBuf) {
        let key = image_key(url, 1600);
        self.textures
            .remove(&key)
            .map(|(_, bytes, _)| self.used = self.used.saturating_sub(bytes));
        self.failed.remove(&key);
        let request = PictureRequest {
            generation: self.image_generation.load(Ordering::Acquire),
            key: key.clone(),
            source: PictureSource::Local(path),
            side: 1600,
        };
        if self.request.try_send(request).is_ok() {
            self.pending.insert(key);
        }
    }
    pub fn new(ctx: egui::Context) -> Self {
        let download_limit = Arc::new(AtomicU64::new(super::media_limit::bytes(super::media_limit::DEFAULT_MIB)));
        let (request, rx) = mpsc::sync_channel::<PictureRequest>(64);
        let (done, ready) = mpsc::sync_channel(1);
        let image_generation = Arc::new(AtomicU64::new(0));
        let admission = Arc::new(DecodeGate::default());
        let avatar_cache = Arc::new(Mutex::new(None::<Arc<AvatarCache>>));
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..3 {
            let rx = rx.clone();
            let done = done.clone();
            let ctx = ctx.clone();
            let epoch = image_generation.clone();
            let admission = admission.clone();
            let avatar_cache = avatar_cache.clone();
            let download_limit = download_limit.clone();
            std::thread::spawn(move || {
                loop {
                    let Ok(request) = rx.lock().unwrap().recv() else {
                        break;
                    };
                    if epoch.load(Ordering::Acquire) != request.generation {
                        continue;
                    }
                    let cache = avatar_cache
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    // Downloads remain concurrent, but wait on disk instead of
                    // each retaining an encoded body plus a finished bitmap.
                    let prepared = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        prepare_source(&request.source, cache.as_deref(), download_limit.load(Ordering::Acquire), || {
                            epoch.load(Ordering::Acquire) != request.generation
                        })
                    }))
                    .unwrap_or_else(|_| Err("No se pudo preparar esta imagen.".into()));
                    let Some(permit) =
                        admission.acquire(|| epoch.load(Ordering::Acquire) != request.generation)
                    else {
                        continue;
                    };
                    let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||prepared.and_then(|prepared| decode_prepared(prepared, request.side, cache.as_deref()))))
                        .unwrap_or_else(|_|Err("No se pudo decodificar esta imagen. La aplicación puede seguir usándose.".into()));
                    if epoch.load(Ordering::Acquire) != request.generation {
                        continue;
                    }
                    if done
                        .send((request.generation, request.key, out, permit))
                        .is_err()
                    {
                        break;
                    }
                    ctx.request_repaint();
                }
            });
        }
        let (animation_request, rx) = mpsc::sync_channel::<(u64, String, GifSurface)>(1);
        let (done, animation_ready) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        let animation_generation = Arc::new(AtomicU64::new(0));
        let epoch = animation_generation.clone();
        let animation_limit = download_limit.clone();
        std::thread::spawn(move || {
            while let Ok((generation, url, surface)) = rx.recv() {
                if epoch.load(Ordering::Acquire) != generation {
                    continue;
                }
                let cancelled = || epoch.load(Ordering::Acquire) != generation;
                let frames = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    gif_source::play(&url, surface, animation_limit.load(Ordering::Acquire), cancelled)
                })).unwrap_or_else(|_|Err("No se pudo decodificar este GIF. Puedes reintentar o abrir el original.".into()));
                if epoch.load(Ordering::Acquire) != generation { continue; }
                if done.send((generation, url, frames)).is_err() {
                    break;
                }
                wake.request_repaint();
            }
        });
        let (paste_request, paste_receive) = mpsc::sync_channel::<(String, String, u64, String, PathBuf)>(2);
        let (paste_done, paste_ready) = mpsc::sync_channel(2);
        let wake = ctx.clone();
        std::thread::spawn(move || {
            while let Ok((channel, account, generation, operation, root)) = paste_receive.recv() {
                let result = crate::platform::paste_image_to_png(&root);
                if paste_done
                    .send(PastedAttachment {
                        channel,
                        account,
                        generation, operation,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
                wake.request_repaint();
            }
        });
        Self {
            download_limit,
            visual_suspended: Arc::new(AtomicBool::new(false)),
            animation_intent: None,
            custom_animations: custom_animation::Cache::default(),
            message_animation: None,
            emoji_sections: Vec::new(),
            textures: HashMap::new(),
            deleted_previews: deleted_preview::Cache::default(),
            pending: HashSet::new(),
            failed: HashMap::new(),
            failures: admission::Failures::default(),
            request,
            ready,
            local_sources: HashMap::new(),
            paste_request,
            paste_ready,
            image_generation,
            clock: 0,
            used: 0,
            animation: None,
            animation_request,
            animation_ready,
            animation_pending: None,
            animation_failed: None,
            animation_generation,
            animation_seen: false,
            media_geometry: HashMap::new(),
            large: None,
            avatar_sources: HashMap::new(),
            avatar_cache,
            #[cfg(test)]
            decode_gate: admission,
        }
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        if self.visuals_suspended() {
            while self.ready.try_recv().is_ok() {}
            while self.animation_ready.try_recv().is_ok() {}
            self.custom_animations.finish_frame(true);
            return;
        }
        self.custom_animations.poll(ctx);
        while let Ok((generation, url, result, _permit)) = self.ready.try_recv() {
            if generation != self.image_generation.load(Ordering::Acquire) {
                continue;
            }
            self.pending.remove(&url);
            if let Ok((w, h, pixels)) = result {
                self.failures.succeeded(&url);
                let weight = pixels.len();
                if weight > BUDGET / 2 {
                    let tex = ctx.load_texture(
                        &url,
                        ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
                        TextureOptions::LINEAR,
                    );
                    self.large = Some((url, tex));
                    continue;
                }
                while (self.used + weight > BUDGET || self.textures.len() >= MAX_TEXTURES)
                    && !self.textures.is_empty()
                {
                    let key = self
                        .textures
                        .iter()
                        .min_by_key(|(_, v)| v.2)
                        .map(|(k, _)| k.clone())
                        .unwrap();
                    let old = self.textures.remove(&key).unwrap();
                    self.used -= old.1;
                }
                if weight <= BUDGET {
                    let tex = ctx.load_texture(
                        &url,
                        ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &pixels),
                        TextureOptions::LINEAR,
                    );
                    self.clock += 1;
                    self.textures.insert(url, (tex, weight, self.clock));
                    self.used += weight;
                }
            } else if let Err(error) = result {
                self.record_failure(url,error);
            }
        }
        while let Ok((generation, url, decoded)) = self.animation_ready.try_recv() {
            if !self.animation_pending.as_ref().is_some_and(|(epoch, pending)| {
                *epoch == generation && pending == &url
            }) {
                continue;
            }
            self.animation_pending = None;
            let decoded = match decoded {
                Ok(frames) => frames,
                Err(error) => {
                    self.animation_failed = Some((url, error));
                    continue;
                }
            };
            let canvas = decoded.canvas;
            let frames = decoded.frames;
            if !frames.is_empty() {
                let timeline = animation_clock::Timeline::new(frames.iter().map(|frame| frame.3));
                if url.len() <= 4096 { self.geometry_entry(&url).canvas = Some(canvas); }
                let next = Instant::now();
                self.animation = Some(Animation {
                    url,
                    canvas,
                    frames,
                    texture: None,
                    timeline,
                    index: 0,
                    next,
                    started: next,
                });
            }
        }
    }
    pub fn texture(&mut self, url: &str) -> Option<TextureHandle> {
        self.texture_sized(url, 384)
    }
    fn geometry_entry(&mut self, url: &str) -> &mut MediaGeometry {
        self.clock = self.clock.wrapping_add(1);
        if !self.media_geometry.contains_key(url) && self.media_geometry.len() >= MAX_TEXTURES {
            if let Some(old) = self.media_geometry.iter().min_by_key(|(_, value)| value.seen)
                .map(|(key, _)| key.clone()) {
                self.media_geometry.remove(&old);
            }
        }
        let entry = self.media_geometry.entry(url.into()).or_insert(MediaGeometry {
            slot: None, card_natural: None, canvas: None, poster: None, seen: self.clock,
        });
        entry.seen = self.clock;
        entry
    }
    /// Freeze the layout contract when the card first appears. Decoder metadata
    /// can correct the contained image's aspect, but cannot move later rows.
    pub(super) fn gif_slot_dimensions(&mut self, url: &str, declared: Option<(u32, u32)>) -> (u32, u32) {
        let declared = declared.filter(|(w, h)| crate::platform::valid_image_dimensions(*w, *h));
        if url.len() > 4096 { return declared.unwrap_or((320, 180)); }
        let entry = self.geometry_entry(url);
        if entry.card_natural.is_none() {
            entry.card_natural = declared.or(entry.canvas).map(|(w, h)| egui::vec2(w as f32, h as f32));
        }
        let slot = declared.or(entry.canvas).unwrap_or((320, 180));
        *entry.slot.get_or_insert(slot)
    }
    pub(super) fn gif_card_natural(&mut self, url: &str, poster: Vec2) -> Vec2 {
        if url.len() > 4096 { return poster; }
        let entry = self.geometry_entry(url);
        let natural = entry.canvas.map(|(w, h)| egui::vec2(w as f32, h as f32)).unwrap_or(poster);
        *entry.card_natural.get_or_insert(natural)
    }
    pub(super) fn remember_gif_poster(&mut self, url: &str, poster: &str) {
        if url != poster && url.len() <= 4096 && allowed(poster)
            && !notdiscord_core::parsing::explicit_video(poster)
        {
            let entry = self.geometry_entry(url);
            if entry.poster.as_deref() != Some(poster) {
                entry.poster = Some(poster.into());
            }
        }
    }
    pub(super) fn gif_poster(&self, url: &str) -> Option<&str> {
        self.media_geometry.get(url)?.poster.as_deref()
    }
    pub(super) fn is_gif(&self, url: &str) -> bool {
        notdiscord_core::parsing::direct_animation(url) || notdiscord_core::parsing::gif_page(url)
            || self.media_geometry.get(url).is_some_and(|entry| entry.slot.is_some())
    }
    /// Natural size for a GIF/WebP is its validated source canvas, including
    /// after playback has stopped. A reduced texture never defines 100% zoom.
    pub(super) fn animation_canvas(&mut self, url: &str) -> Option<Vec2> {
        if let Some(animation) = self.animation.as_ref().filter(|animation| animation.url == url) {
            return Some(egui::vec2(animation.canvas.0 as f32, animation.canvas.1 as f32));
        }
        let entry = self.media_geometry.get_mut(url)?;
        self.clock = self.clock.wrapping_add(1);
        entry.seen = self.clock;
        entry.canvas.map(|(w, h)| egui::vec2(w as f32, h as f32))
    }
    fn remember_avatar(&mut self, person: &notdiscord_core::models::Person) -> String {
        let source = avatar_source(person);
        let owner = if person.id.is_empty() {
            format!("unnamed:{}", person.name)
        } else {
            person.id.clone()
        };
        self.clock += 1;
        let previous = self
            .avatar_sources
            .insert(owner, (source.clone(), self.clock));
        if let Some((old, _)) = previous.filter(|(old, _)| *old != source) {
            if !old.is_empty() && !self.avatar_sources.values().any(|(known, _)| *known == old) {
                let prefix=format!("{old}\t");
                let keys=self.textures.keys().chain(self.failed.keys()).filter(|key|key.starts_with(&prefix)).cloned().collect::<HashSet<_>>();
                for key in keys {
                    if let Some((_, weight, _)) = self.textures.remove(&key) {
                        self.used = self.used.saturating_sub(weight);
                    }
                    self.failed.remove(&key);
                }
            }
        }
        while self.avatar_sources.len() > MAX_AVATAR_USERS {
            let Some(oldest) = self
                .avatar_sources
                .iter()
                .min_by_key(|(_, (_, at))| *at)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            self.avatar_sources.remove(&oldest);
        }
        source
    }
    /// A decorative avatar: the owning row decides whether clicks select/open it.
    pub fn paint_avatar(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        person: &notdiscord_core::models::Person,
    ) {
        self.paint_avatar_quality(ui,rect,person,false);
    }
    fn paint_avatar_quality(&mut self,ui:&egui::Ui,rect:egui::Rect,person:&notdiscord_core::models::Person,full:bool){
        if !ui.is_rect_visible(rect) {
            return;
        }
        super::autoscroll::exclude(ui,rect);
        let canonical = ui.ctx().data_mut(|data| {
            data.get_temp_mut_or_default::<HashMap<String, Option<String>>>(egui::Id::new(
                "canonical-avatar-urls",
            ))
            .get(&person.id)
            .cloned()
        });
        let current = canonical.map(|avatar_url| {
            let mut current = person.clone();
            current.avatar_url = avatar_url;
            current
        });
        let person = current.as_ref().unwrap_or(person);
        let source = self.remember_avatar(person);
        let side = rect.width().min(rect.height()).max(1.);
        let rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(side));
        let pixels = (side * ui.ctx().pixels_per_point())
            .ceil()
            .clamp(16., AVATAR_SIDE as f32) as u32;
        let requested=avatar_decode_side(pixels,full);
        let texture=if allowed(&source){self.texture_source(avatar_texture_key(&source,requested,full),PictureSource::Remote(avatar_download_url(&source,requested)),requested)}else{None};
        // Reduced lists deliberately do not reuse a full profile bitmap: that
        // would retain the larger decode for every ordinary row after a visit.
        if let Some(texture) = texture {
            egui::Image::new(&texture)
                .uv(avatar_uv(texture.size_vec2()))
                .corner_radius(side * 0.5)
                .paint_at(ui, rect);
        } else {
            use unicode_segmentation::UnicodeSegmentation;
            ui.painter()
                .circle_filled(rect.center(), side * 0.5, avatar_color(&person.id));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                person
                    .name
                    .graphemes(true)
                    .find(|g| !g.trim().is_empty())
                    .unwrap_or("?")
                    .to_uppercase(),
                egui::FontId::proportional((side * 0.45).max(11.)),
                egui::Color32::WHITE,
            );
        }
    }
    pub fn avatar(
        &mut self,
        ui: &mut egui::Ui,
        person: &notdiscord_core::models::Person,
        size: f32,
    ) -> egui::Response {
        let size = if size.is_finite() {
            size.clamp(16., 256.)
        } else {
            32.
        };
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
        self.paint_avatar(ui, rect, person);
        response
    }
    pub fn profile_avatar(&mut self,ui:&mut egui::Ui,person:&notdiscord_core::models::Person,size:f32)->egui::Response{
        let size=if size.is_finite(){size.clamp(16.,256.)}else{88.};
        let(rect,response)=ui.allocate_exact_size(Vec2::splat(size),egui::Sense::click());
        self.paint_avatar_quality(ui,rect,person,true);response
    }
    pub fn avatar_viewer_url(&mut self,ctx:&egui::Context,person:&notdiscord_core::models::Person)->Option<String>{
        let canonical=ctx.data_mut(|data|data.get_temp_mut_or_default::<HashMap<String,Option<String>>>(egui::Id::new("canonical-avatar-urls")).get(&person.id).cloned());
        let mut current=person.clone();if let Some(url)=canonical {current.avatar_url=url;}
        let source=self.remember_avatar(&current);allowed(&source).then(||avatar_download_url(&source,2048))
    }
    pub fn texture_sized(&mut self, url: &str, width: u32) -> Option<TextureHandle> {
        let source = if allowed(url) || notdiscord_core::parsing::gif_page(url) {
            PictureSource::Remote(avatar_download_url(url, width))
        } else {
            return None;
        };
        self.texture_source(image_key(url, width), source, side_bucket(width))
    }
    pub(super) fn emoji_poster(&mut self, url: &str, width: super::EmojiRasterWidth) -> Option<TextureHandle> {
        let max = super::CALL_EMOJI_MAX_SIDE;
        if width.full <= max {
            return self.texture_sized(url, width.requested);
        }
        let key = image_key(url, width.requested);
        if let Some(texture) = self.cached_texture(&key) {
            return Some(texture);
        }
        let reduced = width.requested < width.full;
        let alternate = image_key(url, if reduced { width.full } else { max });
        let fallback = self.cached_texture(&alternate);
        // Keep one poster when the source was already smaller than the ceiling.
        // Leave one pixel of margin for rounding in the WIC scaler. Custom
        // emoji sources usually supply 32 or 48 px.
        let already_full = fallback.as_ref().is_some_and(|texture| {
            texture.size().into_iter().all(|side| side < max as usize - 1)
        });
        if already_full || (reduced && fallback.is_some()) || self.pending.contains(&alternate)
            || self.image_error(url, if reduced { width.full } else { max }).is_some()
        {
            return fallback;
        }
        self.texture_sized(url, width.requested).or(fallback)
    }
    pub(super) fn emoji_poster_failed(&self, url: &str, width: super::EmojiRasterWidth) -> bool {
        self.image_error(url, width.requested).is_some()
            || (width.full > super::CALL_EMOJI_MAX_SIDE && self.image_error(url,
                if width.requested < width.full { width.full } else { super::CALL_EMOJI_MAX_SIDE }).is_some())
    }
    pub(super) fn sticker_preview(&mut self, sticker: &notdiscord_core::models::ChatSticker) -> Option<TextureHandle> {
        let url = sticker.sticker_source(64)?;
        if sticker.format_type == 3 && let Some(texture) = self.cached_preview(&url, 128) {
            return Some(texture);
        }
        const SUFFIX: &str = STICKER_PREVIEW_SUFFIX;
        const RETAINED_THUMBNAILS: usize = 16;
        let key = format!("{url}{SUFFIX}");
        if !self.textures.contains_key(&key) {
            if self.pending.iter().any(|key| key.ends_with(SUFFIX))
                || self.failed.contains_key(&key)
                || self.failures.state(&key, false, false, false) != admission::State::Fresh
                || self.visuals_suspended()
            { return None; }
            if self.textures.keys().filter(|key| key.ends_with(SUFFIX)).count() >= RETAINED_THUMBNAILS {
                let oldest = self.textures.iter().filter(|(key, _)| key.ends_with(SUFFIX))
                    .min_by_key(|(_, (_, _, used))| *used).map(|(key, _)| key.clone());
                if let Some(oldest) = oldest && let Some((_, bytes, _)) = self.textures.remove(&oldest) {
                    self.used = self.used.saturating_sub(bytes);
                }
            }
        }
        self.texture_source(key, PictureSource::StickerPreview(url), 64)
    }
    pub(super) fn chat_sticker_texture(&mut self, url: &str) -> Option<TextureHandle> {
        if !url.ends_with(".json") { return self.texture_sized(url, 128); }
        self.texture_source(image_key(url, 128), PictureSource::StickerPreview(url.into()), 128)
    }
    pub(super) fn sticker_preview_error(&self, sticker: &notdiscord_core::ChatSticker) -> Option<&str> {
        let url = sticker.sticker_source(64)?;
        if sticker.format_type == 3 && self.textures.contains_key(&image_key(&url, 128)) { return None; }
        let key = format!("{url}{STICKER_PREVIEW_SUFFIX}");
        self.failed.get(&key).map(|(_, error)| error.as_str()).or_else(|| {
            (!self.textures.contains_key(&key) && !self.pending.contains(&key)
                && self.failures.state(&key, false, false, false) != admission::State::Fresh)
                .then_some("Miniatura no disponible.")
        })
    }
    pub(super) fn retry_sticker_preview(&mut self, sticker: &notdiscord_core::ChatSticker) {
        let Some(url) = sticker.sticker_source(64) else { return };
        let key = format!("{url}{STICKER_PREVIEW_SUFFIX}");
        if !self.pending.contains(&key) {
            self.failed.remove(&key);
            self.failures.retry(key);
        }
    }
    /// Only a path explicitly supplied by the local file picker/paste flow may use this entry point.
    pub fn texture_path(&mut self, path: &Path, width: u32) -> Option<TextureHandle> {
        let source_id = format!("local:{}", path.to_string_lossy());
        if self.local_sources.len() >= 128 && !self.local_sources.contains_key(&source_id) {
            if let Some(old) = self.local_sources.keys().next().cloned() {
                self.local_sources.remove(&old);
            }
        }
        self.local_sources
            .insert(source_id.clone(), path.to_owned());
        self.texture_source(
            image_key(&source_id, width),
            PictureSource::Local(path.to_owned()),
            side_bucket(width),
        )
    }
    fn texture_source(
        &mut self,
        key: String,
        source: PictureSource,
        side: u32,
    ) -> Option<TextureHandle> {
        if let Some(texture) = self.cached_texture(&key) {
            return Some(texture);
        }
        // Failures remain explicit until Retry; silently re-fetching an expired URL forever is misleading.
        if !self.failed.contains_key(&key)
            && self.failures.state(&key, false, false, false) == admission::State::Fresh
            && !self.pending.contains(&key)
            && self.pending.len() < 64
            && !self.visuals_suspended()
        {
            let request = PictureRequest {
                generation: self.image_generation.load(Ordering::Acquire),
                key: key.clone(),
                source,
                side,
            };
            if self.request.try_send(request).is_ok() {
                self.failures.admitted(&key);
                self.pending.insert(key);
            }
        }
        None
    }
    fn cached_texture(&mut self, key: &str) -> Option<TextureHandle> {
        self.clock += 1;
        if let Some((key_large, texture)) = &self.large {
            if key_large == key {
                return Some(texture.clone());
            }
        }
        if let Some((t, _, at)) = self.textures.get_mut(key) {
            *at = self.clock;
            return Some(t.clone());
        }
        None
    }
    pub(super) fn cached_preview(&mut self, url: &str, width: u32) -> Option<TextureHandle> {
        self.cached_texture(&image_key(url, width))
    }
    pub fn image_error(&self, url: &str, width: u32) -> Option<&str> {
        if !allowed(url) && !notdiscord_core::parsing::gif_page(url) {
            return Some("Origen de imagen no permitido o no disponible.");
        }
        self.failed
            .get(&image_key(url, width))
            .map(|(_, message)| message.as_str())
            .or_else(|| (self.failures.state(&image_key(url,width),false,false,false)==admission::State::CapacityDeferred)
                .then_some("Carga aplazada por el registro local de fallos. Reintentar autoriza sólo esta imagen."))
    }
    pub fn path_error(&self, path: &Path, width: u32) -> Option<&str> {
        self.failed
            .get(&image_key(
                &format!("local:{}", path.to_string_lossy()),
                width,
            ))
            .map(|(_, message)| message.as_str())
            .or_else(|| (self.failures.state(&image_key(&format!("local:{}",path.to_string_lossy()),width),false,false,false)==admission::State::CapacityDeferred)
                .then_some("Lectura aplazada por el registro local de fallos. Reintentar autoriza sólo este archivo."))
    }
    pub fn retry(&mut self, url: &str, width: u32) {
        let key=image_key(url,width);
        if self.pending.contains(&key) { return; }
        self.failed.remove(&key);
        self.failures.retry(key);
        self.custom_animations.retry(url);
    }
    pub(super) fn preview_link_expired(&self, url: &str, width: u32) -> bool {
        self.failed.get(&image_key(url, width)).is_some_and(|(_, error)| {
            [reqwest::StatusCode::FORBIDDEN, reqwest::StatusCode::NOT_FOUND]
                .into_iter().any(|status| http_image_error(status).as_ref() == Some(error))
        })
    }
    pub(super) fn retry_preview(&mut self, url: &str, width: u32) {
        if !self.pending.contains(&image_key(url, width)) {
            gif_source::retry(url);
            self.retry(url, width);
        }
    }
    pub fn retry_path(&mut self, path: &Path, width: u32) {
        let key=image_key(&format!("local:{}",path.to_string_lossy()),width);
        if self.pending.contains(&key) { return; }
        self.failed.remove(&key);self.failures.retry(key);
    }
    pub fn paste_bitmap(&self, channel: &str, account: &str, generation:u64, operation:&str, root: PathBuf) -> Result<(), String> {
        self.paste_request
            .try_send((channel.into(), account.into(), generation, operation.into(), root))
            .map_err(|_| {
                "Ya se están preparando imágenes del portapapeles. Espera un momento.".into()
            })
    }
    pub fn take_pasted(&self) -> Vec<PastedAttachment> {
        self.paste_ready.try_iter().collect()
    }
    pub fn image(
        &mut self,
        ui: &mut egui::Ui,
        url: &str,
        size: Vec2,
        round: bool,
    ) -> egui::Response {
        let response=self.image_inner(ui,url,size,round);
        super::autoscroll::exclude(ui,response.rect);
        response
    }
    fn image_inner(
        &mut self, ui:&mut egui::Ui, url:&str, size:Vec2, round:bool,
    )->egui::Response {
        if !ui.is_rect_visible(egui::Rect::from_min_size(ui.cursor().min, size)) {
            return ui.allocate_exact_size(size, egui::Sense::click()).1;
        }
        if let Some(t) =
            self.texture_sized(url, (size.x * ui.ctx().pixels_per_point()).ceil() as u32)
        {
            ui.add(
                egui::Image::new(&t)
                    .fit_to_exact_size(size)
                    .corner_radius(if round { size.x / 2. } else { 5. })
                    .sense(egui::Sense::click()),
            )
        } else {
            Self::pending_image(ui, size, round)
        }
    }
    pub(super) fn pending_image(ui: &mut egui::Ui, size: Vec2, round: bool) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        ui.painter().rect_filled(rect, if round { size.x / 2. } else { 5. }, ui.visuals().faint_bg_color);
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "◌",
            egui::FontId::proportional(size.y * 0.45), ui.visuals().weak_text_color());
        response
    }
    pub fn stop(&mut self) {
        self.image_generation.fetch_add(1, Ordering::AcqRel);
        self.pending.clear();
        self.stop_animation();
        self.large = None;
    }
    pub(super) fn stop_animation(&mut self) {
        if self.animation.is_some() || self.animation_pending.is_some() {
            self.animation_generation.fetch_add(1, Ordering::AcqRel);
        }
        self.animation = None;
        self.animation_pending = None;
        self.animation_failed = None;
        self.animation_intent = None;
        while self.animation_ready.try_recv().is_ok() {}
    }
    pub(super) fn stop_animation_for(&mut self, url: &str, surface: GifSurface) {
        if self.animation_matches(url, surface) {
            self.stop_animation();
        }
    }
    pub(super) fn stop_picker_hover(&mut self) {
        if self.animation_intent.as_ref().is_some_and(|intent| intent.surface == GifSurface::PickerHover) {
            self.stop_animation();
        }
    }
    fn animation_matches(&self, url: &str, surface: GifSurface) -> bool {
        self.animation_intent.as_ref().is_some_and(|intent| {
            intent.url == url && intent.surface == surface
        })
    }
    pub(super) fn animation_occupied(&self) -> bool {
        self.animation_intent.as_ref().is_some_and(|intent| {
            intent.surface != GifSurface::PickerHover && self.animation_error(&intent.url).is_none()
        })
    }
    pub(super) fn visual_suspension(&self) -> Arc<AtomicBool> { self.visual_suspended.clone() }
    pub(super) fn visuals_suspended(&self) -> bool { self.visual_suspended.load(Ordering::Acquire) }
    pub(super) fn set_visual_suspended(&mut self, suspended: bool) {
        if self.visual_suspended.swap(suspended, Ordering::AcqRel) == suspended { return; }
        if suspended {
            let resume = self.animation_intent.take().filter(|intent| {
                intent.surface != GifSurface::PickerHover && self.animation_error(&intent.url).is_none()
            });
            self.stop();
            self.animation_intent = resume;
            self.custom_animations.clear();
        }
    }
    pub(super) fn release_viewer(&mut self, url: &str, local: Option<&Path>) {
        let source = local.map(|path| format!("local:{}", path.to_string_lossy()))
            .unwrap_or_else(|| url.to_owned());
        let key = image_key(&source, 1600);
        if let Some((_, bytes, _)) = self.textures.remove(&key) {
            self.used = self.used.saturating_sub(bytes);
        }
        self.failed.remove(&key);
        self.local_sources.remove(&source);
    }
    /// Session replacement releases retained capacities and private image
    /// textures. Ordinary navigation still uses stop() to preserve its LRU.
    pub fn clear_account(&mut self) {
        self.stop();
        gif_source::clear_session();
        self.custom_animations.clear_account();
        self.textures = HashMap::new();
        self.deleted_previews = deleted_preview::Cache::default();
        self.pending = HashSet::new();
        self.failed = HashMap::new();
        self.failures = admission::Failures::default();
        self.local_sources = HashMap::new();
        self.avatar_sources = HashMap::new();
        self.media_geometry = HashMap::new();
        self.used = 0;
        *self.avatar_cache.lock().unwrap_or_else(|e| e.into_inner()) = None;
        while self.ready.try_recv().is_ok() {}
        while self.animation_ready.try_recv().is_ok() {}
    }
    pub fn configure_avatar_cache(&mut self, base: &Path, account: &str) {
        let cache = AvatarCache::open(base, account).ok().map(Arc::new);
        *self.avatar_cache.lock().unwrap_or_else(|e| e.into_inner()) = cache;
    }
    pub(super) fn play_gif(&mut self, url: &str, surface: GifSurface) {
        if self.animation_matches(url, surface)
            && (surface == GifSurface::PickerHover || self.animation_error(url).is_none())
        { return; }
        let start_after = if surface == GifSurface::PickerHover {
            if self.animation_occupied() { return; }
            Instant::now() + Duration::from_millis(250)
        } else {
            gif_source::retry(url);
            Instant::now()
        };
        self.stop_animation();
        self.animation_seen = true;
        self.animation_intent = Some(GifIntent { url: url.into(), surface, start_after });
    }
    pub(super) fn promote_animation_to_viewer(&mut self, url: &str) {
        if self.animation_active(url, GifSurface::Chat) {
            self.play_gif(url, GifSurface::Viewer);
        }
    }
    pub(super) fn animation_active(&self, url: &str, surface: GifSurface) -> bool {
        self.animation_matches(url, surface) && self.animation_error(url).is_none()
    }
    pub(super) fn animation_playing(&self, url: &str, surface: GifSurface) -> bool {
        self.animation_active(url, surface) && self.animation.is_some()
    }
    pub fn animation_error(&self, url: &str) -> Option<&str> {
        self.animation_failed
            .as_ref()
            .filter(|(failed, _)| failed == url)
            .map(|(_, error)| error.as_str())
    }
    pub(super) fn gif_error(&self, url: &str, surface: GifSurface) -> Option<&str> {
        self.animation_matches(url, surface).then(|| self.animation_error(url)).flatten()
    }
    pub(super) fn visible_gif(&mut self, ctx: &egui::Context, url: &str, surface: GifSurface) -> Option<TextureHandle> {
        if self.visuals_suspended() || !self.animation_matches(url, surface) { return None; }
        self.animation_seen = true;
        if self.animation_pending.is_none() && self.animation.is_none() && self.animation_error(url).is_none() {
            let wait = self.animation_intent.as_ref()?.start_after.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                ctx.request_repaint_after(wait);
                return None;
            }
            let generation = self.animation_generation.load(Ordering::Acquire);
            match self.animation_request.try_send((generation, url.to_owned(), surface)) {
                Ok(()) => {
                    self.animation_pending = Some((generation, url.to_owned()));
                }
                Err(mpsc::TrySendError::Full(_)) => ctx.request_repaint_after(Duration::from_millis(50)),
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    self.animation_failed = Some((url.to_owned(), "No se pudo iniciar la reproducción del GIF.".into()));
                }
            }
        }
        self.animated(ctx, url)
    }
    fn animated(&mut self, ctx: &egui::Context, url: &str) -> Option<TextureHandle> {
        let a = self.animation.as_mut()?;
        if a.url != url {
            return None;
        }
        self.animation_seen = true;
        let now = Instant::now();
        if a.texture.is_none() {
            let (w, h, pixels, _) = &a.frames[0];
            a.texture = Some(ctx.load_texture(
                "gif-playback",
                ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], pixels),
                TextureOptions::LINEAR,
            ));
            a.started = now;
            a.next = now + a.frames[0].3.max(Duration::from_nanos(1_000_000_000 / 30));
        } else if now >= a.next {
            let (index, remaining) = a.timeline.frame_at(now.saturating_duration_since(a.started));
            if a.index != index {
                let (w, h, pixels, _) = &a.frames[index];
                a.texture.as_mut()?.set_partial(
                    [0, 0], ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], pixels),
                    TextureOptions::LINEAR,
                );
                a.index = index;
            }
            a.next=now+remaining.max(Duration::from_nanos(1_000_000_000/30));
        }
        ctx.request_repaint_after(a.next.saturating_duration_since(Instant::now()));
        a.texture.clone()
    }
    pub fn animated_emoji(&mut self, ctx: &egui::Context, url: &str) -> Option<TextureHandle> {
        if self.visuals_suspended() { return None; }
        self.custom_animations.texture(ctx, url)
    }
    pub(super) fn custom_emoji_deferred(&self, url: &str) -> bool { self.custom_animations.deferred(url) }
    pub(super) fn retry_custom_emoji(&mut self, url: &str) { self.custom_animations.retry(url); }
    pub fn custom_emoji_playing(&self) -> bool {
        self.message_animation.unwrap_or(false)
    }
    pub(super) fn has_emoji_section(&self) -> bool { !self.emoji_sections.is_empty() }
    pub(super) fn has_emoji_scope(&self) -> bool { self.has_emoji_section() || self.message_animation.is_some() }
    pub(super) fn begin_emoji_section(&mut self) { self.emoji_sections.push(EmojiSection::default()); }
    pub(super) fn include_emoji_section_hover(&mut self, hovered_visible: bool) {
        if let Some(section)=self.emoji_sections.last_mut() {section.external_hover |= hovered_visible;}
    }
    pub(super) fn stage_emoji(&mut self, painter: egui::Painter, shape: egui::layers::ShapeIdx, rect: egui::Rect, url: String) {
        if let Some(section)=self.emoji_sections.last_mut() { section.paints.push(EmojiSectionPaint {painter,shape,rect,url}); }
    }
    pub(super) fn end_emoji_section(&mut self, ui: &egui::Ui, rect: egui::Rect) {
        let Some(section)=self.emoji_sections.pop() else {return};
        if let Some(parent)=self.emoji_sections.last_mut() { parent.external_hover |= section.external_hover; parent.paints.extend(section.paints); return; }
        let hovered=ui.is_enabled() && !ui.ctx().input(|input|input.viewport().minimized.unwrap_or(false))
            && (section.external_hover || ui.rect_contains_pointer(rect.intersect(ui.clip_rect())));
        if !hovered {return;}
        for painted in section.paints {
            if !painted.rect.intersects(painted.painter.clip_rect()) {continue;}
            if let Some(texture)=self.custom_animations.texture(ui.ctx(),&painted.url) {
                painted.painter.set(painted.shape,egui::Shape::image(texture.id(),painted.rect,
                    egui::Rect::from_min_max(egui::Pos2::ZERO,egui::pos2(1.,1.)),egui::Color32::WHITE));
            }
        }
    }
    pub fn begin_message(&mut self, hovered_visible: bool) {
        self.message_animation = Some(hovered_visible);
    }
    pub fn end_message(&mut self) {
        self.message_animation = None;
    }
    pub fn begin_frame(&mut self) {
        self.animation_seen = false;
        self.message_animation = None;
        self.emoji_sections.clear();
        self.custom_animations.begin_frame();
    }
    pub fn finish_frame(&mut self, minimized: bool) {
        self.set_visual_suspended(minimized);
        self.custom_animations.finish_frame(minimized);
        let release_invisible = self.animation_failed.is_none()
            || self.animation_intent.as_ref().is_some_and(|intent| intent.surface == GifSurface::PickerHover);
        if !minimized && !self.animation_seen && release_invisible
            && (self.animation_intent.is_some() || self.animation.is_some())
        {
            self.stop_animation();
        }
    }
}
#[cfg(test)]
fn decode_animation_bytes(bytes: &[u8], cancelled: impl Fn() -> bool) -> DecodedAnimation {
    decode_animation_checked(bytes, cancelled).unwrap_or_default()
}
#[cfg(test)]
fn decode_animation_checked(
    bytes: &[u8],
    cancelled: impl Fn() -> bool,
) -> Result<DecodedAnimation, String> {
    decode_animation_for(bytes, GifSurface::Chat, cancelled)
}
fn decode_animation_for(
    bytes: &[u8],
    surface: GifSurface,
    cancelled: impl Fn() -> bool,
) -> Result<DecodedAnimation, String> {
    if bytes.starts_with(b"RIFF"){return webp_animation::decode(bytes,surface,cancelled);}
    decode_gif(Cursor::new(bytes), surface, cancelled)
}
fn decode_gif(
    mut reader: impl BufRead + Seek,
    surface: GifSurface,
    cancelled: impl Fn() -> bool,
) -> Result<DecodedAnimation, String> {
    let Ok(mut scan) = gif::DecodeOptions::new().read_info(&mut reader) else {
        return Err("Decodificación GIF: cabecera no válida o archivo incompatible.".into());
    };
    let (w, h) = (scan.width() as u32, scan.height() as u32);
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return Err("Presupuesto local GIF: máximo 1024 píxeles por lado.".into());
    }
    let mut count = 0;
    loop {
        if cancelled() {
            return Err("Carga del GIF cancelada.".into());
        }
        match scan.next_frame_info() {
            Ok(Some(frame)) => {
                if frame.width == 0
                    || frame.height == 0
                    || frame.width > 1024
                    || frame.height > 1024
                    || frame.left as u32 >= w
                    || frame.top as u32 >= h
                {
                    return Err("Decodificación GIF: dimensiones de fotograma no válidas.".into());
                }
                count += 1;
                if count > 400 || w as u64 * h as u64 * count as u64 > 64_000_000 {
                    return Err("Presupuesto local GIF: máximo 400 fotogramas y 64 millones de píxeles procesados.".into());
                }
            }
            Ok(None) => break,
            Err(_) => return Err("Decodificación GIF: datos de fotograma dañados.".into()),
        }
    }
    if count == 0 {
        return Err("Decodificación GIF: no contiene fotogramas.".into());
    }
    let (target_w, target_h) = surface.frame_size(w, h, count);
    if target_w as usize * target_h as usize * 4 * count > BUDGET {
        return Err("Presupuesto local GIF: máximo 8 MiB de fotogramas reducidos.".into());
    }
    drop(scan);
    reader.rewind().map_err(|_| "No se pudo volver a leer el GIF descargado.")?;
    let Ok(dec) = image::codecs::gif::GifDecoder::new(reader) else {
        return Err("Decodificación GIF: no se pudo iniciar el decodificador.".into());
    };
    let mut frames = Vec::with_capacity(count);
    let mut decoded_frames = dec.into_frames();
    loop {
        if cancelled() {
            return Err("Carga del GIF cancelada.".into());
        }
        let Some(frame) = decoded_frames.next() else { break; };
        if frames.len() >= count {
            return Err("Carga del GIF cancelada o fotogramas inesperados.".into());
        }
        let Ok(f) = frame else { return Err("Decodificación GIF: datos de imagen dañados.".into()) };
        let delay = f.delay().numer_denom_ms();
        let delay = animation_clock::source_delay(delay.0,delay.1);
        let image = f.into_buffer();
        if image.width() != w || image.height() != h {
            return Err("Decodificación GIF: dimensiones inconsistentes.".into());
        }
        let pixels = if (target_w, target_h) == (w, h) {
            image.into_raw()
        } else {
            let mut thumbnail = vec![0; target_w as usize * target_h as usize * 4];
            for y in 0..target_h {
                for x in 0..target_w {
                    let source = (((y * h / target_h) * w + x * w / target_w) * 4) as usize;
                    let destination = ((y * target_w + x) * 4) as usize;
                    thumbnail[destination..destination + 4]
                        .copy_from_slice(&image.as_raw()[source..source + 4]);
                }
            }
            thumbnail
        };
        frames.push((target_w, target_h, pixels, delay));
    }
    if frames.len() != count {
        Err("Decodificación GIF: secuencia incompleta.".into())
    } else {
        Ok(DecodedAnimation { canvas: (w, h), frames })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lottie_previews_are_serial_and_only_retry_on_demand() {
        use super::{PictureSource, Pictures};
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (send, receive) = std::sync::mpsc::sync_channel(4);
        pictures.request = send;
        let sticker = notdiscord_core::ChatSticker {
            id: "42".into(), name: "Happy".into(), format_type: 3,
        };
        let url = sticker.sticker_source(64).unwrap();
        assert_eq!(url, "https://cdn.discordapp.com/stickers/42.json");
        assert!(sticker.preview_url().is_none(), "the generic bitmap path cannot read Lottie");
        assert!(pictures.sticker_preview(&sticker).is_none());
        let request = receive.try_recv().unwrap();
        assert_eq!(request.side, 64);
        assert!(matches!(request.source, PictureSource::StickerPreview(ref source) if *source == url));
        let mut other = sticker.clone();
        other.id = "43".into();
        pictures.sticker_preview(&other);
        assert!(receive.try_recv().is_err());
        pictures.pending.remove(&request.key);
        pictures.record_failure(request.key, "fallo simulado".into());
        pictures.sticker_preview(&sticker);
        assert!(receive.try_recv().is_err());
        assert!(pictures.sticker_preview_error(&sticker).is_some());
        pictures.retry_sticker_preview(&sticker);
        assert!(pictures.sticker_preview_error(&sticker).is_none());
        let image = pictures.seed_sized_fixture(&ctx, &url, 128);
        assert_eq!(pictures.chat_sticker_texture(&url).unwrap().id(), image);
        assert_eq!(pictures.sticker_preview(&sticker).unwrap().id(), image);
        assert!(receive.try_recv().is_err(), "reuse the existing chat texture");
        other.id = "../".into();
        assert!(other.sticker_source(64).is_none());
    }
    #[test]
    fn failure_reason_eviction_and_viewer_release_do_not_readmit_downloads() {
        let mut pictures=super::Pictures::new(egui::Context::default());
        for n in 0..1000 { pictures.record_failure(super::image_key(&format!("https://cdn.discordapp.com/synthetic-{n}.png"),384),"Synthetic failure".into()); }
        let url="https://cdn.discordapp.com/synthetic-0.png";
        let key=super::image_key(url,384);
        assert!(!pictures.failed.contains_key(&key),"old reason was evicted");
        for _ in 0..1000 {
            assert!(pictures.texture_sized(url,384).is_none());
            assert!(pictures.pending.is_empty(),"hover cannot emit after eviction");
        }
        pictures.release_viewer(url,None);
        assert!(pictures.texture_sized(url,384).is_none());assert!(pictures.pending.is_empty());
        assert!(pictures.image_error(url,384).is_some());
        // Retry grants only this key. Inspect the admission before queueing so
        // this test never touches an external transport.
        pictures.retry(url,384);
        assert_eq!(pictures.failures.state(&key,false,false,false),super::admission::State::Fresh);
        assert_ne!(pictures.failures.state(&super::image_key("https://cdn.discordapp.com/synthetic-1.png",384),false,false,false),super::admission::State::Fresh);
    }
    use super::*;
    #[test]
    fn call_emoji_poster_reuses_cached_pixels_and_admits_only_one_size() {
        use crate::ui::EmojiRasterWidth;
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (request, queued) = mpsc::sync_channel(8);
        pictures.request = request;
        let url = "https://cdn.discordapp.com/emojis/401.webp?size=48";
        let reduced = EmojiRasterWidth { requested: 64, full: 100 };
        let normal = EmojiRasterWidth { requested: 100, full: 100 };

        assert!(pictures.emoji_poster(url, reduced).is_none());
        let first = queued.try_recv().unwrap();
        assert_eq!(first.side, 64);
        assert!(pictures.emoji_poster(url, normal).is_none());
        assert!(queued.try_recv().is_err());
        pictures.pending.remove(&first.key);
        let id = pictures.seed_sized_fixture(&ctx, url, 64);
        assert_eq!(pictures.emoji_poster(url, normal).unwrap().id(), id);
        assert_eq!(pictures.emoji_poster(url, reduced).unwrap().id(), id);
        assert!(queued.try_recv().is_err(), "A small completed source needs no second download");
        assert_eq!(pictures.textures.len(), 1);

        let failed = "https://cdn.discordapp.com/emojis/402.webp?size=32";
        pictures.record_failure(image_key(failed, 64), "Synthetic failure".into());
        assert!(pictures.emoji_poster(failed, normal).is_none());
        assert!(pictures.emoji_poster_failed(failed, normal));
        assert!(queued.try_recv().is_err(), "Changing quality cannot retry a failed source");
    }
    #[test]
    fn closing_viewer_releases_full_texture_and_local_source_but_keeps_chat_thumbnail() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let url = "offline-viewer-fixture";
        pictures.seed_sized_fixture(&ctx, url, 384);
        pictures.seed_sized_fixture(&ctx, url, 1600);
        assert_eq!(pictures.used, 32);
        pictures.stop();
        pictures.release_viewer(url, None);
        assert_eq!(pictures.used, 16);
        assert!(pictures.textures.contains_key(&image_key(url, 384)));
        assert!(!pictures.textures.contains_key(&image_key(url, 1600)));
        let path = PathBuf::from("synthetic-unsent-image.png");
        let source = format!("local:{}", path.to_string_lossy());
        pictures.seed_sized_fixture(&ctx, &source, 1600);
        pictures.local_sources.insert(source.clone(), path.clone());
        pictures.release_viewer("", Some(&path));
        assert_eq!(pictures.used, 16);
        assert!(!pictures.local_sources.contains_key(&source));
    }
    #[test]
    fn gif_errors_distinguish_decoding_from_local_budget_and_proxy_origins() {
        assert!(decode_animation_checked(b"not a GIF",||false).unwrap_err().starts_with("Decodificación"));
        let mut bytes=Vec::new();
        {
            let mut encoder=gif::Encoder::new(&mut bytes,2048,1,&[0,0,0,255,255,255]).unwrap();
            let frame=gif::Frame { width:2048,height:1,buffer:std::borrow::Cow::Owned(vec![0;2048]),..Default::default() };
            encoder.write_frame(&frame).unwrap();
        }
        assert!(decode_animation_checked(&bytes,||false).unwrap_err().starts_with("Presupuesto local"));
        assert!(allowed("https://images-ext-2.discordapp.net/external/synthetic/https/media.tenor.com/example.gif"));
        assert!(!allowed("https://images-ext-2.discordapp.net.evil.invalid/external/example.gif"));
        assert!(!allowed("https://:secret@cdn.discordapp.com/example.gif"));
        let forbidden=http_image_error(reqwest::StatusCode::FORBIDDEN).unwrap();
        let missing=http_image_error(reqwest::StatusCode::NOT_FOUND).unwrap();
        assert!(forbidden.contains("401/403") && missing.contains("404/410"));
        assert!(missing.contains("caducado") && !missing.contains("ya no está disponible"));
    }
    #[test]
    fn gif_resolution_prefers_animation_and_uses_metadata_without_loading_the_page() {
        let html = r#"<meta property="og:image" content="https://static.klipy.com/thumb.png"><script>{"contentUrl":"https:\/\/static.klipy.com\/movie.mp4"}</script><script>{"contentUrl":"https:\/\/static.klipy.com\/movie.gif"}</script>"#;
        assert_eq!(
            media_from_html(html).as_deref(),
            Some("https://static.klipy.com/movie.gif")
        );
        let page = format!("https://klipy.com/gifs/fixture-{}", uuid::Uuid::new_v4());
        assert!(remember_source(
            &page,
            "https://static.klipy.com/fixture.gif"
        ));
        assert!(!remember_source(
            &page,
            "https://static.klipy.com/fixture.gif"
        ));
        assert_eq!(
            resolved_url(&page).as_deref(),
            Some("https://static.klipy.com/fixture.gif")
        );
        let stale = "https://static.klipy.com/fixture.gif";
        gif_source::invalidate(&page, stale, "HTTP 404");
        assert!(!remember_source(&page, stale));
        assert_eq!(gif_source::resolve(&page, gif_source::Want::Animation, || false).unwrap_err(), "HTTP 404");
        let replacement = "https://static.klipy.com/updated-fixture.gif";
        assert!(remember_source(&page, replacement));
        assert_eq!(resolved_url(&page).as_deref(), Some(replacement));
    }
    #[test]
    fn stopping_gif_leaves_still_work_intact_and_playback_reuses_its_texture() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (send, receive) = mpsc::channel();
        pictures.animation_ready = receive;
        let url = "https://cdn.discordapp.com/synthetic.gif";
        let generation = pictures.animation_generation.load(Ordering::Acquire);
        pictures.animation_pending = Some((generation, url.into()));
        send.send((generation, url.into(), Ok(decode_animation_bytes(&gif_frames(2, 2000), || false)))).unwrap();
        pictures.poll(&ctx);
        let texture = pictures.animated(&ctx, url).unwrap().id();
        let animation = pictures.animation.as_mut().unwrap();
        animation.started = Instant::now() - Duration::from_secs(30);
        animation.next = Instant::now();
        let message = notdiscord_core::models::ChatMessage { channel_id: "10".into(), id: "20".into(), ..Default::default() };
        pictures.begin_message_preview(&message);
        let frame = pictures.animated(&ctx, url).unwrap();
        assert_eq!(frame.id(), texture);
        assert_eq!(pictures.animation.as_ref().unwrap().index, 1);
        pictures.remember_message_preview(&ctx, url, url, &frame);
        pictures.end_message_preview();
        let deleted = notdiscord_core::models::ChatMessage { deleted: true, ..message };
        pictures.begin_message_preview(&deleted);
        assert_ne!(pictures.deleted_message_preview(url, url).unwrap().id(), texture);
        pictures.end_message_preview();
        pictures.pending.insert("still-image-fixture".into());
        let image_generation = pictures.image_generation.load(Ordering::Acquire);
        pictures.stop_animation();
        assert!(pictures.animation.is_none());
        assert!(pictures.pending.contains("still-image-fixture"));
        assert_eq!(pictures.image_generation.load(Ordering::Acquire), image_generation);
    }
    #[test]
    fn animation_errors_are_visible_and_stale_completions_do_not_restore_them() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (send, receive) = mpsc::channel();
        pictures.animation_ready = receive;
        pictures.animation_pending = Some((0, "fixture".into()));
        send.send((0, "fixture".into(), Err("Fixture GIF failure".into())))
            .unwrap();
        pictures.poll(&ctx);
        assert_eq!(
            pictures.animation_error("fixture"),
            Some("Fixture GIF failure")
        );
        assert!(pictures.animation_pending.is_none());
        pictures.stop();
        send.send((0, "fixture".into(), Err("Stale failure".into())))
            .unwrap();
        pictures.poll(&ctx);
        assert!(pictures.animation_error("fixture").is_none());
    }
    #[test]
    fn only_visible_surfaces_start_or_keep_a_decode_and_full_view_supersedes_chat() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (request, queued) = mpsc::sync_channel(1);
        pictures.animation_request = request;
        let (done, ready) = mpsc::channel();
        pictures.animation_ready = ready;
        let url = "https://cdn.discordapp.com/synthetic.gif";

        pictures.play_gif(url, GifSurface::Chat);
        assert!(queued.try_recv().is_err());
        pictures.begin_frame();
        assert!(pictures.visible_gif(&ctx, url, GifSurface::Picker).is_none());
        assert!(pictures.visible_gif(&ctx, url, GifSurface::Chat).is_none());
        let (old, _, surface) = queued.try_recv().unwrap();
        assert_eq!(surface, GifSurface::Chat);
        pictures.finish_frame(false);

        pictures.begin_frame();
        pictures.promote_animation_to_viewer(url);
        assert!(pictures.visible_gif(&ctx, url, GifSurface::Viewer).is_none());
        let (full, _, surface) = queued.try_recv().unwrap();
        assert_eq!(surface, GifSurface::Viewer);
        assert_ne!(old, full);
        pictures.finish_frame(false);

        pictures.begin_frame();
        pictures.finish_frame(false);
        assert!(pictures.animation_pending.is_none());
        assert!(!pictures.animation_occupied());
        done.send((full, url.into(), Ok(decode_animation_bytes(&gif_frames(2, 10), || false)))).unwrap();
        pictures.poll(&ctx);
        assert!(pictures.animation.is_none());
    }
    #[test]
    fn rapid_hover_reuses_a_busy_queue_and_cannot_evict_manual_playback() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (request, queued) = mpsc::sync_channel(1);
        pictures.animation_request = request;
        let old_url = "https://cdn.discordapp.com/synthetic-1.gif";
        let new_url = "https://cdn.discordapp.com/synthetic-2.gif";
        pictures.play_gif(old_url, GifSurface::PickerHover);
        assert!(pictures.visible_gif(&ctx, old_url, GifSurface::PickerHover).is_none());
        assert!(queued.try_recv().is_err(), "A passing pointer does not admit a download");
        pictures.animation_intent.as_mut().unwrap().start_after = Instant::now();
        pictures.visible_gif(&ctx, old_url, GifSurface::PickerHover);
        pictures.play_gif(new_url, GifSurface::Picker);
        pictures.visible_gif(&ctx, new_url, GifSurface::Picker);
        assert!(pictures.animation_active(new_url, GifSurface::Picker));
        assert!(pictures.gif_error(new_url, GifSurface::Picker).is_none());
        let (old, _, _) = queued.try_recv().unwrap();
        pictures.play_gif(old_url, GifSurface::PickerHover);
        pictures.visible_gif(&ctx, new_url, GifSurface::Picker);
        let (new, url, surface) = queued.try_recv().unwrap();
        assert_ne!(old, new);
        assert_eq!(url, new_url);
        assert_eq!(surface, GifSurface::Picker);
    }
    #[test]
    fn viewer_decodes_original_pixels_when_possible_and_stays_within_the_frame_budget() {
        let mut bytes = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut bytes, 640, 480, &[255, 0, 0, 0, 0, 255]).unwrap();
            for index in 0..2 {
                encoder.write_frame(&gif::Frame {
                    width: 640, height: 480, buffer: Cow::Owned(vec![index; 640 * 480]),
                    ..Default::default()
                }).unwrap();
            }
        }
        let viewer = decode_animation_for(&bytes, GifSurface::Viewer, || false).unwrap();
        let chat = decode_animation_for(&bytes, GifSurface::Chat, || false).unwrap();
        assert_eq!(viewer.canvas, chat.canvas);
        assert_eq!((viewer[0].0, viewer[0].1), (640, 480));
        assert!(chat[0].2.len() < viewer[0].2.len());
        for (surface, budget) in [(GifSurface::Viewer, BUDGET), (GifSurface::PickerHover, BUDGET / 4)] {
            for (width, height, count) in [(400, 400, 400), (1024, 1024, 60), (1, 1024, 400), (1024, 1, 400)] {
                let (w, h) = surface.frame_size(width, height, count);
                assert!(w > 0 && w <= width && h > 0 && h <= height);
                assert!(w as usize * h as usize * 4 * count <= budget);
            }
        }
    }
    #[test]
    fn avatar_sources_share_size_variants_and_keep_signatures() {
        let person = |size| notdiscord_core::models::Person {
            id: "10".into(),
            name: "Fixture".into(),
            avatar_url: Some(format!(
                "https://cdn.discordapp.com/avatars/10/hash.png?size={size}&ex=signature"
            )),
            ..Default::default()
        };
        assert_eq!(avatar_source(&person(32)), avatar_source(&person(256)));
        assert!(avatar_source(&person(32)).contains("ex=signature"));
        assert!(avatar_source(&person(32)).contains("size=256"));
        assert_eq!(
            avatar_uv(egui::vec2(200., 100.)).size(),
            egui::vec2(0.5, 1.)
        );
        assert_eq!(
            avatar_uv(egui::vec2(100., 200.)).size(),
            egui::vec2(1., 0.5)
        );
        let url = "https://cdn.discordapp.com/avatars/10/hash.png?ex=ff&is=10&hm=keep&size=256";
        for (physical, expected) in [(40, "64"), (80, "128"), (384, "512")] {
            let request = url::Url::parse(&avatar_download_url(url, physical)).unwrap();
            let pairs: HashMap<_, _> = request.query_pairs().collect();
            assert_eq!(pairs["size"], expected);
            assert_eq!(pairs["ex"], "ff");
            assert_eq!(pairs["is"], "10");
            assert_eq!(pairs["hm"], "keep");
        }
    }
    #[test]
    fn compact_avatars_follow_physical_dpi_without_sharing_profile_or_viewer_decodes() {
        for (physical,expected) in [(24,32),(40,64),(80,128),(160,128),(384,128)] {
            assert_eq!(avatar_decode_side(physical,false),expected);
        }
        assert_eq!(avatar_decode_side(88,true),512);
        let source="https://cdn.discordapp.com/avatars/10/hash.png?size=256&hm=keep";
        assert_ne!(avatar_texture_key(source,128,false),avatar_texture_key(source,512,true));
        let compact=avatar_download_url(source,128);let profile=avatar_download_url(source,512);let viewer=avatar_download_url(source,2048);
        assert!(compact.contains("size=128"));assert!(profile.contains("size=512"));assert!(viewer.contains("size=2048"));
        for url in [compact,profile,viewer] {assert!(url.contains("hm=keep"));}
        // Dimension arithmetic only: halving each axis leaves one quarter of
        // RGBA pixels; this is not a measurement of process memory.
        assert_eq!((128*128*4)*4,256*256*4);
    }
    #[test]
    fn account_clear_releases_image_caches_and_drops_old_epoch_results() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (send, receive) = mpsc::channel();
        pictures.ready = receive;
        let result = |generation| {
            (
                generation,
                "fixture".into(),
                Ok((1, 1, vec![1, 2, 3, 255])),
                Arc::new(DecodeGate::default()).acquire(|| false).unwrap(),
            )
        };
        send.send(result(0)).unwrap();
        pictures.poll(&ctx);
        pictures
            .failed
            .insert("old".into(), (Instant::now(), "failure".into()));
        pictures
            .avatar_sources
            .insert("42".into(), ("old-url".into(), 0));
        pictures
            .local_sources
            .insert("old-local".into(), PathBuf::from("old"));
        pictures.pending.insert("old".into());
        assert!(pictures.used > 0);
        pictures.clear_account();
        assert_eq!(pictures.used, 0);
        assert_eq!(pictures.textures.capacity(), 0);
        assert_eq!(pictures.failed.capacity(), 0);
        assert_eq!(pictures.avatar_sources.capacity(), 0);
        assert_eq!(pictures.local_sources.capacity(), 0);
        assert_eq!(pictures.pending.capacity(), 0);
        send.send(result(0)).unwrap();
        pictures.poll(&ctx);
        assert!(pictures.textures.is_empty());
        send.send(result(pictures.image_generation.load(Ordering::Acquire)))
            .unwrap();
        pictures.poll(&ctx);
        assert_eq!(pictures.textures.len(), 1);
    }
    #[test]
    fn changed_avatar_releases_unshared_image_and_keeps_shared_users() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let mut first = notdiscord_core::models::Person {
            id: "10".into(),
            name: "Fixture".into(),
            avatar_url: Some("https://cdn.discordapp.com/avatars/10/old.png".into()),
            ..Default::default()
        };
        let old = pictures.remember_avatar(&first);
        let key = image_key(&old, AVATAR_SIDE);
        let texture = ctx.load_texture(
            "fixture-avatar",
            ColorImage::from_rgba_unmultiplied([1, 1], &[20, 40, 60, 255]),
            TextureOptions::LINEAR,
        );
        pictures.textures.insert(key.clone(), (texture, 4, 0));
        pictures.used = 4;
        let mut second = first.clone();
        second.id = "11".into();
        pictures.remember_avatar(&second);
        first.avatar_url = Some("https://cdn.discordapp.com/avatars/10/new.png".into());
        pictures.remember_avatar(&first);
        assert!(pictures.textures.contains_key(&key));
        second.avatar_url = None;
        pictures.remember_avatar(&second);
        assert!(!pictures.textures.contains_key(&key));
        assert_eq!(pictures.used, 0);
        assert!(pictures.pending.is_empty());
    }
    #[test]
    fn avatar_fallback_is_immediate_without_download_and_owner_cache_is_bounded() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let mut person = notdiscord_core::models::Person {
            id: "10".into(),
            name: "Fixture".into(),
            ..Default::default()
        };
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = pictures.avatar(ui, &person, 36.);
                assert_eq!(response.rect.size(), Vec2::splat(36.));
            });
        });
        assert!(pictures.pending.is_empty() && pictures.textures.is_empty());
        person.avatar_url = Some("https://cdn.discordapp.com/avatars/10/stale.png".into());
        ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<HashMap<String, Option<String>>>(egui::Id::new(
                "canonical-avatar-urls",
            ))
            .insert("10".into(), None);
        });
        let _ = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                pictures.avatar(ui, &person, 36.);
            });
        });
        assert!(
            pictures.pending.is_empty(),
            "A stale message author cannot re-download a removed canonical avatar"
        );
        for id in 0..700 {
            pictures.remember_avatar(&notdiscord_core::models::Person {
                id: id.to_string(),
                ..Default::default()
            });
        }
        assert_eq!(pictures.avatar_sources.len(), MAX_AVATAR_USERS);
    }
    #[test]
    fn shared_image_cache_limits_count_as_well_as_bytes() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let (send, receive) = mpsc::channel();
        pictures.ready = receive;
        for index in 0..300 {
            let key = format!("fixture-{index}");
            send.send((
                0,
                key,
                Ok((1, 1, vec![10, 20, 30, 255])),
                Arc::new(DecodeGate::default()).acquire(|| false).unwrap(),
            ))
            .unwrap();
        }
        pictures.poll(&ctx);
        assert_eq!(pictures.textures.len(), MAX_TEXTURES);
        assert_eq!(pictures.used, MAX_TEXTURES * 4);
        assert!(pictures.used <= BUDGET);
    }
    use std::borrow::Cow;
    fn gif_frames(count: usize, delay: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut bytes, 2, 1, &[255, 0, 0, 0, 0, 255]).unwrap();
            encoder.set_repeat(gif::Repeat::Infinite).unwrap();
            for index in 0..count {
                let mut f = gif::Frame::default();
                f.width = 2;
                f.height = 1;
                f.delay = delay;
                f.buffer = Cow::Owned(vec![(index % 2) as u8; 2]);
                encoder.write_frame(&f).unwrap();
            }
        }
        bytes
    }
    #[test]
    fn keeps_all_four_hundred_frames_and_long_delays() {
        let decoded = decode_animation_bytes(&gif_frames(400, 500), || false);
        assert_eq!(decoded.len(), 400);
        assert_eq!(decoded[0].3, Duration::from_secs(5));
        assert_ne!(decoded[0].2, decoded[1].2);
        assert!(decoded.iter().map(|f| f.2.len()).sum::<usize>() <= 8 * 1024 * 1024);
    }
    #[test]
    fn invalid_over_limit_animation_returns_no_partial_playback() {
        assert!(decode_animation_bytes(&gif_frames(401, 10), || false).is_empty());
        let decoded = decode_animation_bytes(&gif_frames(2, 2000), || false);
        assert_eq!(decoded[0].3, Duration::from_secs(20));
    }
    #[test]
    fn honours_background_disposal() {
        let mut bytes = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut bytes, 2, 1, &[255, 0, 0, 0, 0, 255]).unwrap();
            let mut first = gif::Frame::default();
            first.width = 2;
            first.height = 1;
            first.delay = 10;
            first.dispose = gif::DisposalMethod::Background;
            first.buffer = Cow::Borrowed(&[0, 0]);
            encoder.write_frame(&first).unwrap();
            let mut next = gif::Frame::default();
            next.left = 1;
            next.width = 1;
            next.height = 1;
            next.delay = 10;
            next.buffer = Cow::Borrowed(&[1]);
            encoder.write_frame(&next).unwrap();
        }
        let decoded = decode_animation_bytes(&bytes, || false);
        assert_eq!(decoded.len(), 2);
        assert_eq!(&decoded[1].2[..4], &[0, 0, 0, 0]);
        assert_eq!(&decoded[1].2[4..], &[0, 0, 255, 255]);
    }
    #[test]
    fn cancelled_generation_does_not_publish_partial_animation() {
        assert!(decode_animation_bytes(&gif_frames(20, 10), || true).is_empty());
    }
    #[test]
    fn disallows_untrusted_or_control_character_media() {
        assert!(!allowed("https://example.com/image.png"));
        assert!(!allowed("http://cdn.discordapp.com/a.png"));
        assert!(!allowed("https://cdn.discordapp.com/a\n.png"));
        assert!(!allowed("https://user@cdn.discordapp.com/a.png"));
        assert!(allowed("https://static2.klipy.com/abc.gif"));
    }
    fn png_fixture(width: u32, height: u32) -> Vec<u8> {
        let source = image::RgbaImage::from_pixel(width, height, image::Rgba([25, 50, 75, 128]));
        let mut bytes = Cursor::new(Vec::new());
        source
            .write_to(&mut bytes, image::ImageFormat::Png)
            .unwrap();
        bytes.into_inner()
    }
    #[test]
    fn original_pixels_are_not_silently_reduced_to_viewer_thumbnail() {
        let bytes = png_fixture(2000, 10);
        let original = decode_encoded(&bytes, 8192).expect("original WIC pixels");
        let thumbnail = decode_encoded(&bytes, 384).expect("thumbnail WIC pixels");
        assert_eq!((original.0, original.1), (2000, 10));
        assert_eq!((thumbnail.0, thumbnail.1), (384, 1));
        assert_eq!(original.2[3], 128);
    }
    #[test]
    fn raised_limit_reaches_the_streamed_file_decoder_without_the_old_twenty_five_mib_cutoff() {
        let directory=std::env::temp_dir().join(format!("notdiscord-configured-image-{}",uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&directory).unwrap();
        let png=png_fixture(2,1);
        let length=26*1024*1024;
        // A tiny valid PNG with trailing padding exercises encoded file size
        // separately from pixel dimensions, without a large pixel fixture.
        let source=Cursor::new(&png).chain(std::io::repeat(0).take(length-png.len() as u64));
        let spool=EncodedSpool::copy_from(source,Some(length),50*1024*1024,&directory).unwrap();
        let pixels=decode_file(spool.path(),128).expect("The configured encoded limit must reach WIC too");
        assert_eq!((pixels.0,pixels.1),(2,1));
        drop(spool);
        assert!(EncodedSpool::copy_from(Cursor::new([]),Some(length),25*1024*1024,&directory).is_err());
        std::fs::remove_dir(directory).unwrap();
    }
    #[test]
    fn accepts_images_over_old_five_mib_limit_but_bounds_chunked_downloads() {
        let data = vec![0u8; 5 * 1024 * 1024 + 1];
        assert_eq!(
            response_bytes(Cursor::new(&data), None, MAX_ENCODED)
                .unwrap()
                .len(),
            data.len()
        );
        assert!(response_bytes(Cursor::new([1u8; 33]), None, 32).is_err());
        assert!(response_bytes(Cursor::new([]), Some(33), 32).is_err());
    }
    #[test]
    fn configured_download_limit_updates_workers_and_discards_old_failures_and_completions() {
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        let url = "https://cdn.discordapp.com/attachments/1/2/synthetic.png";
        pictures.seed_sized_fixture(&ctx,url,128);
        let old = pictures.image_generation.load(Ordering::Acquire);
        pictures.pending.insert("old-request".into());
        pictures.failed.insert("old-limit".into(),(Instant::now(),super::super::media_limit::error(25*1024*1024)));
        pictures.animation_pending = Some((0,"old-gif".into()));
        pictures.set_download_limit(50*1024*1024);
        assert_eq!(pictures.download_limit.load(Ordering::Acquire),50*1024*1024);
        assert!(pictures.image_generation.load(Ordering::Acquire)>old);
        assert!(pictures.pending.is_empty() && pictures.failed.is_empty());
        assert!(pictures.animation_pending.is_none());
        assert!(pictures.textures.contains_key(&image_key(url,128)));
        let (send,receive)=mpsc::sync_channel(2);
        pictures.ready=receive;
        let gate=Arc::new(DecodeGate::default());
        send.send((old,"stale".into(),Err("old error".into()),gate.acquire(||false).unwrap())).unwrap();
        pictures.poll(&ctx);
        assert!(!pictures.failed.contains_key("stale"));
        let current=pictures.image_generation.load(Ordering::Acquire);
        pictures.set_download_limit(50*1024*1024);
        assert_eq!(pictures.image_generation.load(Ordering::Acquire),current,"Unchanged limits must not cancel requests every frame");
    }
    #[test]
    fn download_limit_uses_the_selected_boundary_and_error_text_for_known_and_chunked_bodies() {
        for limit in [8,32,1024] {
            assert_eq!(response_bytes(std::io::repeat(7).take(limit),Some(limit),limit).unwrap().len() as u64,limit);
            assert_eq!(response_bytes(std::io::repeat(7).take(limit+1),None,limit).unwrap_err(),super::super::media_limit::error(limit));
            assert_eq!(response_bytes(Cursor::new([]),Some(limit+1),limit).unwrap_err(),super::super::media_limit::error(limit));
        }
    }
    #[test]
    fn static_signed_cdn_links_are_previews_and_expired_links_are_errors() {
        assert!(is_image_url(
            "https://cdn.discordapp.com/attachments/1/2/image.PNG?ex=123&is=456&hm=789"
        ));
        assert!(!is_image_url("https://example.com/image.png"));
        assert!(!is_image_url("https://cdn.discordapp.com/movie.mp4"));
        assert!(!is_image_url("https://cdn.discordapp.com/image.svg"));
        assert!(is_image_url("https://media.discordapp.net/attachments/1/2/opaque?format=webp"));
        assert!(!is_image_url("https://cdn.discordapp.com/thumbnail.gif?format=mp4"));
        assert!(
            http_image_error(reqwest::StatusCode::FORBIDDEN)
                .unwrap()
                .contains("caducado")
        );
        assert!(
            http_image_error(reqwest::StatusCode::NOT_FOUND)
                .unwrap()
                .contains("HTTP 404/410")
        );
        assert!(http_image_error(reqwest::StatusCode::OK).is_none());
    }
    #[test]
    fn explicit_local_attachment_uses_worker_and_decoding_queue_survives_navigation() {
        let root =
            std::env::temp_dir().join(format!("notdiscord-pictures-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("fixture.png");
        std::fs::write(&path, png_fixture(80, 40)).unwrap();
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        assert!(
            pictures
                .texture_sized(&path.to_string_lossy(), 128)
                .is_none(),
            "remote API must reject arbitrary paths"
        );
        assert!(pictures.texture_path(&path, 128).is_none());
        pictures.stop();
        assert!(pictures.texture_path(&path, 128).is_none());
        let deadline = Instant::now() + Duration::from_secs(3);
        let texture = loop {
            pictures.poll(&ctx);
            if let Some(t) = pictures.texture_path(&path, 128) {
                break t;
            }
            assert!(
                Instant::now() < deadline,
                "worker should finish a local fixture after navigation"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(texture.size(), [80, 40]);
        let bad = root.join("bad.png");
        std::fs::write(&bad, b"not a PNG").unwrap();
        pictures.texture_path(&bad, 128);
        while pictures.path_error(&bad, 128).is_none() {
            pictures.poll(&ctx);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(bad).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn actual_workers_keep_one_bitmap_with_a_slow_consumer_and_cancel_waiters_on_account_clear() {
        let root = std::env::temp_dir().join(format!(
            "notdiscord-image-admission-{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir(&root).unwrap();
        let image = png_fixture(1600, 1200);
        let paths: Vec<_> = (0..3)
            .map(|index| {
                let path = root.join(format!("{index}.png"));
                std::fs::write(&path, &image).unwrap();
                path
            })
            .collect();
        drop(image);
        let ctx = egui::Context::default();
        let mut pictures = Pictures::new(ctx.clone());
        for path in &paths {
            assert!(pictures.texture_path(path, 1600).is_none());
        }
        let first = pictures.ready.recv_timeout(Duration::from_secs(3)).unwrap();
        let (_, _, pixels) = first.2.as_ref().unwrap();
        assert_eq!(pixels.len(), 1600 * 1200 * 4);
        let deadline = Instant::now() + Duration::from_secs(3);
        while pictures.decode_gate.waiting() < 2 {
            assert!(
                Instant::now() < deadline,
                "All remaining producers must wait before decoding"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            pictures.ready.try_recv().is_err(),
            "Blocked senders cannot hide extra decoded bitmaps"
        );
        pictures.clear_account();
        drop(first);
        assert!(pictures.texture_path(&paths[0], 128).is_none());
        let texture = loop {
            pictures.poll(&ctx);
            if let Some(texture) = pictures.texture_path(&paths[0], 128) {
                break texture;
            }
            assert!(
                Instant::now() < deadline,
                "A new epoch must not deadlock behind old results"
            );
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!(texture.size(), [128, 96]);
        assert!(pictures.large.is_none(), "No old large bitmap may reappear");
        drop(pictures);
        for path in paths {
            std::fs::remove_file(path).unwrap();
        }
        std::fs::remove_dir(root).unwrap();
    }
    #[test]
    fn discarded_async_paste_cleans_only_its_owned_temporary() {
        let root = std::env::temp_dir().join(format!(
            "notdiscord-paste-transfer-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&root).unwrap();
        let dropped = root.join("discarded.png");
        std::fs::write(&dropped, b"fixture").unwrap();
        drop(PastedAttachment {
            channel: "200".into(),
            account: "100".into(),
            generation:0,operation:String::new(),
            result: Ok(Some(dropped.clone())),
        });
        assert!(!dropped.exists());
        let retained = root.join("transferred.png");
        std::fs::write(&retained, b"fixture").unwrap();
        let mut item = PastedAttachment {
            channel: "200".into(),
            account: "100".into(),
            generation:0,operation:String::new(),
            result: Ok(Some(retained.clone())),
        };
        assert_eq!(item.take_result().unwrap(), Some(retained.clone()));
        drop(item);
        assert!(retained.exists());
        std::fs::remove_file(retained).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
