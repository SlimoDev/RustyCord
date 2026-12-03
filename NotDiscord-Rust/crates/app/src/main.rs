#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use eframe::egui::{self, ViewportCommand};
use notdiscord::{authentication, controller, instance, tray, ui};

use std::{path::PathBuf, sync::mpsc};
use windows::Win32::Foundation::HWND;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Exit {
    Window,
    Tray,
    Replacement,
    Update,
    System,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WindowClose {
    Hide,
    KeepVisible,
    Exit,
}

fn window_close(close_to_tray: bool, icon_ready: bool) -> WindowClose {
    match (close_to_tray, icon_ready) {
        (true, true) => WindowClose::Hide,
        (true, false) => WindowClose::KeepVisible,
        (false, _) => WindowClose::Exit,
    }
}

struct DesktopApp {
    ui: ui::NotDiscordUi,
    readiness: Option<PathBuf>,
    last: std::time::Instant,
    instance_signal: Option<std::sync::Arc<instance::ShutdownSignal>>,
    _instance_watcher: Option<instance::InstanceWatcher>,
    replacement_notice: bool,
    tray: Option<tray::Tray>,
    hidden: bool,
    closing: bool,
    pending_exit: Option<Exit>,
    confirm_tray_exit: bool,
    close_error: Option<(Exit, String)>,
    tray_notice: Option<(String, String)>,
    shutdown: tokio::sync::mpsc::UnboundedSender<notdiscord_core::models::UiAction>,
}

impl DesktopApp {
    fn restore(&mut self, ctx: &egui::Context, root: Option<HWND>) {
        self.hidden = false;
        tray::restore(ctx, root);
    }

    fn show_tray_notice(&mut self, ctx: &egui::Context, root: Option<HWND>, title: &str, body: &str) {
        let sent = self.tray.as_ref().is_some_and(|tray| tray.notify(title, body));
        if !sent {
            self.restore(ctx, root);
            self.tray_notice = Some((title.into(), body.into()));
        }
    }

    fn close_window(&mut self, ctx: &egui::Context, root: Option<HWND>) {
        let enabled = self.ui.close_to_tray();
        let icon_ready = enabled && root.is_some() && self.tray.as_mut().is_some_and(tray::Tray::verify);
        match window_close(enabled, icon_ready) {
            WindowClose::Hide => {
                self.hidden = true;
                let mut should_hide = true;
                if !self.ui.tray_hint_seen() {
                    self.show_tray_notice(ctx, root, "NotDiscord sigue abierto",
                        "Abre NotDiscord desde su icono junto al reloj. Las llamadas, el micrófono, la cámara y la emisión mantienen su estado.");
                    self.ui.record_tray_hint();
                    should_hide = self.hidden;
                }
                if should_hide && let Some(root) = root {
                    tray::hide(ctx, root);
                }
            }
            WindowClose::KeepVisible => {
                self.restore(ctx, root);
                self.tray_notice = Some(("Bandeja de Windows".into(),
                    "Windows no pudo añadir el icono. NotDiscord seguirá visible. Puedes reintentar el cierre o desactivar el ajuste.".into()));
            }
            WindowClose::Exit => self.pending_exit = Some(Exit::Window),
        }
    }

    fn finish_exit(&mut self, ctx: &egui::Context, root: Option<HWND>, exit: Exit) {
        if exit != Exit::System && !self.ui.updater().may_exit() {
            if self.hidden {
                self.restore(ctx, root);
            }
            return;
        }
        self.pending_exit = None;
        let result = if matches!(exit, Exit::Replacement | Exit::Update) {
            self.ui.prepare_orderly_close()
        } else {
            self.ui.prepare_user_exit()
        };
        if let Err(error) = result {
            if exit == Exit::Update {
                self.ui.updater().cancel_prepared(&error);
            }
            if exit != Exit::System {
                self.restore(ctx, root);
                self.close_error = Some((exit, error));
                return;
            }
        }
        self.closing = true;
        if let Some(signal) = &self.instance_signal {
            signal.mark_retiring();
        }
        if let Some(tray) = &mut self.tray {
            tray.unregister();
        }
        let _ = self.shutdown.send(notdiscord_core::models::UiAction::new("shutdown"));
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn draw_exit_dialogs(&mut self, ctx: &egui::Context) {
        if self.confirm_tray_exit {
            let modal = egui::Modal::new(egui::Id::new("tray-exit-confirmation"))
                .show(ctx, |ui| {
                    ui.heading("Salir de NotDiscord");
                    ui.label("Tienes borradores o envíos pendientes. Vuelve a NotDiscord si quieres conservar los borradores o esperar la confirmación de los envíos.");
                    if ui.button("Volver a NotDiscord").clicked() {
                        self.confirm_tray_exit = false;
                    }
                    if ui.button("Salir y descartar borradores").clicked() {
                        self.confirm_tray_exit = false;
                        self.pending_exit = Some(Exit::Tray);
                        ctx.request_repaint();
                    }
                });
            if modal.should_close() {
                self.confirm_tray_exit = false;
            }
        }
        if let Some((exit, error)) = self.close_error.clone() {
            egui::Window::new("No se pudo guardar antes de cerrar")
                .id(egui::Id::new("instance-close-error"))
                .collapsible(false).resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0., 0.])
                .show(ctx, |ui| {
                    ui.label(error);
                    if exit == Exit::Replacement {
                        ui.label("La nueva instancia espera a que termine el cierre.");
                    }
                    if exit == Exit::Update {
                        ui.label("Puedes volver a instalar la actualización cuando hayas guardado tus ajustes.");
                    } else if ui.button("Reintentar cierre").clicked() {
                        self.pending_exit = Some(exit);
                        self.close_error = None;
                        ctx.request_repaint();
                    }
                    if exit != Exit::Replacement && ui.button("Volver a NotDiscord").clicked() {
                        self.close_error = None;
                    }
                });
        }
        if let Some((title, message)) = self.tray_notice.clone() {
            egui::Window::new(title)
                .id(egui::Id::new("tray-notice"))
                .collapsible(false).resizable(false)
                .anchor(egui::Align2::CENTER_TOP, [0., 64.])
                .show(ctx, |ui| {
                    ui.label(message);
                    if ui.button("Entendido").clicked() { self.tray_notice = None; }
                });
        }
    }
}

impl eframe::App for DesktopApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(signal) = &self.instance_signal {
            signal.mark_retiring();
        }
    }
    fn clear_color(&self, _visuals: &eframe::egui::Visuals) -> [f32; 4] {
        [0., 0., 0., 0.]
    }
    fn update(&mut self, ctx: &eframe::egui::Context, frame: &mut eframe::Frame) {
        let focused=ctx.input(|input|input.focused);
        let previous_focus=ctx.data_mut(|data|{
            let key=eframe::egui::Id::new("diagnostic-root-focus");
            let previous=data.get_temp::<bool>(key);data.insert_temp(key,focused);previous
        });
        if previous_focus!=Some(focused){notdiscord_core::diagnostics::record(notdiscord_core::diagnostics::Component::Input,notdiscord_core::diagnostics::Code::FocusChanged,notdiscord_core::diagnostics::Phase::Present,u64::from(focused));}
        if self.instance_signal.is_some() && self._instance_watcher.is_none() {
            // A failed Win32 wait thread preserves the previous polling fallback.
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        if self.instance_signal.is_none() {
            self.ui.update_desktop(ctx, frame, false);
        } else if !self.closing {
            let root = tray::root_window(frame);
            let events = self.tray.as_mut().map_or_else(tray::Events::default, tray::Tray::events);
            let activation = self.instance_signal.as_ref().is_some_and(|signal| signal.take_activation());
            let replacement = self.instance_signal.as_ref().is_some_and(|signal| signal.requested());
            // A Windows notification can also restore the root via the existing
            // activation path. Observe the HWND so that rendering resumes.
            if self.hidden && root.is_some_and(tray::visible) {
                self.hidden = false;
            }
            if events.open || events.notice_clicked || activation || events.display_changed && self.hidden {
                self.restore(ctx, root);
            }
            if events.check {
                self.ui.updater().check_from_tray(ctx);
            }
            if events.end_session {
                self.finish_exit(ctx, root, Exit::System);
                return;
            }
            if replacement && self.close_error.is_none() && self.pending_exit.is_none() {
                self.pending_exit = Some(Exit::Replacement);
            } else if events.quit && self.pending_exit.is_none() {
                if self.ui.has_message_drafts() {
                    self.restore(ctx, root);
                    self.confirm_tray_exit = true;
                } else {
                    self.pending_exit = Some(Exit::Tray);
                }
            }
            if ctx.input(|input| input.viewport().close_requested()) {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                if self.pending_exit.is_none() && !self.confirm_tray_exit {
                    self.close_window(ctx, root);
                }
            }
            self.ui.update_desktop(ctx, frame, self.hidden);
            let enabled = self.ui.close_to_tray();
            let media_active = self.ui.media_active();
            let can_check = self.ui.updater().can_check();
            let registered = self.tray.as_mut().is_some_and(|tray| tray.sync(enabled, media_active, can_check));
            if self.hidden && !registered {
                self.restore(ctx, root);
            }
            if let Some(result) = self.ui.updater().take_tray_check_result() {
                if let Some(tray) = &mut self.tray {
                    tray.set_status(&result);
                }
                self.show_tray_notice(ctx, root, "Buscar actualizaciones", &result);
            }
            if self.ui.updater().take_shutdown_request() {
                if media_active || self.confirm_tray_exit {
                    let message = if media_active {
                        "Termina la llamada antes de instalar la actualización."
                    } else {
                        "Vuelve a NotDiscord para conservar tus borradores antes de instalar."
                    };
                    self.ui.updater().cancel_prepared(message);
                    self.show_tray_notice(ctx, root, "Actualización aplazada", message);
                } else {
                    self.pending_exit = Some(Exit::Update);
                }
            }
            if let Some(exit) = self.pending_exit {
                self.finish_exit(ctx, root, exit);
            }
            if !self.hidden && !self.closing {
                self.draw_exit_dialogs(ctx);
            }
        }
        if self.replacement_notice && !self.hidden && !self.closing {
            eframe::egui::Window::new("Cambio de versión de NotDiscord")
                .id(eframe::egui::Id::new("instance-replaced-notice"))
                .collapsible(false).resizable(false)
                .anchor(eframe::egui::Align2::CENTER_TOP, [0., 64.])
                .show(ctx, |ui| {
                    ui.label("La instancia anterior se cerró porque abriste otra versión de NotDiscord.");
                    ui.label("La configuración y la sesión se comparten entre ambas versiones.");
                    if ui.button("Entendido").clicked() { self.replacement_notice = false; }
                });
        }
        if let Some(path) = &self.readiness {
            if self.last.elapsed() >= std::time::Duration::from_secs(1) {
                let _ = notdiscord::storage::save_json(path, &self.ui.readiness());
                self.last = std::time::Instant::now();
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
}
fn main() -> eframe::Result {
    notdiscord_core::diagnostics::install_panic_hook();
    let args = std::env::args().collect::<Vec<_>>();
    let root = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."));
    notdiscord::notification_identity::set_app_id();
    let arg = |key: &str| {
        args.iter()
            .position(|a| a == key)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    let absolute = |p: PathBuf| std::path::absolute(&p).unwrap_or(p);
    if args.iter().any(|a| a == "--login") {
        let data = absolute(arg("--data-dir").unwrap_or_else(|| root.join(notdiscord::brand::DATA_DIRECTORY)));
        authentication::login_process(&data);
        return Ok(());
    }
    let preview = arg("--preview").map(absolute);
    let legacy_sources = notdiscord::shared_state::legacy_directories(&root, arg("--data-dir").map(absolute));
    let (data, desktop_instance) = if preview.is_some() {
        // Explicit offline fixtures keep their own files and never migrate or
        // replace a running signed-in desktop application.
        (absolute(arg("--data-dir").unwrap_or_else(|| root.join(notdiscord::brand::DATA_DIRECTORY))), None)
    } else {
        let initialized = (|| -> Result<Option<_>, String> {
            let data = notdiscord::shared_state::directory(arg("--shared-data-dir").map(absolute))?;
            let Some(instance) = instance::InstanceGuard::acquire(&data, &root)? else {
                return Ok(None);
            };
            notdiscord::shared_state::initialize(&data, &legacy_sources)?;
            let data = std::fs::canonicalize(&data).map_err(|_| "No se pudo abrir la carpeta compartida.")?;
            Ok(Some((data, Some(instance))))
        })();
        match initialized {
            Ok(Some(value)) => value,
            Ok(None) => return Ok(()),
            Err(error) => { notdiscord::instance::show_startup_error(&error); return Ok(()); }
        }
    };
    let instance_signal = desktop_instance.as_ref().map(|instance| instance.signal());
    let tray_identity = desktop_instance.as_ref().map(|instance| instance.activation_identity().to_owned());
    let diagnostic_session=notdiscord_core::diagnostics::initialise(&data,&notdiscord::updates::installed_version());
    let replacement_notice = desktop_instance.as_ref().is_some_and(|instance| instance.replaced_previous());
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()
        .expect("Runtime Rust no disponible");
    let (commands, commands_rx) = tokio::sync::mpsc::unbounded_channel();
    let (updates_tx, updates) = mpsc::channel();
    let controller_data = data.clone();
    let controller_root = absolute(arg("--runtime-root").unwrap_or(root.clone()));
    let runtime_handle = runtime.handle().clone();
    let fixture = arg("--fixture").map(absolute);
    let shutdown = commands.clone();
    let app_shutdown = commands.clone();
    let task = std::sync::Arc::new(std::sync::Mutex::new(None));
    let task_created = task.clone();
    let readiness = arg("--readiness-file").map(absolute);
    if preview.is_none() {
        if let Ok(exe) = std::env::current_exe() {
            let _ = notdiscord::notification_identity::register(&exe, &controller_root, &data);
        }
    }
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([760.0, 650.0])
        .with_maximized(preview.is_none())
        .with_transparent(true)
        .with_decorations(false);
    if let Ok(icon) = image::load_from_memory(include_bytes!("../../../assets/discord.ico")) {
        let icon = icon.to_rgba8();
        viewport = viewport.with_icon(eframe::egui::IconData {
            width: icon.width(),
            height: icon.height(),
            rgba: icon.into_raw(),
        });
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    let ui_ready=std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ui_created=ui_ready.clone();
    let result = eframe::run_native(
        notdiscord::brand::NAME,
        options,
        Box::new(move |cc| {
            let ctx = cc.egui_ctx.clone();
            let instance_watcher = instance_signal.as_ref().and_then(|signal| signal.wake_ui(&ctx).ok());
            let tray = tray_identity.as_deref().and_then(|identity| {
                let shutdown = app_shutdown.clone();
                let signal = instance_signal.clone();
                tray::Tray::new(&ctx, identity, move || {
                    if let Some(signal) = &signal {
                        signal.mark_retiring();
                    }
                    let _ = shutdown.send(notdiscord_core::models::UiAction::new("shutdown"));
                })
            });
            if preview.is_none() {
                let running = runtime_handle.spawn(controller::run(
                    controller_root,
                    controller_data,
                    commands_rx,
                    updates_tx,
                    ctx,
                ));
                *task_created.lock().unwrap() = Some(running);
            } else {
                let snapshot = fixture
                    .and_then(|p| std::fs::read(p).ok())
                    .and_then(|bytes| {
                        serde_json::from_slice::<notdiscord_core::models::AppSnapshot>(&bytes).ok()
                    })
                    .unwrap_or_else(notdiscord_core::models::AppSnapshot::welcome);
                let _ = updates_tx.send(ui::UiUpdate::Snapshot(snapshot));
            }
            let mut app = ui::NotDiscordUi::new(cc, data, commands, updates);
            if let Some(path) = preview {
                app.set_preview(path);
                if let Some(delay) = args
                    .iter()
                    .position(|arg| arg == "--preview-duration-ms")
                    .and_then(|index| args.get(index + 1))
                    .and_then(|arg| arg.parse::<u64>().ok())
                {
                    app.set_preview_delay(delay);
                }
            }
            let desktop=DesktopApp {
                ui: app,
                readiness,
                last: std::time::Instant::now(),
                instance_signal,
                _instance_watcher: instance_watcher,
                replacement_notice,
                tray,
                hidden: false,
                closing: false,
                pending_exit: None,
                confirm_tray_exit: false,
                close_error: None,
                tray_notice: None,
                shutdown: app_shutdown,
            };
            ui_created.store(true,std::sync::atomic::Ordering::Release);
            Ok(Box::new(desktop))
        }),
    );
    let _ = shutdown.send(notdiscord_core::models::UiAction::new("shutdown"));
    if result.is_err(){
        use notdiscord_core::diagnostics::{record,Component,Code,Phase};
        if ui_ready.load(std::sync::atomic::Ordering::Acquire){record(Component::App,Code::Recoverable,Phase::Present,0);}
        else{record(Component::App,Code::AppStartFailed,Phase::Start,0);}
    }
    if let Some(task) = task.lock().unwrap().take() {
        runtime.block_on(async {
            use notdiscord_core::diagnostics::{record,Component,Code,Phase};
            match tokio::time::timeout(std::time::Duration::from_secs(30), task).await {
                Ok(Ok(()))=>{},Ok(Err(error))=>record(Component::Controller,if error.is_cancelled(){Code::TaskCancelled}else{Code::TaskFailed},Phase::Stop,0),
                Err(_)=>record(Component::Controller,Code::TaskTimeout,Phase::Stop,0),
            }
        });
    }
    // Releasing ownership before controller/runtime teardown would let the new
    // edition read stale preferences or contend for still-open media files.
    drop(runtime);
    drop(desktop_instance);
    drop(diagnostic_session);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_can_hide_only_after_windows_confirms_the_icon() {
        assert_eq!(window_close(true, true), WindowClose::Hide);
        assert_eq!(window_close(true, false), WindowClose::KeepVisible);
        assert_eq!(window_close(false, true), WindowClose::Exit);
        assert_eq!(window_close(false, false), WindowClose::Exit);
    }
}
