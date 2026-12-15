//! File actions are opt-in. Keep the original separate from image proxy renditions.
use super::attachment_transfer::{self as transfer, Failure};
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Media {
    extension: &'static str,
    video: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Picture,
    Text,
    Source,
    Play(Media),
    File,
}

fn classify(a: &ChatAttachment) -> Kind {
    let mime = a
        .content_type
        .as_deref()
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let ext = a
        .name
        .rsplit_once('.')
        .map_or("", |(_, suffix)| suffix)
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "html" | "htm" | "xhtml" | "svg")
        || matches!(
            mime.as_str(),
            "text/html" | "application/xhtml+xml" | "image/svg+xml"
        )
    {
        return Kind::Source;
    }
    if a.animated {
        return Kind::Picture;
    }
    if text_viewer::text_attachment(a)
        || mime.starts_with("text/")
        || matches!(mime.as_str(), "application/json" | "application/xml")
        || matches!(
            ext.as_str(),
            "md" | "log"
                | "json"
                | "csv"
                | "tsv"
                | "xml"
                | "toml"
                | "ini"
                | "yaml"
                | "yml"
                | "css"
                | "srt"
                | "vtt"
        )
    {
        return Kind::Text;
    }
    let video = |extension| {
        Kind::Play(Media {
            extension,
            video: true,
        })
    };
    let audio = |extension| {
        Kind::Play(Media {
            extension,
            video: false,
        })
    };
    match ext.as_str() {
        "mp4" if mime == "audio/mp4" => return audio("m4a"),
        "mp4" => return video("mp4"),
        "webm" if mime.starts_with("audio/") => return audio("webm"),
        "webm" => return video("webm"),
        "mov" => return video("mov"),
        "m4v" => return video("m4v"),
        "ogv" => return video("ogv"),
        "ogg" if mime.starts_with("video/") => return video("ogv"),
        "ogg" | "oga" => return audio("ogg"),
        "opus" => return audio("opus"),
        "mp3" => return audio("mp3"),
        "wav" | "wave" => return audio("wav"),
        "m4a" => return audio("m4a"),
        "weba" => return audio("weba"),
        "flac" => return audio("flac"),
        "aac" => return audio("aac"),
        "avi" | "mkv" | "wmv" | "mpeg" | "mpg" | "flv" | "3gp" | "ts" | "wma" => return Kind::File,
        _ => {}
    }
    match mime.as_str() {
        "video/mp4" | "video/x-m4v" => video("mp4"),
        "video/quicktime" => video("mov"),
        "video/webm" => video("webm"),
        "video/ogg" => video("ogv"),
        "audio/ogg" | "application/ogg" | "audio/opus" => audio("ogg"),
        "audio/mpeg" | "audio/mp3" => audio("mp3"),
        "audio/aac" => audio("aac"),
        "audio/mp4" | "audio/x-m4a" => audio("m4a"),
        "audio/webm" => audio("webm"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => audio("wav"),
        "audio/flac" | "audio/x-flac" => audio("flac"),
        _ if mime.starts_with("video/") || mime.starts_with("audio/") => Kind::File,
        _ if mime.starts_with("image/")
            || matches!(
                ext.as_str(),
                "jpg" | "jpeg" | "png" | "gif" | "webp" | "avif" | "bmp"
            )
            || a.width > 0 && a.height > 0 && !notdiscord_core::parsing::valid_id(&a.id) =>
        {
            Kind::Picture
        }
        _ => Kind::File,
    }
}

pub(super) fn is_image(a: &ChatAttachment) -> bool {
    classify(a) == Kind::Picture
}

fn size(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} B"),
        1024..=1048575 => format!("{:.1} KiB", bytes as f64 / 1024.),
        _ => format!("{:.1} MiB", bytes as f64 / 1048576.),
    }
}

#[derive(Clone)]
enum Action {
    Save(PathBuf),
    Play(Media),
}
struct TempMedia(PathBuf);
impl TempMedia {
    fn create(m: Media) -> Result<Self, Failure> {
        let dir = std::env::temp_dir().join(format!("NotDiscord-media-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir)
            .map_err(|_| Failure::Error("No se pudo preparar la carpeta temporal.".into()))?;
        Ok(Self(dir.join(format!("media.{}", m.extension))))
    }
}
impl Drop for TempMedia {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        if let Some(dir) = self.0.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

enum Event {
    Playing,
    Done(Result<(), Failure>),
}
enum Stage {
    Fetching,
    Expired,
    Refreshing(Instant),
    Playing,
    Saved(Instant),
    Failed(String),
}
struct Job {
    operation: u64,
    account: String,
    generation: u64,
    channel: String,
    message: String,
    attachment: String,
    name: String,
    expected: u64,
    action: Action,
    stage: Stage,
    refreshed: bool,
    cancel: Arc<AtomicBool>,
    received: Arc<AtomicU64>,
    events: Option<mpsc::Receiver<Event>>,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
impl Job {
    fn new(
        state: &AppSnapshot,
        message: &ChatMessage,
        a: &ChatAttachment,
        action: Action,
    ) -> Option<Self> {
        let user = state.current_user.as_ref()?;
        if !state.signed_in || message.deleted || chat::read_revoked(state, &message.channel_id) {
            return None;
        }
        Some(Self {
            operation: rand::random(),
            account: user.id.clone(),
            generation: state.notification_generation,
            channel: message.channel_id.clone(),
            message: message.id.clone(),
            attachment: a.id.clone(),
            name: transfer::safe_name(&a.name),
            expected: a.size.max(0) as u64,
            action,
            stage: Stage::Fetching,
            refreshed: false,
            cancel: Arc::default(),
            received: Arc::default(),
            events: None,
        })
    }
    fn revoked(&self, state: &AppSnapshot) -> bool {
        !state.signed_in
            || state
                .current_user
                .as_ref()
                .is_none_or(|user| user.id != self.account)
            || state.notification_generation != self.generation
            || chat::read_revoked(state, &self.channel)
            || state
                .messages
                .iter()
                .any(|m| m.id == self.message && m.channel_id == self.channel && m.deleted)
    }
    fn start(&mut self, ctx: &egui::Context, url: String) {
        self.received.store(0, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let cancel = self.cancel.clone();
        let received = self.received.clone();
        let expected = self.expected;
        let action = self.action.clone();
        let spawn = std::thread::Builder::new()
            .name("attachment".into())
            .spawn(move || {
                let run = || -> Result<(), Failure> {
                    match action {
                        Action::Save(ref path) => {
                            transfer::fetch(&url, path, expected, &cancel, &received)
                        }
                        Action::Play(media) => {
                            let file = TempMedia::create(media)?;
                            transfer::fetch(&url, &file.0, expected, &cancel, &received)?;
                            if cancel.load(Ordering::Acquire) {
                                return Err(Failure::Cancelled);
                            }
                            transfer::check_media(&file.0).map_err(Failure::Error)?;
                            sender
                                .send(Event::Playing)
                                .map_err(|_| Failure::Cancelled)?;
                            ctx.request_repaint();
                            attachment_player::play(&file.0, media.video, &cancel)
                                .map_err(Failure::Error)
                        }
                    }
                };
                let _ = sender.send(Event::Done(run()));
                ctx.request_repaint();
            });
        if spawn.is_ok() {
            self.stage = Stage::Fetching;
            self.events = Some(receiver);
        } else {
            self.stage = Stage::Failed("No se pudo iniciar la descarga.".into());
        }
    }
    fn poll(&mut self, ctx: &egui::Context) -> bool {
        match &self.stage {
            Stage::Refreshing(until) if Instant::now() >= *until => {
                self.stage = Stage::Failed(
                    "Discord no confirmó el nuevo enlace. Vuelve a intentarlo desde el mensaje."
                        .into(),
                )
            }
            Stage::Saved(at) => return at.elapsed() < Duration::from_secs(6),
            _ => {}
        }
        if let Some(events) = &self.events {
            match events.try_recv() {
                Ok(Event::Playing) => {
                    self.stage = Stage::Playing;
                    ctx.request_repaint();
                }
                Err(mpsc::TryRecvError::Empty) => {}
                result => {
                    self.events = None;
                    self.stage = match result {
                        Ok(Event::Done(Ok(()))) if matches!(self.action, Action::Save(_)) => {
                            Stage::Saved(Instant::now())
                        }
                        Ok(Event::Done(Ok(()) | Err(Failure::Cancelled))) => return false,
                        Ok(Event::Done(Err(Failure::Expired))) if !self.refreshed => Stage::Expired,
                        Ok(Event::Done(Err(Failure::Expired))) => {
                            Stage::Failed("El archivo ya no está disponible en Discord.".into())
                        }
                        Ok(Event::Done(Err(Failure::Error(error)))) => Stage::Failed(error),
                        _ => Stage::Failed("Se interrumpió la lectura del adjunto.".into()),
                    };
                }
            }
        }
        match self.stage {
            Stage::Fetching | Stage::Refreshing(_) => {
                ctx.request_repaint_after(Duration::from_millis(150))
            }
            Stage::Saved(_) => ctx.request_repaint_after(Duration::from_secs(1)),
            _ => {}
        }
        true
    }
    fn active(&self) -> bool {
        !matches!(self.stage, Stage::Failed(_) | Stage::Saved(_))
    }
}

#[derive(Default)]
pub(super) struct Transfers(Vec<Job>);
impl Transfers {
    pub(super) fn poll(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        self.0
            .retain_mut(|job| !job.revoked(state) && job.poll(ctx));
    }
    pub(super) fn refreshed(
        &mut self,
        data: &Value,
        ctx: &egui::Context,
        state: &AppSnapshot,
    ) -> bool {
        let Some(job) = self
            .0
            .iter_mut()
            .find(|j| Some(j.operation) == data["operation"].as_u64())
        else {
            return false;
        };
        if !matches!(job.stage, Stage::Refreshing(_)) || job.revoked(state) {
            return true;
        }
        let url = s(data, "url");
        job.refreshed = true;
        if !s(data, "error").is_empty() || url.is_empty() {
            job.stage = Stage::Failed(
                if s(data, "error").is_empty() {
                    "No se pudo actualizar el enlace."
                } else {
                    s(data, "error")
                }
                .into(),
            );
        } else {
            job.start(ctx, url.into());
        }
        true
    }
    fn busy(&self, play: bool) -> bool {
        self.0
            .iter()
            .any(|j| j.active() && matches!(j.action, Action::Play(_)) == play)
    }
}

impl NotDiscordUi {
    fn start_file(
        &mut self,
        m: &ChatMessage,
        a: &ChatAttachment,
        state: &AppSnapshot,
        action: Action,
    ) {
        if self.files.busy(matches!(action, Action::Play(_))) {
            return;
        }
        let Some(mut job) = Job::new(state, m, a, action) else {
            return;
        };
        self.files.0.retain(|j| j.active());
        job.start(
            &self.ctx,
            a.download_url.as_deref().unwrap_or(&a.url).to_owned(),
        );
        self.files.0.push(job);
    }

    pub(super) fn received_file(
        &mut self,
        ui: &mut egui::Ui,
        m: &ChatMessage,
        a: &ChatAttachment,
        state: &AppSnapshot,
        image: bool,
    ) {
        if m.deleted || a.id.starts_with("embed-") {
            return;
        }
        let file = a.download_url.as_deref().unwrap_or(&a.url);
        let kind = classify(a);
        let actual = notdiscord_core::parsing::valid_id(&a.id);
        if !actual && image {
            return;
        }
        let title = transfer::safe_name(&a.name);
        let length = if a.size > 0 {
            size(a.size as u64)
        } else {
            String::new()
        };
        let denied = chat::read_revoked(state, &m.channel_id);
        let save_busy = self.files.busy(false);
        let play_busy = self.files.busy(true);
        let mut save = false;
        let mut play = None;
        let mut read = false;
        ui.push_id(("attachment",&m.id,&a.id),|ui|{
            let frame=egui::Frame::new().corner_radius(8).fill(self.theme.surface)
                .inner_margin(egui::Margin::symmetric(10,if image{4}else{9}));
            frame.show(ui,|ui|{
                ui.set_max_width(ui.available_width().min(if image{340.}else{430.}));
                let category=match kind{
                    Kind::Text=>"Texto",Kind::Source=>"Código",
                    Kind::Play(media) if media.video=>"Vídeo", Kind::Play(_)=>"Audio",
                    Kind::Picture=>"Imagen",Kind::File=>"Archivo"
                };
                if !image {
                    let name=ui.add(egui::Label::new(RichText::new(&title).strong()).truncate().sense(egui::Sense::click()))
                        .on_hover_text(&a.name);
                    Self::attachment_context(ui,&name,file);
                    if name.clicked() && !denied{
                        match kind {
                            Kind::Source|Kind::Text=>read=true,
                            Kind::Play(media) if !play_busy=>play=Some(media),
                            Kind::File if !save_busy=>save=true,
                            _=>{}
                        }
                    }
                }
                ui.horizontal_wrapped(|ui|{
                    ui.spacing_mut().item_spacing.x=8.;
                    if image{
                        let label=ui.add(egui::Label::new(RichText::new(short(&title,20)).small()).truncate().sense(egui::Sense::click()))
                            .on_hover_text(&a.name);
                        Self::attachment_context(ui,&label,file);
                    }else{
                        ui.small(RichText::new(category).color(self.theme.muted));
                    }
                    if !length.is_empty(){ui.small(RichText::new(length).color(self.theme.muted));}
                    match kind{
                        Kind::Text|Kind::Source=>{
                            read|=ui.add_enabled(!denied,egui::Button::new(if kind==Kind::Source{"Ver código"}else{"Ver texto"}))
                                .on_hover_text("Vista de solo lectura, hasta 1 MiB.").clicked();
                        }
                        Kind::Play(media)=>{
                            if ui.add_enabled(!denied&&!play_busy,theme::primary(&self.theme,"Reproducir"))
                                .on_hover_text("Prepara una copia temporal y abre el reproductor de NotDiscord.")
                                .on_disabled_hover_text("Cierra el reproductor o cancela la preparación anterior.").clicked(){play=Some(media);}
                        }
                        _=>{}
                    }
                    save|=ui.add_enabled(!denied&&!save_busy,egui::Button::new("Descargar"))
                        .on_hover_text("Guardar una copia del archivo original.")
                        .on_disabled_hover_text("Comprueba el acceso al canal o espera a que termine la descarga.").clicked();
                });
            });
        });
        if read {
            self.open_remote_text(m, a, state);
        }
        if let Some(media) = play {
            self.start_file(m, a, state, Action::Play(media));
        }
        if save
            && !save_busy
            && let Some(path) = rfd::FileDialog::new()
                .set_title("Guardar adjunto con un nombre nuevo")
                .set_file_name(&title)
                .save_file()
        {
            self.start_file(m, a, state, Action::Save(path));
        }
    }

    pub(super) fn draw_transfers(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        if self.files.0.is_empty() {
            return;
        }
        let mut refresh = None;
        let mut open = true;
        let width = (ctx.content_rect().width() - 40.).clamp(180., 345.);
        egui::Window::new("Archivos").id(egui::Id::new("attachment-progress"))
            .default_pos(egui::pos2((ctx.content_rect().right()-width-30.).max(0.),60.))
            .open(&mut open).resizable(false).default_width(width).show(ctx,|ui|{
            ui.set_width(width);
            self.files.0.retain_mut(|job|{
                let mut keep=true;
                ui.push_id(job.operation,|ui|{
                    ui.add(egui::Label::new(RichText::new(&job.name).strong()).truncate()).on_hover_text(&job.name);
                    match &job.stage{
                        Stage::Fetching=>{
                            let written=job.received.load(Ordering::Relaxed);
                            let phase=if matches!(job.action,Action::Save(_)){"Descargando"}else{"Preparando reproducción"};
                            if job.expected>0{
                                ui.add(egui::ProgressBar::new((written as f32/job.expected as f32).min(1.))
                                    .text(format!("{phase} · {} de {}",size(written),size(job.expected))));
                            }else{ui.label(format!("{phase} · {}",size(written)));}
                        }
                        Stage::Playing=>{ui.label("Reproductor abierto");}
                        Stage::Refreshing(_)=>{ui.label("Actualizando enlace…");}
                        Stage::Expired=>{
                            ui.label("El enlace del archivo ha caducado.");
                            if ui.add_enabled(!state.connection_phase.suspended(),egui::Button::new("Actualizar enlace")).clicked(){
                                refresh=Some((job.message.clone(),job.channel.clone(),serde_json::json!({"operation":job.operation,"attachment":job.attachment}).to_string()));
                                job.stage=Stage::Refreshing(Instant::now()+Duration::from_secs(30));
                                ctx.request_repaint();
                            }
                        }
                        Stage::Failed(error)=>{ui.colored_label(ui.visuals().error_fg_color,error);}
                        Stage::Saved(_)=>{
                            if let Action::Save(path)=&job.action{
                                ui.label("Descarga completada");
                                ui.add(egui::Label::new(path.to_string_lossy()).truncate()).on_hover_text(path.display().to_string());
                            }
                        }
                    }
                    let label=if matches!(job.stage,Stage::Playing){"Cerrar reproductor"}else if job.active(){"Cancelar"}else{"Cerrar"};
                    if ui.small_button(label).clicked(){keep=false;}
                });
                keep
            });
        });
        if !open {
            self.files.0.clear();
        } else if let Some((message, channel, extra)) = refresh {
            self.send("attachment-refresh", &message, "", extra, &channel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dimensions_never_turn_video_audio_or_html_into_a_picture() {
        for (name, mime, expected) in [
            (
                "capture.MP4",
                "video/mp4",
                Kind::Play(Media {
                    extension: "mp4",
                    video: true,
                }),
            ),
            (
                "memo.ogg",
                "audio/ogg; codecs=opus",
                Kind::Play(Media {
                    extension: "ogg",
                    video: false,
                }),
            ),
            (
                "memo",
                "audio/webm",
                Kind::Play(Media {
                    extension: "webm",
                    video: false,
                }),
            ),
            (
                "file",
                "video/webm",
                Kind::Play(Media {
                    extension: "webm",
                    video: true,
                }),
            ),
            ("page.html", "text/html", Kind::Source),
            ("page.svg", "image/svg+xml", Kind::Source),
            ("data.json", "application/json", Kind::Text),
            ("document.pdf", "application/pdf", Kind::File),
            ("movie.mkv", "video/x-matroska", Kind::File),
            ("note.mp3.exe", "application/octet-stream", Kind::File),
            ("filme.gif", "image/gif", Kind::Picture),
            ("picture.png", "", Kind::Picture),
        ] {
            assert_eq!(
                classify(&ChatAttachment {
                    id: "23".into(),
                    name: name.into(),
                    content_type: Some(mime.into()),
                    width: 1280,
                    height: 720,
                    ..Default::default()
                }),
                expected,
                "{name}"
            );
        }
    }
    #[test]
    fn transfer_cancels_on_account_change_and_ignores_late_replies() {
        let mut state = AppSnapshot {
            signed_in: true,
            current_user: Some(Person {
                id: "100".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let message = ChatMessage {
            id: "300".into(),
            channel_id: "200".into(),
            ..Default::default()
        };
        let mut job = Job::new(
            &state,
            &message,
            &ChatAttachment::default(),
            Action::Save("unused".into()),
        )
        .unwrap();
        job.stage = Stage::Refreshing(Instant::now() + Duration::from_secs(10));
        let op = job.operation;
        let cancel = job.cancel.clone();
        let mut jobs = Transfers(vec![job]);
        let ctx = egui::Context::default();
        assert!(!jobs.refreshed(
            &serde_json::json!({"operation":op.wrapping_add(1)}),
            &ctx,
            &state
        ));
        state.notification_generation += 1;
        assert!(jobs.refreshed(
            &serde_json::json!({"operation":op,"url":"not-an-endpoint"}),
            &ctx,
            &state
        ));
        jobs.poll(&ctx, &state);
        assert!(jobs.0.is_empty() && cancel.load(Ordering::Acquire));
    }
}
