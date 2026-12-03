//! Public, unauthenticated update metadata. Downloads are explicit and never use
//! Discord credentials. The installed, compiled manifest fixes the update lane.
use eframe::egui;
mod staging;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU8, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    time::{Duration, Instant},
};

const INSTALLED: &str = include_str!("../../../version.json");
const INSTALLER: &str = include_str!("../../../scripts/install-update.ps1");
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_PACKAGE_BYTES: u64 = 1024 * 1024 * 1024;
const INSTALL_DOWNLOADING: u8 = 0;
const INSTALL_PREPARING: u8 = 1;
const INSTALL_CANCELLED: u8 = 2;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub schema: u32,
    pub variant: String,
    pub branch: String,
    pub version: String,
    pub release: Option<Release>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Release {
    #[serde(default)]
    pub kind: String,
    pub tag: String,
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
    #[serde(default)]
    pub executable_sha256: String,
}

fn installed() -> &'static Manifest {
    static VALUE: OnceLock<Manifest> = OnceLock::new();
    VALUE.get_or_init(|| {
        serde_json::from_str(INSTALLED).expect("version.json debe ser válido al compilar")
    })
}
pub fn installed_label() -> String {
    format!("{} {}", crate::brand::NAME, installed().version)
}
pub fn installed_version() -> String {
    installed().version.clone()
}
pub fn source_branch() -> String {
    installed().branch.clone()
}

#[derive(Clone, Debug)]
pub enum Status {
    Idle,
    Checking,
    Current,
    Available { version: String, downloadable: bool },
    Downloading { received: u64, total: u64 },
    Preparing,
    Ready,
    Error(String),
}
enum Event {
    Checked(Result<Option<Manifest>, String>),
    Progress(u64, u64),
    Preparing,
    Prepared(Result<PathBuf, String>),
}

pub struct UpdateManager {
    pub status: Status,
    manifest: Option<Manifest>,
    rx: Receiver<Event>,
    tx: Sender<Event>,
    last_check: Option<Instant>,
    started: Instant,
    busy: bool,
    shutdown: bool,
    prepared_plan: Option<PathBuf>,
    install_phase: Option<Arc<AtomicU8>>,
    tray_check: bool,
    tray_check_result: Option<String>,
}
impl Default for UpdateManager {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            status: Status::Idle,
            manifest: None,
            rx,
            tx,
            last_check: None,
            started: Instant::now(),
            busy: false,
            shutdown: false,
            prepared_plan: None,
            install_phase: None,
            tray_check: false,
            tray_check_result: None,
        }
    }
}
impl UpdateManager {
    /// Call once per root frame. Preview/fixture views pass false, so they never
    /// contact GitHub. One result replaces the footer; there are no repeated toasts.
    pub fn poll(&mut self, ctx: &egui::Context, allow_network: bool) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Checked(result) => {
                    self.busy = false;
                    if std::mem::take(&mut self.tray_check) {
                        self.tray_check_result = Some(match &result {
                            Ok(Some(manifest)) if manifest.release.is_some() => {
                                format!("NotDiscord {} está disponible. Abre la ventana para instalarla.", manifest.version)
                            }
                            Ok(Some(manifest)) => format!("NotDiscord {} aún no tiene instalador.", manifest.version),
                            Ok(None) => "Ya tienes la versión más reciente.".into(),
                            Err(error) => format!("No se pudo buscar una actualización. {error}"),
                        });
                    }
                    match result {
                        Ok(Some(manifest)) => {
                            self.status = Status::Available {
                                version: manifest.version.clone(),
                                downloadable: manifest.release.is_some(),
                            };
                            self.manifest = Some(manifest);
                        }
                        Ok(None) => {
                            self.manifest = None;
                            self.status = Status::Current;
                        }
                        Err(error) => self.status = Status::Error(error),
                    }
                }
                Event::Progress(received, total) => {
                    self.status = Status::Downloading { received, total }
                }
                Event::Preparing => self.status = Status::Preparing,
                Event::Prepared(result) => {
                    self.busy = false;
                    self.install_phase = None;
                    match result {
                        Ok(plan) => {
                            self.prepared_plan = Some(plan);
                            self.status = Status::Ready;
                            self.shutdown = true;
                        }
                        Err(error) => self.status = Status::Error(error),
                    }
                }
            }
        }
        if allow_network
            && !self.busy
            && self.started.elapsed() >= Duration::from_secs(5)
            && self
                .last_check
                .is_none_or(|last| last.elapsed() >= CHECK_INTERVAL)
        {
            self.check(ctx);
        }
        if allow_network && !self.busy {
            let remaining = self
                .last_check
                .map(|last| CHECK_INTERVAL.saturating_sub(last.elapsed()))
                .unwrap_or_else(|| Duration::from_secs(5).saturating_sub(self.started.elapsed()));
            ctx.request_repaint_after(remaining.max(Duration::from_secs(1)));
        }
    }
    pub fn take_shutdown_request(&mut self) -> bool {
        std::mem::take(&mut self.shutdown)
    }
    /// A configuration save failed before the UI could finish the handoff. The
    /// helper must release Admission immediately instead of holding all future
    /// launches behind its normal process-exit timeout.
    pub fn cancel_prepared(&mut self, error: impl Into<String>) {
        let mut error = error.into();
        if let Some(plan) = self.prepared_plan.take() {
            if plan.parent().is_none_or(|work| {
                fs::write(work.join("cancel-install"), b"configuration-save-failed").is_err()
            }) {
                error.push_str(
                    " No se pudo avisar al instalador; su espera terminará automáticamente.",
                );
            }
        }
        self.busy = false;
        self.shutdown = false;
        self.status = Status::Error(error);
    }
    pub fn check(&mut self, ctx: &egui::Context) {
        if !self.can_check() {
            return;
        }
        self.busy = true;
        self.status = Status::Checking;
        self.last_check = Some(Instant::now());
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Event::Checked(check_remote()));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }
    pub fn check_from_tray(&mut self, ctx: &egui::Context) {
        if self.can_check() {
            self.tray_check = true;
            self.check(ctx);
        }
    }

    pub fn take_tray_check_result(&mut self) -> Option<String> {
        self.tray_check_result.take()
    }

    /// Closing may interrupt a download, but must wait for any installer helper
    /// that has crossed the preparation gate. The gate prevents a worker that
    /// was reading from launching a helper after exit.
    pub fn may_exit(&self) -> bool {
        self.install_phase.as_ref().is_none_or(|phase| {
            match phase.compare_exchange(
                INSTALL_DOWNLOADING, INSTALL_CANCELLED, Ordering::AcqRel, Ordering::Acquire,
            ) {
                Ok(_) => true,
                Err(phase) => phase == INSTALL_CANCELLED,
            }
        })
    }

    pub fn start_update(&mut self, ctx: &egui::Context) {
        if self.busy {
            return;
        }
        let Some(manifest) = self.manifest.clone().filter(|m| m.release.is_some()) else {
            return;
        };
        self.busy = true;
        self.status = Status::Downloading {
            received: 0,
            total: manifest.release.as_ref().map_or(0, |r| r.bytes),
        };
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        let phase = Arc::new(AtomicU8::new(INSTALL_DOWNLOADING));
        self.install_phase = Some(Arc::clone(&phase));
        std::thread::spawn(move || {
            let result = prepare_update(&manifest, &tx, &ctx, &phase);
            let _ = tx.send(Event::Prepared(result));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
    }
    /// Only a validated newer version with an installer owns footer space.
    /// Keep that space during its download, preparation or retry, until a
    /// successful check confirms that no update remains available.
    pub fn control_visible(&self) -> bool {
        self.manifest.as_ref().is_some_and(|manifest| manifest.release.is_some())
    }

    pub fn can_check(&self) -> bool {
        !self.busy && !matches!(self.status, Status::Ready)
    }

    /// The footer has one action. Searching (including a failed initial
    /// search) remains in the account menu. Never discard a valid manifest
    /// after a failed download or offer an install for an unpublished package.
    fn install_control(&self, call_busy: bool) -> Option<(bool, String, String)> {
        let manifest = self.manifest.as_ref().filter(|m| m.release.is_some())?;
        let install = || format!("↻ Actualizar {}", manifest.version);
        let (enabled, label, hint) = match &self.status {
            Status::Checking => (false, "Buscando…".into(), "Consultando GitHub".into()),
            Status::Downloading { received, total } => (
                false,
                format!("Descargando {} %", received.saturating_mul(100) / (*total).max(1)),
                "Descargando el instalador".into(),
            ),
            Status::Preparing => (false, "Preparando…".into(), "Verificando el paquete".into()),
            Status::Ready => (false, "Reiniciando…".into(), "Guardando cambios".into()),
            _ if call_busy => (false, install(), "Termina la llamada antes de instalar".into()),
            Status::Error(error) => (true, install(), format!("{error}\nPulsa para intentar instalar de nuevo.")),
            Status::Available { downloadable: true, .. } => (
                true, install(), "Instalar y volver a abrir NotDiscord".into(),
            ),
            _ => return None,
        };
        Some((enabled && !self.busy, label, hint))
    }

    pub fn button(&mut self, ui: &mut egui::Ui, call_busy: bool, accent: egui::Color32) {
        let Some((enabled, label, hint)) = self.install_control(call_busy) else { return; };
        let mut button = egui::Button::new(
            egui::RichText::new(label).strong().color(egui::Color32::WHITE)
        ).fill(accent).min_size(egui::vec2(ui.available_width(), 36.));
        if matches!(self.status, Status::Error(_)) {
            button = button.stroke(egui::Stroke::new(1_f32, ui.visuals().warn_fg_color));
        }
        if ui.add_enabled(enabled, button).on_hover_text(&hint).on_disabled_hover_text(&hint).clicked() {
            self.start_update(ui.ctx());
        }
    }
}

#[test]
fn footer_has_one_versioned_action_and_keeps_retry_after_a_download_error() {
    let mut updater = UpdateManager::default();
    assert!(updater.install_control(false).is_none());
    let mut manifest = installed().clone();
    manifest.version = "9.8.7".into();
    manifest.release = Some(Release {
        kind: "installer".into(), tag: String::new(), url: String::new(),
        sha256: String::new(), bytes: 1, executable_sha256: String::new(),
    });
    updater.manifest = Some(manifest);
    updater.status = Status::Available { version: "9.8.7".into(), downloadable: true };
    let (enabled, title, _) = updater.install_control(false).unwrap();
    assert!(enabled);
    assert_eq!(title, "↻ Actualizar 9.8.7");
    let ctx = egui::Context::default();
    for width in [220., 344.] {
        let frame = ctx.run(egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 64.))),
            ..Default::default()
        }, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| updater.button(ui, false, egui::Color32::BLUE));
        });
        let labels = frame.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.as_str()),
            _ => None,
        }).collect::<Vec<_>>();
        assert_eq!(labels, [title.as_str()]);
    }
    assert!(!updater.install_control(true).unwrap().0);
    updater.status = Status::Error("Sin conexión".into());
    let retry = updater.install_control(false).unwrap();
    assert!(retry.0 && retry.1 == title && retry.2.contains("Sin conexión"));
    updater.busy = true;
    assert!(!updater.install_control(false).unwrap().0);
    updater.manifest.as_mut().unwrap().release = None;
    assert!(updater.install_control(false).is_none());
}

#[test]
fn exit_prevents_the_download_from_starting_an_installer_but_waits_for_preparation() {
    let mut updater = UpdateManager::default();
    let phase = Arc::new(AtomicU8::new(INSTALL_DOWNLOADING));
    updater.install_phase = Some(Arc::clone(&phase));
    assert!(updater.may_exit());
    assert_eq!(phase.load(Ordering::Acquire), INSTALL_CANCELLED);
    assert!(
        phase.compare_exchange(
            INSTALL_DOWNLOADING, INSTALL_PREPARING, Ordering::AcqRel, Ordering::Acquire,
        ).is_err()
    );

    phase.store(INSTALL_PREPARING, Ordering::Release);
    assert!(!updater.may_exit());
    assert_eq!(phase.load(Ordering::Acquire), INSTALL_PREPARING);
    updater.install_phase = None;
    assert!(updater.may_exit());
}

#[test]
fn tray_check_reports_the_shared_check_result_without_preparing_installation() {
    let mut updater = UpdateManager::default();
    let ctx = egui::Context::default();
    updater.busy = true;
    updater.tray_check = true;
    updater.tx.send(Event::Checked(Ok(None))).unwrap();
    updater.poll(&ctx, false);
    assert!(matches!(updater.status, Status::Current));
    assert_eq!(updater.take_tray_check_result().as_deref(), Some("Ya tienes la versión más reciente."));
    assert!(!updater.take_shutdown_request());
    assert!(updater.install_phase.is_none());
}

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15 * 60))
        .user_agent("NotDiscord-Update/1")
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            if attempt.previous().len() >= 5
                || url.scheme() != "https"
                || !matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "api.github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                            | "raw.githubusercontent.com"
                    )
                )
            {
                attempt.error("Destino de actualización no permitido")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "No se pudo preparar la conexión de actualización".into())
}
fn lane_valid(manifest: &Manifest) -> bool {
    matches!(manifest.schema, 1 | 2)
        && matches!(
            (manifest.variant.as_str(), manifest.branch.as_str()),
            ("standard", "NotDiscord") | ("plus", "codex/notdiscord-plus")
        )
}
fn check_remote() -> Result<Option<Manifest>, String> {
    let own = installed();
    if !lane_valid(&own) {
        return Err("La variante instalada no tiene una rama de actualización válida".into());
    }
    let mut url = url::Url::parse(
        "https://api.github.com/repos/SlimoDev/RustyCord/contents/NotDiscord-Rust/version.json",
    )
    .unwrap();
    url.query_pairs_mut().append_pair("ref", &own.branch);
    let mut response = client()?
        .get(url)
        .header("Accept", "application/vnd.github.raw+json")
        .timeout(Duration::from_secs(25))
        .send()
        .map_err(|_| "No se pudo consultar GitHub; puedes reintentar".to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "GitHub respondió {} al consultar la versión",
            response.status().as_u16()
        ));
    }
    if response.content_length().is_some_and(|n| n > 64 * 1024) {
        return Err("El manifiesto de actualización es demasiado grande".into());
    }
    let mut bytes = Vec::new();
    response
        .by_ref()
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "No se pudo leer el manifiesto".to_string())?;
    if bytes.len() > 64 * 1024 {
        return Err("El manifiesto de actualización es demasiado grande".into());
    }
    let mut remote: Manifest = serde_json::from_slice(&bytes)
        .map_err(|_| "GitHub no publicó un manifiesto de versión válido".to_string())?;
    if !lane_valid(&remote) || remote.variant != own.variant || remote.branch != own.branch {
        return Err("El manifiesto pertenece a otra variante".into());
    }
    let current = Version::parse(&own.version)?;
    let newer = Version::parse(&remote.version)?;
    if remote.schema == 1 {
        // Read old version metadata for precedence only. This edition installs
        // exclusively the published Setup.exe; it never downloads a legacy ZIP.
        remote.release = None;
    }
    if let Some(release) = &remote.release {
        validate_release(&remote, release)?;
    }
    Ok((newer > current).then_some(remote))
}
fn validate_release(manifest: &Manifest, release: &Release) -> Result<(), String> {
    let valid_tag = !release.tag.is_empty()
        && release.tag.len() <= 100
        && release
            .tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._+".contains(&b));
    let prefix = if manifest.variant == "plus" {
        "NotDiscord-Plus-Setup"
    } else {
        "NotDiscord-Setup"
    };
    let expected = format!(
        "https://github.com/SlimoDev/RustyCord/releases/download/{}/{}-{}.exe",
        release.tag, prefix, manifest.version
    );
    if manifest.schema != 2
        || release.kind != "installer"
        || !valid_tag
        || release.url != expected
        || release.bytes == 0
        || release.bytes > MAX_PACKAGE_BYTES
        || release.sha256.len() != 64
        || !release.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || release.executable_sha256.len() != 64
        || !release
            .executable_sha256
            .bytes()
            .all(|b| b.is_ascii_hexdigit())
    {
        return Err(
            "El instalador publicado tiene un formato, ruta, tamaño o SHA-256 no válido".into(),
        );
    }
    Ok(())
}
#[derive(Serialize)]
struct InstallPlan {
    schema: u32,
    target_root: PathBuf,
    installer: PathBuf,
    work_root: PathBuf,
    variant: String,
    branch: String,
    version: String,
    sha256: String,
    bytes: u64,
    executable_sha256: String,
    parent_pid: u32,
    executable: PathBuf,
    arguments: String,
    admission_mutex: String,
    owner_mutex: String,
}
fn prepare_update(
    manifest: &Manifest,
    tx: &Sender<Event>,
    ctx: &egui::Context,
    phase: &AtomicU8,
) -> Result<PathBuf, String> {
    let release = manifest
        .release
        .as_ref()
        .ok_or("La versión aún no tiene paquete")?;
    validate_release(manifest, release)?;
    let executable = std::env::current_exe().map_err(|_| "No se encontró el ejecutable actual")?;
    let target = executable
        .parent()
        .ok_or("No se encontró la carpeta instalada")?;
    if !target.join("runtime.json").is_file() {
        return Err("Esta ejecución procede del código fuente. Instala NotDiscord con su Setup.exe para actualizar desde la aplicación".into());
    }
    reject_reparse_ancestors(target)?;
    let local = std::env::var_os("LOCALAPPDATA")
        .ok_or("Windows no informó la carpeta local de este usuario")?;
    let local = PathBuf::from(local);
    reject_reparse_ancestors(&local)?;
    let base = local.join("NotDiscord").join("updates");
    if base.exists() {
        reject_reparse_ancestors(&base)?;
    }
    fs::create_dir_all(&base)
        .map_err(|_| "La carpeta instalada no permite preparar la actualización")?;
    reject_reparse_ancestors(&base)?;
    let mut staging = staging::Staging::create(&base, release.bytes)?;
    let work = staging.path().to_path_buf();
    let installer = work.join("setup.exe");
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&installer)
        .map_err(|_| "No se pudo preparar la descarga")?;
    let mut response = client()?
        .get(&release.url)
        .send()
        .map_err(|_| "No se pudo descargar la actualización")?;
    if !response.status().is_success() {
        return Err(format!(
            "La descarga respondió {}",
            response.status().as_u16()
        ));
    }
    if response
        .content_length()
        .is_some_and(|n| n != release.bytes)
    {
        return Err("El tamaño publicado no coincide con la descarga".into());
    }
    let mut hash = Sha256::new();
    let mut received = 0u64;
    let mut buffer = [0u8; 128 * 1024];
    let mut progress = Instant::now();
    loop {
        if phase.load(Ordering::Acquire) == INSTALL_CANCELLED {
            return Err("Se canceló la descarga antes de cerrar NotDiscord.".into());
        }
        let count = response
            .read(&mut buffer)
            .map_err(|_| "La descarga se interrumpió; puedes reintentar")?;
        if count == 0 {
            break;
        }
        received = received
            .checked_add(count as u64)
            .ok_or("Tamaño de descarga no válido")?;
        if received > release.bytes {
            return Err("La descarga supera el tamaño publicado".into());
        }
        hash.update(&buffer[..count]);
        output
            .write_all(&buffer[..count])
            .map_err(|_| "No se pudo guardar la descarga")?;
        if progress.elapsed() >= Duration::from_millis(150) {
            let _ = tx.send(Event::Progress(received, release.bytes));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
            progress = Instant::now();
        }
    }
    output
        .sync_all()
        .map_err(|_| "No se pudo finalizar la descarga")?;
    drop(output);
    if received != release.bytes
        || format!("{:x}", hash.finalize()) != release.sha256.to_ascii_lowercase()
    {
        return Err("El tamaño o SHA-256 de la descarga no coincide; no se instalará".into());
    }
    let (admission_mutex, owner_mutex) = crate::instance::coordination_names()?;
    let plan = InstallPlan {
        schema: 2,
        target_root: target.to_path_buf(),
        installer,
        work_root: work.clone(),
        variant: manifest.variant.clone(),
        branch: manifest.branch.clone(),
        version: manifest.version.clone(),
        sha256: release.sha256.clone(),
        bytes: release.bytes,
        executable_sha256: release.executable_sha256.clone(),
        parent_pid: std::process::id(),
        executable: executable.clone(),
        arguments: std::env::args_os()
            .skip(1)
            .map(|arg| quote_windows_arg(&arg.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(" "),
        admission_mutex,
        owner_mutex,
    };
    let plan_path = work.join("plan.json");
    fs::write(
        &plan_path,
        serde_json::to_vec(&plan).map_err(|_| "No se pudo crear el plan de actualización")?,
    )
    .map_err(|_| "No se pudo guardar el plan de actualización")?;
    // Windows PowerShell 5 reads BOM-less source as the legacy ANSI codepage.
    let mut installer = vec![0xef, 0xbb, 0xbf];
    installer.extend_from_slice(INSTALLER.as_bytes());
    fs::write(work.join("install-update.ps1"), installer)
        .map_err(|_| "No se pudo preparar el instalador")?;
    phase.compare_exchange(
        INSTALL_DOWNLOADING, INSTALL_PREPARING, Ordering::AcqRel, Ordering::Acquire,
    ).map_err(|_| "Se canceló la descarga antes de cerrar NotDiscord.")?;
    let _ = tx.send(Event::Preparing);
    ctx.request_repaint_of(egui::ViewportId::ROOT);
    let output = installer_command(&plan_path, "Prepare")?
        .output()
        .map_err(|_| "No se pudo preparar el instalador de Windows")?;
    if !output.status.success() {
        return Err("El instalador no pasó la validación previa. Consulta %LOCALAPPDATA%\\NotDiscord\\updates".into());
    }
    launch_installer(&plan_path)?;
    staging.hand_off()?;
    Ok(plan_path)
}
fn installer_command(plan: &Path, mode: &str) -> Result<Command, String> {
    let parent = plan
        .parent()
        .ok_or("No se encontró el plan de actualización")?;
    let system =
        std::env::var_os("SystemRoot").ok_or("Windows no informó su carpeta de sistema")?;
    let mut command =
        Command::new(PathBuf::from(system).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(parent.join("install-update.ps1"))
        .args(["-Mode", mode, "-PlanPath"])
        .arg(plan);
    use std::os::windows::process::CommandExt;
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    Ok(command)
}
fn launch_installer(plan: &Path) -> Result<(), String> {
    let mut child = installer_command(plan, "Install")?
        .spawn()
        .map_err(|_| "No se pudo iniciar la instalación; la aplicación seguirá abierta")?;
    let ready = plan
        .parent()
        .ok_or("No se encontró el plan de actualización")?
        .join("installer-ready");
    let waiting = Instant::now();
    while waiting.elapsed() < Duration::from_secs(90) {
        if ready.is_file() {
            fs::write(
                ready.with_file_name("commit-install"),
                b"user-requested-update",
            )
            .map_err(|_| "No se pudo confirmar el cierre para actualizar")?;
            return Ok(());
        }
        if child
            .try_wait()
            .map_err(|_| "No se pudo comprobar el instalador")?
            .is_some()
        {
            return Err("El instalador no pudo prepararse. La aplicación seguirá abierta; consulta %LOCALAPPDATA%\\NotDiscord\\updates".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Without an acknowledgement the UI must stay open. The helper expires its
    // own 120-second wait without modifying the running installation.
    Err("El instalador no confirmó que esté preparado; no se cerrará la aplicación".into())
}
fn reject_reparse_ancestors(path: &Path) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    for current in path.ancestors() {
        if fs::symlink_metadata(current)
            .map_err(|_| "No se pudo comprobar la carpeta instalada")?
            .file_attributes()
            & 0x400
            != 0
        {
            return Err(
                "La actualización requiere una carpeta instalada sin enlaces de directorio".into(),
            );
        }
    }
    Ok(())
}
fn quote_windows_arg(text: &str) -> String {
    let mut result = String::from("\"");
    let mut slashes = 0;
    for ch in text.chars() {
        if ch == '\\' {
            slashes += 1;
        } else {
            result.extend(std::iter::repeat_n(
                '\\',
                if ch == '\"' { slashes * 2 + 1 } else { slashes },
            ));
            result.push(ch);
            slashes = 0;
        }
    }
    result.extend(std::iter::repeat_n('\\', slashes * 2));
    result.push('"');
    result
}

// SemVer precedence including numeric prerelease identifiers; build metadata is
// ignored. Parsing fails closed instead of sorting version labels alphabetically.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<String>,
}
impl Version {
    fn parse(text: &str) -> Result<Self, String> {
        if text.is_empty() || text.len() > 100 {
            return Err("La versión publicada no es SemVer".into());
        }
        let (precedence, build) = text
            .split_once('+')
            .map_or((text, None), |(a, b)| (a, Some(b)));
        let (core, pre) = precedence
            .split_once('-')
            .map_or((precedence, None), |(a, b)| (a, Some(b)));
        let ids = |value: &str, numeric_strict: bool| -> Result<Vec<String>, String> {
            value
                .split('.')
                .map(|id| {
                    if id.is_empty()
                        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                        || (numeric_strict
                            && id.bytes().all(|b| b.is_ascii_digit())
                            && id.len() > 1
                            && id.starts_with('0'))
                    {
                        Err("La versión publicada no es SemVer".into())
                    } else {
                        Ok(id.into())
                    }
                })
                .collect()
        };
        if let Some(build) = build {
            let _ = ids(build, false)?;
        }
        let parts = core.split('.').collect::<Vec<_>>();
        if parts.len() != 3 {
            return Err("La versión publicada debe incluir mayor.menor.parche".into());
        }
        let number = |part: &str| -> Result<u64, String> {
            if part.is_empty()
                || !part.bytes().all(|b| b.is_ascii_digit())
                || (part.len() > 1 && part.starts_with('0'))
            {
                Err("La versión publicada no es SemVer".into())
            } else {
                part.parse()
                    .map_err(|_| "Número de versión fuera de rango".into())
            }
        };
        Ok(Self {
            major: number(parts[0])?,
            minor: number(parts[1])?,
            patch: number(parts[2])?,
            pre: pre.map(|v| ids(v, true)).transpose()?.unwrap_or_default(),
        })
    }
}
impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        let core =
            (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != Ordering::Equal {
            return core;
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            _ => {}
        }
        for (a, b) in self.pre.iter().zip(&other.pre) {
            let an = a.bytes().all(|v| v.is_ascii_digit());
            let bn = b.bytes().all(|v| v.is_ascii_digit());
            let result = match (an, bn) {
                (true, true) => a.len().cmp(&b.len()).then_with(|| a.cmp(b)),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => a.cmp(b),
            };
            if result != Ordering::Equal {
                return result;
            }
        }
        self.pre.len().cmp(&other.pre.len())
    }
}
impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
