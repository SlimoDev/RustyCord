//! One local draft per editor and image. Only re-encoded pixels leave this module.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use eframe::egui;
use image::{DynamicImage, ImageDecoder, ImageFormat, RgbaImage, imageops};
use std::{
    io::{Cursor, Read},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

// Local budgets, independent of the account's upload privileges. Bound both
// compressed input and decoded pixels before retaining a small working copy.
const MAX_FILE: u64 = 12 * 1024 * 1024;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const MAX_EDGE: u32 = 1536;
const BAD_IMAGE: &str = "La imagen está dañada o supera los límites de lectura.";
const TOO_BIG: &str = "Elige una imagen de hasta 12 MiB, 16 megapíxeles y 8192 px por lado.";
const STATIC_ONLY: &str = "Elige una imagen estática PNG, JPEG o WebP.";
const BUSY: &str = "No se pudo preparar el recorte. Vuelve a elegir una imagen.";
type Result<T> = std::result::Result<T, &'static str>;

fn load(bytes: &[u8], cancel: &CancellationToken) -> Result<RgbaImage> {
    if bytes.len() as u64 > MAX_FILE {
        return Err(TOO_BIG);
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    let source = Cursor::new(bytes);
    let mut decoder: Box<dyn ImageDecoder + '_> = match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => {
            let png = image::codecs::png::PngDecoder::with_limits(source, limits.clone())
                .map_err(|_| BAD_IMAGE)?;
            if png.is_apng().map_err(|_| BAD_IMAGE)? {
                return Err(STATIC_ONLY);
            }
            Box::new(png)
        }
        Ok(ImageFormat::WebP) => {
            let webp = image::codecs::webp::WebPDecoder::new(source).map_err(|_| BAD_IMAGE)?;
            if webp.has_animation() {
                return Err(STATIC_ONLY);
            }
            Box::new(webp)
        }
        Ok(ImageFormat::Jpeg) => {
            Box::new(image::codecs::jpeg::JpegDecoder::new(source).map_err(|_| BAD_IMAGE)?)
        }
        _ => return Err(STATIC_ONLY),
    };
    let (w, h) = decoder.dimensions();
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > MAX_PIXELS
        || decoder.total_bytes() > 64 * 1024 * 1024
    {
        return Err(TOO_BIG);
    }
    decoder.set_limits(limits).map_err(|_| TOO_BIG)?;
    if cancel.is_cancelled() {
        return Err(BUSY);
    }
    let orientation = decoder.orientation().map_err(|_| BAD_IMAGE)?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| BAD_IMAGE)?;
    if cancel.is_cancelled() {
        return Err(BUSY);
    }
    if w.max(h) > MAX_EDGE {
        image = image.thumbnail(MAX_EDGE, MAX_EDGE);
    }
    image.apply_orientation(orientation);
    Ok(image.into_rgba8())
}

fn pick(cancel: &CancellationToken) -> Result<Option<Arc<RgbaImage>>> {
    use std::path::{Component, Path, Prefix};
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Imágenes estáticas", &["png", "jpg", "jpeg", "webp"])
        .pick_file()
    else {
        return Ok(None);
    };
    if cancel.is_cancelled() {
        return Ok(None);
    }
    let local = |p: &Path| {
        p.is_absolute()
            && matches!(p.components().next(),
        Some(Component::Prefix(n)) if matches!(n.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    };
    let error = "Elige una imagen disponible en este equipo.";
    if !local(&path) {
        return Err(error);
    }
    let path = path.canonicalize().map_err(|_| error)?;
    if !local(&path) {
        return Err(error);
    }
    let file = std::fs::File::open(path).map_err(|_| error)?;
    let info = file.metadata().map_err(|_| error)?;
    if !info.is_file() {
        return Err(error);
    }
    if info.len() > MAX_FILE {
        return Err(TOO_BIG);
    }
    let mut bytes = Vec::with_capacity(info.len() as usize);
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| error)?;
    load(&bytes, cancel).map(Arc::new).map(Some)
}

#[derive(Clone, Copy, PartialEq)]
struct View {
    zoom: f32,
    x: f32,
    y: f32,
}
impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.,
            x: 0.5,
            y: 0.5,
        }
    }
}

impl View {
    // Exact same integer rectangle for preview and export, including odd sizes.
    fn rect(self, image: &RgbaImage, banner: bool) -> (u32, u32, u32, u32) {
        let (w, h) = image.dimensions();
        let aspect = if banner { 2.5 } else { 1. };
        let height = (h as f32).min(w as f32 / aspect) / self.zoom;
        let cw = (height * aspect).round().clamp(1., w as f32) as u32;
        let ch = height.round().clamp(1., h as f32) as u32;
        let x = ((w - cw) as f32 * self.x).round() as u32;
        let y = ((h - ch) as f32 * self.y).round() as u32;
        (x, y, cw, ch)
    }

    fn encode(self, image: &RgbaImage, banner: bool) -> Result<String> {
        let (x, y, w, h) = self.rect(image, banner);
        let region = imageops::crop_imm(image, x, y, w, h);
        let (out_w, out_h) = if banner { (960, 384) } else { (512, 512) };
        let pixels = imageops::resize(&*region, out_w, out_h, imageops::FilterType::Triangle);
        let mut png = Cursor::new(Vec::new());
        DynamicImage::ImageRgba8(pixels)
            .write_to(&mut png, ImageFormat::Png)
            .map_err(|_| BUSY)?;
        let bytes = png.into_inner();
        if bytes.len() > 2 * 1024 * 1024 {
            return Err(BUSY);
        }
        Ok(format!("data:image/png;base64,{}", STANDARD.encode(bytes)))
    }
}

enum Output {
    Cancel,
    Selected(Arc<RgbaImage>, egui::ColorImage, String),
    Encoded(String),
}
struct Job {
    choosing: bool,
    rx: mpsc::Receiver<Result<Output>>,
    cancel: CancellationToken,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub(super) struct Crop {
    image: Option<(Arc<RgbaImage>, egui::TextureHandle)>,
    banner: bool,
    view: View,
    job: Option<Job>,
    due: Option<Instant>,
    data: Option<String>,
    error: Option<&'static str>,
}

impl Crop {
    pub(super) fn texture(&self) -> Option<(egui::TextureId, egui::Rect)> {
        let (image, texture) = self.image.as_ref()?;
        let (x, y, w, h) = self.view.rect(image, self.banner);
        let uv = |x: u32, y: u32| {
            egui::pos2(
                x as f32 / image.width() as f32,
                y as f32 / image.height() as f32,
            )
        };
        Some((
            texture.id(),
            egui::Rect::from_min_max(uv(x, y), uv(x + w, y + h)),
        ))
    }

    pub(super) fn has_draft(&self) -> bool {
        self.image.is_some() || self.job.is_some()
    }
    pub(super) fn ready(&self) -> bool {
        self.job.is_none() && self.due.is_none() && self.data.is_some()
    }
    pub(super) fn take_data(&mut self) -> Option<String> {
        if self.ready() {
            self.data.clone()
        } else {
            None
        }
    }

    fn start(&mut self, ctx: &egui::Context, choose: bool) {
        static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        self.error = None;
        let Ok(slot) = SLOTS.try_acquire() else {
            self.error = Some(BUSY);
            return;
        };
        let image = self.image.as_ref().map(|i| Arc::clone(&i.0));
        let banner = self.banner;
        let view = self.view;
        let ctx = ctx.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let work = move || -> Result<Output> {
            let _slot = slot;
            if token.is_cancelled() {
                return Ok(Output::Cancel);
            }
            if choose {
                let Some(source) = pick(&token)? else {
                    return Ok(Output::Cancel);
                };
                if token.is_cancelled() {
                    return Ok(Output::Cancel);
                }
                let data = View::default().encode(&source, banner)?;
                let (w, h) = source.dimensions();
                let preview =
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &source);
                Ok(Output::Selected(source, preview, data))
            } else {
                view.encode(image.as_deref().ok_or(BUSY)?, banner)
                    .map(Output::Encoded)
            }
        };
        match std::thread::Builder::new()
            .name("profile-image".into())
            .spawn(move || {
                if tx.send(work()).is_ok() {
                    ctx.request_repaint();
                }
            }) {
            Ok(_) => {
                self.job = Some(Job {
                    choosing: choose,
                    rx,
                    cancel,
                })
            }
            Err(_) => self.error = Some(BUSY),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.job {
            let output = match job.rx.try_recv() {
                Ok(value) => value,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => Err(BUSY),
            };
            self.job = None;
            // A drag while encoding invalidates that export. Only keep the most
            // recent requested position, never queue a frame per mouse event.
            if self.due.is_none() {
                match output {
                    Ok(Output::Selected(source, preview, data)) => {
                        self.image = Some((
                            source,
                            ctx.load_texture(
                                "profile-draft",
                                preview,
                                egui::TextureOptions::LINEAR,
                            ),
                        ));
                        self.view = View::default();
                        self.data = Some(data);
                    }
                    Ok(Output::Encoded(data)) => self.data = Some(data),
                    Ok(Output::Cancel) => {}
                    Err(error) => self.error = Some(error),
                }
            }
        }
        if let Some(due) = self.due {
            let remaining = due.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                self.due = None;
                self.start(ctx, false);
            } else {
                ctx.request_repaint_after(remaining);
            }
        }
    }

    pub(super) fn draw(&mut self, ui: &mut egui::Ui, banner: bool) {
        if self.banner != banner {
            *self = Self {
                banner,
                ..Self::default()
            };
        }
        self.poll(ui.ctx());
        ui.push_id(("profile-crop", banner), |ui| {
            ui.horizontal_wrapped(|ui| {
                let label = if banner {
                    "Elegir banner"
                } else {
                    "Elegir avatar"
                };
                if ui
                    .add_enabled(
                        self.job.is_none() && self.due.is_none(),
                        egui::Button::new(label),
                    )
                    .clicked()
                {
                    self.due = None;
                    self.start(ui.ctx(), true);
                }
                if self.has_draft() && ui.button("Descartar").clicked() {
                    *self = Self {
                        banner,
                        ..Self::default()
                    };
                }
                if self.job.is_some() || self.due.is_some() {
                    ui.spinner();
                }
            });
            if let Some(error) = self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
            let Some((texture, uv)) = self.texture() else {
                ui.small("PNG, JPEG o WebP estático · Hasta 12 MiB");
                return;
            };
            let previous = self.view;
            ui.add_enabled_ui(!self.job.as_ref().is_some_and(|j| j.choosing), |ui| {
                let width = ui
                    .available_width()
                    .clamp(1., if banner { 320. } else { 124. });
                let size = egui::vec2(width, if banner { width / 2.5 } else { width });
                let radius = if banner { 8 } else { (width / 2.) as u8 };
                let response = ui
                    .add(
                        egui::Image::new((texture, size))
                            .uv(uv)
                            .corner_radius(radius)
                            .sense(egui::Sense::drag()),
                    )
                    .on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text("Arrastra para encuadrar la imagen");
                if response.dragged() {
                    let delta = response.drag_delta() / size;
                    let shift = |span: f32, change: f32| {
                        if span < 1. {
                            change * span / (1. - span)
                        } else {
                            0.
                        }
                    };
                    self.view.x = (self.view.x - shift(uv.width(), delta.x)).clamp(0., 1.);
                    self.view.y = (self.view.y - shift(uv.height(), delta.y)).clamp(0., 1.);
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 98.).clamp(48., 180.);
                ui.add(
                    egui::Slider::new(&mut self.view.zoom, 1.0..=4.0)
                        .text("Zoom")
                        .suffix("×")
                        .fixed_decimals(1),
                );
                if uv.width() < 1. {
                    ui.add(
                        egui::Slider::new(&mut self.view.x, 0.0..=1.0)
                            .show_value(false)
                            .text("Horizontal"),
                    );
                }
                if uv.height() < 1. {
                    ui.add(
                        egui::Slider::new(&mut self.view.y, 0.0..=1.0)
                            .show_value(false)
                            .text("Vertical"),
                    );
                }
                if ui.small_button("Restablecer encuadre").clicked() {
                    self.view = View::default();
                }
            });
            if previous != self.view {
                self.data = None;
                self.error = None;
                let delay = Duration::from_millis(180);
                self.due = Some(Instant::now() + delay);
                ui.ctx().request_repaint_after(delay);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn avatar_and_banner_export_the_preview_region_and_size() {
        let image = RgbaImage::from_fn(100, 60, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        for (banner, expected, size) in [
            (false, (70, 0, 30, 30), (512, 512)),
            (true, (50, 0, 50, 20), (960, 384)),
        ] {
            let view = View {
                x: 1.,
                y: 0.,
                zoom: 2.,
            };
            assert_eq!(view.rect(&image, banner), expected);
            let data = view.encode(&image, banner).unwrap();
            let bytes = STANDARD
                .decode(data.strip_prefix("data:image/png;base64,").unwrap())
                .unwrap();
            assert!(bytes.len() <= 2 * 1024 * 1024);
            let result = load(&bytes, &CancellationToken::new()).unwrap();
            assert_eq!(result.dimensions(), size);
            assert_eq!(
                result.get_pixel(0, 0),
                image.get_pixel(expected.0, expected.1)
            );
            assert_eq!(
                result.get_pixel(size.0 - 1, size.1 - 1),
                image.get_pixel(99, expected.3 - 1)
            );
        }
    }

    #[test]
    fn corrupt_oversized_and_cancelled_sources_do_not_produce_drafts() {
        let token = CancellationToken::new();
        assert_eq!(load(b"GIF89a", &token).unwrap_err(), STATIC_ONLY);
        assert_eq!(
            load(&vec![0; MAX_FILE as usize + 1], &token).unwrap_err(),
            TOO_BIG
        );
        assert!(load(b"\x89PNG\r\n\x1a\nbad", &token).is_err());
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(8193, 1)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        assert!(load(png.get_ref(), &token).is_err());
        token.cancel();
        let mut png = Cursor::new(Vec::new());
        DynamicImage::new_rgba8(20, 20)
            .write_to(&mut png, ImageFormat::Png)
            .unwrap();
        assert!(load(png.get_ref(), &token).is_err());
    }

    #[test]
    fn in_flight_export_cannot_replace_a_newer_crop_or_survive_discard() {
        let (tx, rx) = mpsc::sync_channel(1);
        let token = CancellationToken::new();
        let mut draft = Crop {
            job: Some(Job {
                choosing: false,
                rx,
                cancel: token.clone(),
            }),
            due: Some(Instant::now() + Duration::from_secs(60)),
            ..Default::default()
        };
        tx.send(Ok(Output::Encoded("stale".into()))).unwrap();
        draft.poll(&egui::Context::default());
        assert!(draft.data.is_none() && !draft.ready());
        assert!(token.is_cancelled());
        let (tx, rx) = mpsc::sync_channel(1);
        let token = CancellationToken::new();
        draft.job = Some(Job {
            choosing: true,
            rx,
            cancel: token.clone(),
        });
        drop(draft);
        assert!(token.is_cancelled());
        assert!(tx.send(Ok(Output::Encoded("too late".into()))).is_err());
    }
}
