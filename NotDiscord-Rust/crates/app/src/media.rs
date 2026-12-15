//! Private, bounded IPC. Operational rejections never terminate a working call.
use notdiscord_core::diagnostics::{
    MediaCommand, MediaCommandRejection, MediaRejectionCause, record_media_rejection,
};
use notdiscord_core::video::{
    HEADER_LEN, LatestFrames, SharedVideoFrames, VideoFrame, decode_header,
};
use serde_json::{Value, json};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{
        AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
        BufReader,
    },
    net::windows::named_pipe::ServerOptions,
    sync::{mpsc, oneshot, watch},
};
#[path = "media_events.rs"]
pub(crate) mod events;
static NEXT_VIDEO_NAMESPACE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static NEXT_DIAGNOSTIC_SCOPE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static CAPTURE_GATE: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
static RECEIVER_GATE: std::sync::OnceLock<Arc<tokio::sync::Semaphore>> = std::sync::OnceLock::new();
const MAX_RESPONSE: usize = 262144;
const MAX_REQUEST: usize = 1024 * 1024;
const HOST_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HOST_READY_TIMEOUT: Duration = Duration::from_secs(10);
pub(crate) const HOST_HANDSHAKE_TIMEOUT: Duration = HOST_CONNECT_TIMEOUT.saturating_add(HOST_READY_TIMEOUT);
pub(crate) const CONTROL_TIMEOUT: Duration = Duration::from_secs(35);
// Video namespace zero is shared by every primary host. Diagnostics need a
// distinct owner even when a replacement restarts its capture token at one.
fn next_diagnostic_scope() -> u64 {
    NEXT_DIAGNOSTIC_SCOPE.fetch_update(
        std::sync::atomic::Ordering::Relaxed,
        std::sync::atomic::Ordering::Relaxed,
        |current| current.checked_add(1),
    ).unwrap_or(0)
}
fn capture_gate()->Arc<tokio::sync::Semaphore> {
    CAPTURE_GATE.get_or_init(||Arc::new(tokio::sync::Semaphore::new(1))).clone()
}
/// A cancelled cleanup must not release the capture slot without an exit.
struct ExitLease {
    permit:Option<tokio::sync::OwnedSemaphorePermit>,
    gate:Arc<tokio::sync::Semaphore>,
    confirmed:bool,
}
impl Drop for ExitLease {
    fn drop(&mut self) {
        if self.permit.is_some() && !self.confirmed {self.gate.close();}
    }
}
/// The native process owns the capture permit, including throughout startup.
/// Constructor cancellation and abandoned OpenSlots retire this owner too.
struct ProcessOwner {
    child:Option<tokio::process::Child>,
    permit:Option<tokio::sync::OwnedSemaphorePermit>,
    gate:Arc<tokio::sync::Semaphore>,
}
impl std::ops::Deref for ProcessOwner {
    type Target=tokio::process::Child;
    fn deref(&self)->&Self::Target {self.child.as_ref().expect("owned media process")}
}
impl std::ops::DerefMut for ProcessOwner {
    fn deref_mut(&mut self)->&mut Self::Target {self.child.as_mut().expect("owned media process")}
}
impl Drop for ProcessOwner {
    fn drop(&mut self) {
        let Some(mut child)=self.child.take() else {return;};
        let mut lease=ExitLease {permit:self.permit.take(),gate:self.gate.clone(),confirmed:false};
        if matches!(child.try_wait(),Ok(Some(_))) {
            lease.confirmed=true;
            return;
        }
        // Request termination synchronously so cancellation cannot leave a
        // native owner waiting for the cleanup task's first poll.
        let _=child.start_kill();
        if let Ok(runtime)=tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                lease.confirmed=child.wait().await.is_ok();
                // If this future is dropped, ExitLease closes the gate before
                // its permit can become available to a replacement runtime.
                drop(lease);
            });
        }
        // Without a runtime the lease fails closed; Child's kill-on-drop
        // remains a last termination request, never an exit confirmation.
    }
}
struct Request {
    kind: String,
    args: Value,
    done: oneshot::Sender<Result<Value, String>>,
    cancel: Option<tokio_util::sync::CancellationToken>,
}
impl Request {
    fn revoked(&self) -> bool {
        self.cancel.as_ref().is_some_and(tokio_util::sync::CancellationToken::is_cancelled)
    }
}
struct ControlExit {
    code: &'static str,
    message: String,
    intentional: bool,
    pending: Vec<oneshot::Sender<Result<Value,String>>>,
}
impl ControlExit {
    fn new(code:&'static str,message:impl Into<String>,intentional:bool)->Self {
        Self {code,message:message.into(),intentional,pending:Vec::new()}
    }
    fn with_pending(mut self,pending:oneshot::Sender<Result<Value,String>>)->Self {
        self.pending.push(pending);self
    }
}
fn early_host_exit(status:std::io::Result<std::process::ExitStatus>)->String {
    let exit_code=status.ok().and_then(|status|status.code());
    notdiscord_core::diagnostics::record(notdiscord_core::diagnostics::Component::Media,notdiscord_core::diagnostics::Code::HostExited,notdiscord_core::diagnostics::Phase::Start,exit_code.unwrap_or(0) as u64);
    match exit_code {
        Some(code)=>format!("El proceso multimedia terminó durante el inicio con código 0x{:08X}.",code as u32),
        None=>"El proceso multimedia terminó durante el inicio sin confirmar su estado.".into(),
    }
}
#[derive(Clone)]
pub struct MediaBridge {
    commands: Arc<mpsc::Sender<Request>>,
    close: tokio_util::sync::CancellationToken,
    process_closed: watch::Receiver<Option<Result<(),String>>>,
    video_frames: SharedVideoFrames,
    video_namespace: u64,
    diagnostic_scope: u64,
    overloaded: Arc<std::sync::atomic::AtomicBool>,
}
impl MediaBridge {
    pub fn is_available(root: &Path) -> bool {
        let config: Value = crate::storage::read_json(&root.join("runtime.json"), 16384);
        let exe = resolve(
            root,
            config["MediaHostExe"]
                .as_str()
                .unwrap_or("media-host/runtime/NotDiscord.Media.exe"),
        );
        let native = resolve(
            root,
            config["NativeRoot"]
                .as_str()
                .unwrap_or("media-host/runtime"),
        );
        exe.is_file()
            && root.join("NotDiscord.Media.node").is_file()
            && native
                .join("resources/standalone_modules/discord_voice/discord_voice.node")
                .is_file()
    }
    pub fn close(&self) {
        self.close.cancel();
        clear_video_namespace(&self.video_frames,self.video_namespace);
    }
    /// Cancellation requests shutdown; only the process owner can confirm it.
    /// An absent owner or an unconfirmed exit leaves the caller's barrier shut.
    pub async fn await_closed(&self)->Result<(),String> {
        let mut closed=self.process_closed.clone();
        loop {
            let result=closed.borrow_and_update().clone();
            if let Some(result)=result {return result;}
            closed.changed().await.map_err(|_|"No se pudo confirmar el cierre del host multimedia.".to_owned())?;
        }
    }
    pub async fn close_and_wait(&self)->Result<(),String> {
        self.close();
        self.await_closed().await
    }
    pub fn video_frames(&self) -> SharedVideoFrames {
        self.video_frames.clone()
    }
    pub fn same_instance(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.commands, &other.commands)
    }
    pub fn owns_video_id(&self,id:u64)->bool { id>>32==self.video_namespace>>32 }
    pub fn clear_video_frames(&self) {clear_video_namespace(&self.video_frames,self.video_namespace);}
    pub(crate) fn diagnostic_scope(&self)->u64 {self.diagnostic_scope}
    pub async fn start(
        root: &Path,
        data: &Path,
        events: events::Sender,
        ctx: eframe::egui::Context,
    ) -> Result<Self, String> {
        Self::start_scoped(root,data,events,ctx,None).await
    }
    pub async fn start_receiver(root:&Path,data:&Path,events:events::Sender,ctx:eframe::egui::Context,frames:SharedVideoFrames)->Result<Self,String> {
        let sequence=NEXT_VIDEO_NAMESPACE.fetch_add(1,std::sync::atomic::Ordering::Relaxed);
        if sequence>1_000_000 {return Err("Se agotaron los identificadores de vídeo de esta sesión.".into());}
        Self::start_scoped(root,data,events,ctx,Some((sequence<<32,frames))).await
    }
    async fn start_scoped(root:&Path,data:&Path,events:events::Sender,ctx:eframe::egui::Context,scope:Option<(u64,SharedVideoFrames)>)->Result<Self,String> {
        if !events.available() {return Err("No hay capacidad para otra entrega multimedia.".into());}
        let normal_root = normal_path(root);
        let root = normal_root.as_path();
        let normal_data = normal_path(data);
        let data = normal_data.as_path();
        let config: Value = crate::storage::read_json(&root.join("runtime.json"), 16384);
        let executable = resolve(
            root,
            config["MediaHostExe"]
                .as_str()
                .unwrap_or("media-host/runtime/NotDiscord.Media.exe"),
        );
        let native = resolve(
            root,
            config["NativeRoot"]
                .as_str()
                .unwrap_or("media-host/runtime"),
        );
        let addon = root.join("NotDiscord.Media.node");
        if !executable.is_file() || !addon.is_file() || !native.is_dir() {
            return Err(
                "No se encontraron el host y motor multimedia de esta distribución.".into(),
            );
        }
        let name = format!(
            r"\\.\pipe\NotDiscord.Media.{}",
            uuid::Uuid::new_v4().simple()
        );
        let server = private_pipe(&name)?;
        let video_name = format!("{name}.Frames");
        let video_server = private_pipe(&video_name)?;
        let is_capture_owner=scope.is_none();
        let (video_namespace,video_frames)=scope.unwrap_or_else(||(0,Arc::new(std::sync::Mutex::new(LatestFrames::default()))));
        let diagnostic_scope = next_diagnostic_scope();
        if diagnostic_scope == 0 { return Err("Se agotaron los identificadores locales de diagnóstico.".into()); }
        let gate=if is_capture_owner {capture_gate()} else {RECEIVER_GATE.get_or_init(||Arc::new(tokio::sync::Semaphore::new(1))).clone()};
        let capture_permit=Some(gate.clone().acquire_owned().await.map_err(|_|"No se confirmó el cierre del host multimedia anterior. Reinicia la aplicación antes de reemplazarlo.")?);
        let child = tokio::process::Command::new(&executable)
            .env_remove("ELECTRON_RUN_AS_NODE")
            .env_remove("NODE_OPTIONS")
            .env_remove("NOTDISCORD_MEDIA_PROBE")
            .env("NOTDISCORD_APP_ID", crate::brand::APP_ID)
            .env("NOTDISCORD_NATIVE_ROOT", native)
            .env("NOTDISCORD_RUST_ADDON", addon)
            .env("NOTDISCORD_MEDIA_PIPE", &name)
            .env("NOTDISCORD_VIDEO_PIPE", &video_name)
            .env("NOTDISCORD_VIDEO_NAMESPACE",video_namespace.to_string())
            .env("NOTDISCORD_MEDIA_DATA", data.join("media"))
            .current_dir(root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x08000000)
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "No se pudo abrir el host multimedia.")?;
        let mut process=ProcessOwner {child:Some(child),permit:capture_permit,gate};
        let expected = process.id().ok_or("El host multimedia terminó.")?;
        let job = ProcessJob::attach(expected)?;
        tokio::select! {
            status=process.wait()=>return Err(early_host_exit(status)),
            connected=tokio::time::timeout(HOST_CONNECT_TIMEOUT,server.connect())=>{
                connected.map_err(|_|"El host multimedia no respondió.")?.map_err(|_|"Se cerró el canal multimedia.")?;
            }
        }
        let mut client = 0;
        if unsafe { GetNamedPipeClientProcessId(server.as_raw_handle(), &mut client) } == 0
            || client != expected
        {
            let _ = process.kill().await;
            return Err("El proceso multimedia no corresponde a esta sesión.".into());
        }
        let (read, write) = tokio::io::split(server);
        let mut reader = BufReader::new(read);
        let ready=tokio::select! {
            status=process.wait()=>return Err(early_host_exit(status)),
            ready=tokio::time::timeout(HOST_READY_TIMEOUT,read_frame(&mut reader))=>{
                ready.map_err(|_|"El host multimedia no confirmó el inicio.")??.ok_or("El host multimedia se cerró.")?
            }
        };
        validate_ready(&ready)?;
        let _ = events.send(ready);
        let (tx, rx) = mpsc::channel::<Request>(16);
        let close = tokio_util::sync::CancellationToken::new();
        events.bind_close(close.clone());
        let (process_done,process_closed)=watch::channel(None);
        let video_close = close.clone();
        let frames = video_frames.clone();
        let video_events = events.clone();
        let (video_failure_tx,video_failure_rx)=oneshot::channel::<String>();
        tokio::spawn(async move {
            let result = tokio::select! {_=video_close.cancelled()=>Ok(()),result=read_video_lane_scoped(video_server,expected,frames.clone(),ctx,video_namespace)=>result};
            clear_video_namespace(&frames,video_namespace);
            if let Err(message)=result && !video_close.is_cancelled() {
                if video_namespace!=0 {let _=video_failure_tx.send(message);}
                else {let _=video_events.send(json!({"event":"videoError","message":message,"error":{"code":"VIDEO_PIPE_FAILED"}}));}
            }
        });
        let overloaded=Arc::new(std::sync::atomic::AtomicBool::new(false));
        let overload_reason=overloaded.clone();
        let closed = close.clone();
        let frames = video_frames.clone();
        tokio::spawn(async move {
            let mut reason=tokio::select! {
                _=closed.cancelled()=>if overload_reason.load(std::sync::atomic::Ordering::Acquire){ControlExit::new("HOST_CONTROL_CAPACITY","La cola local de control no pudo admitir una parada; el host se cerró de forma segura.",false)}else{ControlExit::new("HOST_STOP_REQUESTED","Se cerró el receptor solicitado.",true)},
                reason=serve_scoped(reader,write,rx,events.clone(),Some(frames.clone()),video_namespace,diagnostic_scope,(video_namespace!=0).then_some(video_failure_rx))=>reason,
            };
            closed.cancel();
            clear_video_namespace(&frames,video_namespace);
            let mut forced=false;
            let status=match tokio::time::timeout(Duration::from_secs(3),process.wait()).await {
                Ok(Ok(status))=>Some(status),
                // A failed wait is not an exit. The forced path must also
                // observe termination before allowing another capture host.
                Ok(Err(_))|Err(_)=>{
                    forced=true;
                    let _=process.kill().await;
                    process.try_wait().ok().flatten()
                },
            };
            drop(job);
            process_done.send_replace(Some(if status.is_some() {Ok(())}else{
                Err("No se pudo confirmar el cierre del host multimedia; la llamada anterior sigue bloqueando una captura nueva.".into())
            }));
            if !reason.intentional {
                let exit_code=status.and_then(|status|status.code());
                let code=if exit_code.is_some_and(|code|code!=0) {"HOST_PROCESS_EXIT"}else{reason.code};
                let fatal=json!({"event":"fatal","error":{"code":code,"message":reason.message,"controlCode":reason.code,"exitCode":exit_code,"forcedStop":forced}});
                crate::diagnostics::media_event(&fatal);
                let _=events.send(fatal);
                // A request failure and its fatal event travel through separate
                // actor tasks. Return the observed exit reason through both so
                // whichever wins cannot replace it with a generic IPC error.
                if !reason.pending.is_empty() {
                    let message=if code=="HOST_PROCESS_EXIT" {
                        format!("El proceso receptor terminó con código 0x{:08X}.",exit_code.unwrap_or(0) as u32)
                    } else {reason.message};
                    for done in reason.pending.drain(..) {let _=done.send(Err(message.clone()));}
                }
            }
        });
        Ok(Self {
            commands: Arc::new(tx),
            close,
            process_closed,
            video_frames,
            video_namespace,
            diagnostic_scope,
            overloaded,
        })
    }
    pub async fn command(&self, kind: &str, args: Value) -> Result<Value, String> {
        self.command_scoped(kind, args, None).await
    }
    pub(crate) async fn command_scoped(
        &self, kind: &str, args: Value, cancel: Option<tokio_util::sync::CancellationToken>,
    ) -> Result<Value, String> {
        if self.close.is_cancelled() {
            if kind == "stopMediaPreview" {
                self.await_closed().await?;
                return Ok(Value::Null);
            }
            return Err("El host multimedia se cerró.".into());
        }
        if cancel.as_ref().is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
            return Err(MEDIA_COMMAND_CANCELLED.into());
        }
        let permit = if kind == "stopMediaPreview" {
            // A preview already accepted by the host keeps its owner until a
            // stop is admitted or the host confirms that it has exited.
            let reserve = tokio::select! {
                result = tokio::time::timeout(Duration::from_secs(35), self.commands.reserve()) => result,
                _ = self.close.cancelled() => {
                    self.await_closed().await?;
                    return Ok(Value::Null);
                }
            };
            match reserve {
                Ok(Ok(permit)) => permit,
                Ok(Err(_)) => {
                    self.await_closed().await?;
                    return Ok(Value::Null);
                }
                Err(_) => {
                    self.overloaded.store(true, std::sync::atomic::Ordering::Release);
                    self.close();
                    self.await_closed().await?;
                    return Err("El control multimedia estaba ocupado. Se confirmó el cierre del host local.".into());
                }
            }
        } else { match self.commands.try_reserve() {
            Ok(permit)=>permit,
            Err(mpsc::error::TrySendError::Closed(_))=>return Err("El host multimedia no está disponible.".into()),
            Err(mpsc::error::TrySendError::Full(_))=>{
                if matches!(kind,"stopShare"|"stopCamera"|"stopWatchStream"|"stopMicTest"|"disconnect"|"shutdown") {
                    self.overloaded.store(true,std::sync::atomic::Ordering::Release);self.close();
                    self.await_closed().await?;
                    return Err("HOST_CONTROL_CAPACITY: se confirmó el cierre del host porque no podía admitir una parada local.".into());
                }
                return Err("MEDIA_CAPACITY_DEFERRED: el control local está ocupado; esta orden no se emitió.".into());
            }
        }};
        prepare_video_request(kind,&args,Some(&self.video_frames),self.video_namespace)?;
        let (tx, rx) = oneshot::channel();
        permit.send(Request {kind:kind.into(),args,done:tx,cancel});
        rx.await
            .map_err(|_| "El host multimedia se cerró.".to_owned())?
    }
    #[cfg(test)]
    pub(crate) fn fake_receiver<F>(respond:F,frames:SharedVideoFrames)->(Self,Arc<std::sync::Mutex<Vec<String>>>)
    where F:FnMut(&str,&Value)->Result<Value,String>+Send+'static {
        let (mut bridge,calls)=Self::fake(respond);bridge.video_frames=frames;
        bridge.video_namespace=NEXT_VIDEO_NAMESPACE.fetch_add(1,std::sync::atomic::Ordering::Relaxed)<<32;(bridge,calls)
    }
    #[cfg(test)]
    pub(crate) fn fake_video_id(&self)->u64 {self.video_namespace+1}
    #[cfg(test)]
    pub(crate) fn fake_close_confirmation(&mut self) -> watch::Sender<Option<Result<(), String>>> {
        let (sender, receiver) = watch::channel(None);
        self.process_closed = receiver;
        sender
    }
    #[cfg(test)]
    pub(crate) fn fake<F>(mut respond: F) -> (Self, Arc<std::sync::Mutex<Vec<String>>>)
    where
        F: FnMut(&str, &Value) -> Result<Value, String> + Send + 'static,
    {
        let (tx, mut rx) = mpsc::channel::<Request>(16);
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = calls.clone();
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                if r.revoked() {
                    let _ = r.done.send(Err(MEDIA_COMMAND_CANCELLED.into()));
                    continue;
                }
                record.lock().unwrap().push(r.kind.clone());
                let value = respond(&r.kind, &r.args);
                let _ = r.done.send(value);
            }
        });
        (
            Self {
                commands: Arc::new(tx),
                close: tokio_util::sync::CancellationToken::new(),
                process_closed: watch::channel(Some(Ok(()))).1,
                video_frames: Arc::new(std::sync::Mutex::new(LatestFrames::default())),
                video_namespace:0,
                diagnostic_scope:next_diagnostic_scope(),
                overloaded:Arc::new(std::sync::atomic::AtomicBool::new(false)),
            },
            calls,
        )
    }
}
#[cfg(test)]
async fn read_video_lane(
    server: tokio::net::windows::named_pipe::NamedPipeServer,
    expected: u32,
    frames: SharedVideoFrames,
    ctx: eframe::egui::Context,
) -> Result<(), String> {
    read_video_lane_scoped(server,expected,frames,ctx,0).await
}
async fn read_video_lane_scoped(
    mut server: tokio::net::windows::named_pipe::NamedPipeServer,
    expected:u32,frames:SharedVideoFrames,ctx:eframe::egui::Context,video_namespace:u64,
)->Result<(),String> {
    tokio::time::timeout(Duration::from_secs(15), server.connect())
        .await
        .map_err(|_| "No respondió el canal de vídeo.")?
        .map_err(|_| "Se cerró el canal de vídeo.")?;
    let mut client = 0;
    if unsafe { GetNamedPipeClientProcessId(server.as_raw_handle(), &mut client) } == 0
        || client != expected
    {
        return Err("El proceso del canal de vídeo no corresponde a esta sesión.".into());
    }
    loop {
        let mut bytes = [0; HEADER_LEN];
        server
            .read_exact(&mut bytes)
            .await
            .map_err(|_| "Se cerró el canal de vídeo.")?;
        let header = decode_header(&bytes)?;
        let len = header.len as usize;
        let target = if header.subscription_id >> 32 == video_namespace >> 32 {
            let mut store = frames.lock().unwrap();
            store
                .key(header.subscription_id)
                .map(|key| (key, store.take_buffer(key, len)))
        } else {
            None
        };
        let Some((key, recycled)) = target else {
            let copied = tokio::io::copy(
                &mut (&mut server).take(header.len as u64),
                &mut tokio::io::sink(),
            )
            .await
            .map_err(|_| "Fotograma incompleto.")?;
            if copied != header.len as u64 {
                return Err("Fotograma incompleto.".into());
            }
            continue;
        };
        let mut rgba = recycled.unwrap_or_else(|| vec![0; len]);
        server
            .read_exact(&mut rgba)
            .await
            .map_err(|_| "Fotograma incompleto.")?;
        let accepted = frames.lock().unwrap().publish_for_slot(
            key,
            VideoFrame {
                subscription_id: header.subscription_id,
                sequence: header.sequence,
                width: header.width,
                height: header.height,
                rgba,
            },
        );
        if accepted {
            ctx.request_repaint();
        }
    }
}
#[cfg(test)]
fn emit_event(
    value: Value,
    events: &events::Sender,
    frames: Option<&SharedVideoFrames>,
) {
    emit_scoped_event(value,events,frames,0,0);
}
fn clear_video_namespace(frames:&SharedVideoFrames,namespace:u64) {
    let mut frames=frames.lock().unwrap();
    for id in frames.active_ids().into_iter().filter(|id|id>>32==namespace>>32) {frames.remove(id);}
}
fn emit_scoped_event(value:Value,events:&events::Sender,frames:Option<&SharedVideoFrames>,namespace:u64,diagnostic_scope:u64) {
    crate::diagnostics::media_event_scoped(&value,diagnostic_scope);
    if value["event"] == "videoStream" {
        if let (Some(frames), Some(id)) = (frames, value["id"].as_u64()) {
            if id>>32!=namespace>>32 {return;}
            let mut frames = frames.lock().unwrap();
            if value["active"] == true || matches!(value["state"].as_str(),Some("loading"|"waiting"|"starting")) {
                frames.activate(id);
            } else if value["state"]!="paused" {
                frames.remove(id);
            }
            // A temporary native/DAVE suspension can race an explicit enable.
            // Keep its registration; explicit hide removes it before the command,
            // and removed/error metadata or receiver teardown releases it.
        }
    }
    let _ = events.send(value);
}
fn prepare_video_request(kind:&str,args:&Value,frames:Option<&SharedVideoFrames>,namespace:u64)->Result<(),String> {
    if kind!="setVideoStreamVisible" {return Ok(());}
    let id=args["id"].as_u64().filter(|id|*id>0&&*id>>32==namespace>>32).ok_or("La fuente de vídeo ya no pertenece a este receptor.")?;
    let visible=args["visible"].as_bool().ok_or("La visibilidad de vídeo no es válida.")?;
    if let Some(frames)=frames {
        let mut frames=frames.lock().unwrap();
        if visible {
            if !frames.activate(id) {return Err("Cierra otro vídeo antes de abrir esta fuente.".into());}
        } else {frames.remove(id);}
    }
    Ok(())
}
fn resolve(root: &Path, path: &str) -> std::path::PathBuf {
    let path = std::path::PathBuf::from(path);
    if path.is_relative() {
        root.join(path)
    } else {
        path
    }
}
fn normal_path(path: &Path) -> std::path::PathBuf {
    let text = path.as_os_str().to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(rest)
    } else {
        path.to_owned()
    }
}
fn validate_ready(v: &Value) -> Result<(), String> {
    if v["event"] != "ready" || v["protocol"] != 1 || v["nativeInitialized"] != false {
        return Err("Contrato multimedia incompatible.".into());
    }
    Ok(())
}
async fn read_frame<R: AsyncBufRead + Unpin>(reader: &mut R) -> Result<Option<Value>, String> {
    let mut bytes = Vec::with_capacity(2048);
    read_frame_buffered(reader, &mut bytes).await
}
async fn read_frame_buffered<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    bytes: &mut Vec<u8>,
) -> Result<Option<Value>, String> {
    loop {
        let available = reader
            .fill_buf()
            .await
            .map_err(|_| "El host multimedia se cerró.")?;
        if available.is_empty() {
            return if bytes.is_empty() {
                Ok(None)
            } else {
                Err("Trama multimedia incompleta.".into())
            };
        }
        let newline = available.iter().position(|b| *b == b'\n');
        let length = newline.unwrap_or(available.len());
        if bytes.len() + length > MAX_RESPONSE {
            return Err("Respuesta multimedia demasiado grande.".into());
        }
        bytes.extend_from_slice(&available[..length]);
        reader.consume(length + usize::from(newline.is_some()));
        if newline.is_some() {
            let result = serde_json::from_slice(&bytes)
                .map(Some)
                .map_err(|_| "Respuesta multimedia no válida.".into());
            bytes.clear();
            return result;
        }
    }
}
#[cfg(test)]
async fn serve<R, W>(
    reader: BufReader<R>,
    writer: W,
    requests: mpsc::Receiver<Request>,
    events: events::Sender,
) where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    serve_with_video(reader, writer, requests, events, None).await
}
#[cfg(test)]
async fn serve_with_video<R, W>(
    reader: BufReader<R>,
    writer: W,
    requests: mpsc::Receiver<Request>,
    events: events::Sender,
    frames: Option<SharedVideoFrames>,
) where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut reason=serve_scoped(reader,writer,requests,events,frames,0,0,None).await;
    for done in reason.pending.drain(..) {let _=done.send(Err(reason.message.clone()));}
}
async fn read_video_failure(receiver:&mut Option<oneshot::Receiver<String>>)->String {
    if let Some(receiver)=receiver.as_mut() && let Ok(message)=receiver.await {return message;}
    *receiver=None;
    std::future::pending().await
}
pub(crate) const MEDIA_COMMAND_CANCELLED: &str = "Se canceló la selección multimedia.";

fn command_failure(command: &str, error: &Value) -> String {
    let code = error["code"].as_str().unwrap_or("");
    if matches!(command, "listCameras" | "listSources")
        && matches!(code, "ACCESS_DENIED" | "PERMISSION_DENIED" | "E_ACCESSDENIED" | "0x80070005")
    {
        return "ACCESS_DENIED: El sistema denegó el inventario de fuentes.".into();
    }
    let Some(rejection) = classify_media_rejection(command, code) else {
        return "No se pudo completar la operación multimedia.".into();
    };
    record_media_rejection(rejection);
    media_rejection_message(rejection).into()
}

fn classify_media_rejection(command: &str, code: &str) -> Option<MediaCommandRejection> {
    use MediaCommand::*;
    use MediaRejectionCause::*;

    let command = match command {
        "capabilities" => Capabilities,
        "configureAudio" => ConfigureAudio,
        "connectVoice" => ConnectVoice,
        "mute" | "deafen" => AudioControl,
        "disconnect" => Disconnect,
        "setVideoVisible" => SetVideoVisible,
        _ => return None,
    };
    let cause = match code {
        "INVALID_ARGUMENT" => InvalidArgument,
        "INVALID_ENDPOINT" => InvalidEndpoint,
        "NOT_IN_VOICE" | "INVALID_VOICE_ORDER" | "VOICE_NOT_CONNECTED" => SessionUnavailable,
        "INVALID_AUDIO_SETTING" => InvalidAudioSetting,
        "INVALID_VOLUME" => InvalidVolume,
        "INVALID_VOLUME_REVISION" => InvalidVolumeRevision,
        "INVALID_STREAM_VOLUME" => InvalidStreamVolume,
        "INVALID_SENSITIVITY" => InvalidSensitivity,
        "DAVE_UNAVAILABLE" => DaveUnavailable,
        "NATIVE_CALL_FAILED" => NativeCallFailed,
        "NATIVE_TIMEOUT" => NativeTimeout,
        "NATIVE_RELEASE_UNKNOWN" => NativeReleaseUnknown,
        "CLOSE_BARRIER_BUSY" => CloseBarrierBusy,
        "QUEUE_LIMIT" => QueueLimit,
        "ACCESS_DENIED" | "PERMISSION_DENIED" | "E_ACCESSDENIED" | "0x80070005" => AccessDenied,
        "MEDIA_FAILED" => MediaFailed,
        _ => Unknown,
    };
    Some(MediaCommandRejection { command, cause })
}

fn media_rejection_message(rejection: MediaCommandRejection) -> &'static str {
    use MediaCommand::*;
    use MediaRejectionCause::*;

    match (rejection.command, rejection.cause) {
        (ConnectVoice, InvalidEndpoint) => "La dirección del servidor de voz recibida de Discord no es válida.",
        (ConnectVoice, InvalidArgument) => "El motor rechazó los datos de la sesión de voz.",
        (ConnectVoice, InvalidVolume | InvalidVolumeRevision) => "El motor rechazó los ajustes de volumen de los participantes.",
        (ConfigureAudio, InvalidArgument | InvalidAudioSetting | InvalidVolume
            | InvalidVolumeRevision | InvalidStreamVolume | InvalidSensitivity) => {
            "El motor rechazó la configuración de audio guardada."
        }
        (Capabilities | ConnectVoice, DaveUnavailable) => "El motor no admite el cifrado DAVE requerido para la llamada.",
        (ConnectVoice | Disconnect, NativeReleaseUnknown | CloseBarrierBusy) => {
            "El motor todavía no ha confirmado el cierre de la conexión de voz anterior."
        }
        (_, AccessDenied) => "El sistema denegó el acceso al motor multimedia.",
        (_, QueueLimit) => "El motor multimedia está ocupado. Vuelve a intentarlo.",
        (ConfigureAudio, NativeTimeout) => "El motor tardó demasiado en confirmar la configuración de audio.",
        (AudioControl, _) => "No se pudo confirmar el estado del micrófono y del sonido. Se cerró el audio por seguridad.",
        (Capabilities, _) => "No se pudo comprobar si el motor local admite llamadas.",
        (ConfigureAudio, _) => "El motor local no pudo preparar el audio de la llamada.",
        (ConnectVoice, _) => "El motor local no pudo iniciar la conexión de voz.",
        (Disconnect, _) => "El motor local no confirmó la desconexión de voz.",
        (SetVideoVisible, _) => "El motor local no pudo preparar la vista de vídeo.",
    }
}
async fn serve_scoped<R,W>(mut reader:BufReader<R>,mut writer:W,mut requests:mpsc::Receiver<Request>,events:events::Sender,frames:Option<SharedVideoFrames>,video_namespace:u64,diagnostic_scope:u64,mut video_failure:Option<oneshot::Receiver<String>>)->ControlExit
where R:AsyncRead+Unpin,W:AsyncWrite+Unpin {
    serve_scoped_deadline(reader,writer,requests,events,frames,video_namespace,diagnostic_scope,video_failure,CONTROL_TIMEOUT).await
}
async fn serve_scoped_deadline<R,W>(mut reader:BufReader<R>,mut writer:W,mut requests:mpsc::Receiver<Request>,events:events::Sender,frames:Option<SharedVideoFrames>,video_namespace:u64,diagnostic_scope:u64,mut video_failure:Option<oneshot::Receiver<String>>,control_timeout:Duration)->ControlExit
where R:AsyncRead+Unpin,W:AsyncWrite+Unpin {
    let mut sequence = 0u64;
    let mut pending = Vec::with_capacity(2048);
    let mut reason='serve:loop {
        tokio::select! {
         message=read_video_failure(&mut video_failure)=>break ControlExit::new("VIDEO_PIPE_FAILED",message,false),
         request=requests.recv()=>{let Some(request)=request else{break ControlExit::new("HOST_COMMANDS_CLOSED","El canal de órdenes se cerró.",true)};
          if request.revoked() {let _=request.done.send(Err(MEDIA_COMMAND_CANCELLED.into()));continue;}
          sequence+=1;let id=sequence.to_string();let mut bytes=json!({"id":id,"command":request.kind,"params":request.args}).to_string().into_bytes();if bytes.len()>MAX_REQUEST{let _=request.done.send(Err("Solicitud multimedia demasiado grande.".into()));continue}
          // Authorize immediately before writing the enable command. The first
          // raw frame may precede its JSON response on the independent lane.
          if let Err(error)=prepare_video_request(&request.kind,&request.args,frames.as_ref(),video_namespace){let _=request.done.send(Err(error));continue}
          // The frame writer and the JSON reply run on separate threads.
          // Once shutdown starts, only the bounded control exchange and the
          // process owner can confirm or fail it. All other requests still
          // treat a lost video lane as fatal to this receiver.
          let shutdown = request.kind == "shutdown";
          if shutdown { video_failure = None; }
          // One deadline covers writing and reading. A partial write is an
          // unknown result: retire this pipe and retain the request until the
          // process owner confirms exit; never reuse its framing for a retry.
          let deadline=tokio::time::Instant::now()+control_timeout;
          bytes.push(b'\n');let written=tokio::select! {
            written=tokio::time::timeout_at(deadline,writer.write_all(&bytes))=>written,
            message=read_video_failure(&mut video_failure)=>break 'serve ControlExit::new("VIDEO_PIPE_FAILED",message,false).with_pending(request.done),
          };
          match written {
            Err(_)=>break ControlExit::new("HOST_CONTROL_TIMEOUT","La escritura multimedia no terminó a tiempo; su resultado es desconocido.",false).with_pending(request.done),
            Ok(Err(_))=>break ControlExit::new("HOST_CONTROL_WRITE_FAILED","No se pudo entregar la orden al receptor.",false).with_pending(request.done),
            Ok(Ok(()))=>{}
          }
          // Outer errors mean damaged transport. Inner errors are valid helper replies.
          let response=tokio::select! {
            response=tokio::time::timeout_at(deadline,async{loop{let value=read_frame_buffered(&mut reader,&mut pending).await?.ok_or("El host multimedia se cerró.".to_owned())?;if value["id"].as_str()==Some(&id){return Ok::<_,String>(if value["ok"]==true{Ok(value["result"].clone())}else if value["ok"]==false{Err(command_failure(&request.kind, &value["error"]))}else{return Err("Respuesta multimedia no válida.".into())})}if value["event"].is_string(){emit_scoped_event(value,&events,frames.as_ref(),video_namespace,diagnostic_scope);}}})=>response,
            message=read_video_failure(&mut video_failure)=>break 'serve ControlExit::new("VIDEO_PIPE_FAILED",message,false).with_pending(request.done),
          };
          let(terminal,result)=match response {
            Ok(Ok(result))=>(None,result),
            Ok(Err(error))=>(Some(ControlExit::new("HOST_CONTROL_READ_FAILED",error.clone(),false)),Err(error)),
            Err(_)=>(Some(ControlExit::new("HOST_CONTROL_TIMEOUT","El receptor no confirmó una orden a tiempo.",false)),Err("El host multimedia agotó el tiempo de espera.".into())),
          };
          if let Some(reason)=terminal {break reason.with_pending(request.done)}
          let _=request.done.send(result);
          if shutdown {break ControlExit::new("HOST_SHUTDOWN","El receptor confirmó su cierre.",true)}
         },
         frame=read_frame_buffered(&mut reader,&mut pending)=>match frame {
            Ok(Some(value))if value["event"].is_string()=>{emit_scoped_event(value,&events,frames.as_ref(),video_namespace,diagnostic_scope);},
            Ok(Some(_))=>{},
            Ok(None)=>break ControlExit::new("HOST_CONTROL_CLOSED","El receptor cerró el canal de control sin solicitarlo.",false),
            Err(error)=>break ControlExit::new("HOST_CONTROL_READ_FAILED",error,false),
         },
        }
    };
    requests.close();
    while let Ok(request)=requests.try_recv() {reason.pending.push(request.done);}
    let _ = tokio::time::timeout(Duration::from_secs(1),writer.shutdown()).await;
    reason
}
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut std::ffi::c_void,
    inherit: i32,
}
#[repr(C)]
struct TokenUser {
    sid: *mut std::ffi::c_void,
    attributes: u32,
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        s: *const u16,
        version: u32,
        descriptor: *mut *mut std::ffi::c_void,
        size: *mut u32,
    ) -> i32;
    fn OpenProcessToken(
        process: *mut std::ffi::c_void,
        access: u32,
        token: *mut *mut std::ffi::c_void,
    ) -> i32;
    fn GetTokenInformation(
        token: *mut std::ffi::c_void,
        class: u32,
        information: *mut std::ffi::c_void,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: *mut std::ffi::c_void, string: *mut *mut u16) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(p: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> *mut std::ffi::c_void;
    fn GetNamedPipeClientProcessId(pipe: *mut std::ffi::c_void, id: *mut u32) -> i32;
    fn CreateJobObjectW(
        attributes: *mut std::ffi::c_void,
        name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn SetInformationJobObject(
        job: *mut std::ffi::c_void,
        class: u32,
        information: *const std::ffi::c_void,
        size: u32,
    ) -> i32;
    fn AssignProcessToJobObject(job: *mut std::ffi::c_void, process: *mut std::ffi::c_void) -> i32;
}
fn current_user_sid() -> Result<String, String> {
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 8, &mut token) == 0 {
            return Err("No se pudo identificar al usuario del canal multimedia.".into());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut needed = 0;
        GetTokenInformation(
            token.as_raw_handle(),
            1,
            std::ptr::null_mut(),
            0,
            &mut needed,
        );
        if needed < std::mem::size_of::<TokenUser>() as u32 || needed > 65536 {
            return Err("Identidad local no válida.".into());
        }
        let mut buffer = vec![0u8; needed as usize];
        if GetTokenInformation(
            token.as_raw_handle(),
            1,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        ) == 0
        {
            return Err("No se pudo proteger el canal multimedia.".into());
        }
        let user = std::ptr::read_unaligned(buffer.as_ptr().cast::<TokenUser>());
        let mut sid = std::ptr::null_mut();
        if ConvertSidToStringSidW(user.sid, &mut sid) == 0 {
            return Err("Identidad local no válida.".into());
        }
        let mut len = 0;
        while len < 256 && *sid.add(len) != 0 {
            len += 1
        }
        let value = String::from_utf16(std::slice::from_raw_parts(sid, len));
        LocalFree(sid.cast());
        value.map_err(|_| "Identidad local no válida.".into())
    }
}
fn private_pipe(name: &str) -> Result<tokio::net::windows::named_pipe::NamedPipeServer, String> {
    let sid = current_user_sid()?;
    let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let mut descriptor = std::ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err("No se pudo proteger el canal multimedia.".into());
    }
    let mut security = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor,
        inherit: 0,
    };
    let server = unsafe {
        ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                name,
                (&mut security as *mut SecurityAttributes).cast(),
            )
    };
    unsafe {
        LocalFree(descriptor);
    }
    server.map_err(|_| "No se pudo crear el canal multimedia privado.".into())
}
#[repr(C)]
#[derive(Default)]
struct BasicLimit {
    process_time: i64,
    job_time: i64,
    flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_processes: u32,
    affinity: usize,
    priority: u32,
    scheduling: u32,
}
#[repr(C)]
#[derive(Default)]
struct ExtendedLimit {
    basic: BasicLimit,
    io: [u64; 6],
    process_memory: usize,
    job_memory: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}
struct ProcessJob {
    _handle: crate::performance_process::MediaJob,
}
impl ProcessJob {
    fn attach(pid: u32) -> Result<Self, String> {
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
            if handle.is_null() {
                return Err("No se pudo proteger el proceso multimedia.".into());
            }
            let job = OwnedHandle::from_raw_handle(handle);
            let mut limit = ExtendedLimit::default();
            limit.basic.flags = 0x2000;
            if SetInformationJobObject(
                job.as_raw_handle(),
                9,
                (&limit as *const ExtendedLimit).cast(),
                std::mem::size_of::<ExtendedLimit>() as u32,
            ) == 0
            {
                return Err("No se pudo proteger el proceso multimedia.".into());
            }
            let process = OpenProcess(0x101, 0, pid);
            if process.is_null() {
                return Err("El proceso multimedia no está disponible.".into());
            }
            let process = OwnedHandle::from_raw_handle(process);
            if AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) == 0 {
                return Err("No se pudo asociar el proceso multimedia a su sesión.".into());
            }
            Ok(Self {
                _handle: crate::performance_process::MediaJob::register(job),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn full_local_admission_does_not_wait_or_register_video_and_mandatory_stop_closes_owner(){
        use super::*;
        let (mut bridge,_)=MediaBridge::fake(|_,_|Ok(json!({})));
        let (tx,mut pending)=mpsc::channel(1);let (done,_)=oneshot::channel();
        assert!(tx.try_send(Request{kind:"first".into(),args:json!({}),done,cancel:None}).is_ok());bridge.commands=Arc::new(tx);
        let rejected=tokio::time::timeout(Duration::from_millis(100),bridge.command("setVideoStreamVisible",json!({"id":1,"visible":true}))).await.expect("Local admission cannot wait behind IPC").unwrap_err();
        assert!(rejected.starts_with("MEDIA_CAPACITY_DEFERRED:"));
        assert!(!bridge.video_frames.lock().unwrap().active_ids().contains(&1));
        assert!(!bridge.close.is_cancelled());
        let stopped=bridge.command("stopShare",json!({})).await.unwrap_err();
        assert!(stopped.starts_with("HOST_CONTROL_CAPACITY:"));assert!(bridge.close.is_cancelled());
        assert!(bridge.overloaded.load(std::sync::atomic::Ordering::Acquire));
        assert_eq!(pending.try_recv().unwrap().kind,"first");assert!(pending.try_recv().is_err());
    }
    #[tokio::test]
    async fn closing_video_lane_before_control_reply_is_expected_only_during_shutdown() {
        for command in ["watchStream", "shutdown"] {
            let (pipe, peer) = tokio::io::duplex(1024);
            let (reader, writer) = tokio::io::split(pipe);
            let (peer_reader, mut peer_writer) = tokio::io::split(peer);
            let (requests, rx) = mpsc::channel(1);
            let (events, _events) = events::channel();
            let (done, reply) = oneshot::channel();
            let (failure, video) = oneshot::channel();
            requests.send(Request { kind: command.into(), args: json!({}), done, cancel: None }).await.unwrap();
            let task = tokio::spawn(serve_scoped_deadline(
                BufReader::new(reader), writer, rx, events, None, 1 << 32, 0, Some(video), Duration::from_secs(2),
            ));
            let request = read_frame(&mut BufReader::new(peer_reader)).await.unwrap().unwrap();
            assert_eq!(request["command"], command);
            let _ = failure.send("frame writer closed".into());
            if command == "shutdown" {
                // The frame thread can exit while the control reply is queued.
                tokio::task::yield_now().await;
                let ack = json!({"id":request["id"],"ok":true,"result":{"state":"closed"}});
                let _ = peer_writer.write_all(format!("{ack}\n").as_bytes()).await;
            }
            let exit = task.await.unwrap();
            if command == "shutdown" {
                assert!(exit.intentional, "{}", exit.code);
                assert_eq!(reply.await.unwrap().unwrap()["state"], "closed");
            } else {
                assert_eq!(exit.code, "VIDEO_PIPE_FAILED");
                assert!(!exit.intentional);
                assert_eq!(exit.pending.len(), 1);
            }
        }
    }
    #[tokio::test]
    async fn a_partial_stalled_write_expires_without_releasing_its_unknown_completion() {
        use super::*;
        let (pipe,_blocked_peer)=tokio::io::duplex(8);
        let (reader,writer)=tokio::io::split(pipe);
        let (requests,rx)=mpsc::channel(1);
        let (events,_)=events::channel();
        let (done,mut reply)=oneshot::channel();
        requests.send(Request{kind:"stats".into(),args:json!({}),done,cancel:None}).await.unwrap();
        let mut exit=serve_scoped_deadline(BufReader::new(reader),writer,rx,events,None,0,0,None,Duration::from_millis(20)).await;
        assert_eq!(exit.code,"HOST_CONTROL_TIMEOUT");
        assert_eq!(exit.pending.len(),1);
        assert!(matches!(reply.try_recv(),Err(oneshot::error::TryRecvError::Empty)));
        // Production releases these only after observing process exit.
        exit.pending.pop().unwrap().send(Err("process exit confirmed".into())).unwrap();
        assert!(reply.await.unwrap().is_err());
    }
    use super::*;
    #[tokio::test]
    async fn source_picker_stop_waits_for_a_slot_and_actual_confirmation() {
        let (mut bridge, _) = MediaBridge::fake(|_, _| Ok(json!({})));
        let (commands, mut pending) = mpsc::channel(1);
        let (done, _) = oneshot::channel();
        commands.try_send(Request { kind: "first".into(), args: json!({}), done, cancel: None }).unwrap();
        bridge.commands = Arc::new(commands);
        let owner = bridge.clone();
        let stop = tokio::spawn(async move { owner.command("stopMediaPreview", json!({"token":9})).await });
        tokio::task::yield_now().await;
        assert!(!stop.is_finished());
        assert_eq!(pending.recv().await.unwrap().kind, "first");
        let request = tokio::time::timeout(Duration::from_secs(1), pending.recv()).await.unwrap().unwrap();
        assert_eq!(request.kind, "stopMediaPreview");
        assert_eq!(request.args["token"], 9);
        assert!(!stop.is_finished() && !bridge.close.is_cancelled());
        request.done.send(Ok(json!({"state":"stopped"}))).unwrap();
        assert_eq!(stop.await.unwrap().unwrap()["state"], "stopped");
    }

    #[tokio::test]
    async fn source_picker_revocation_discards_a_queued_request_before_writing() {
        let (pipe, mut peer) = tokio::io::duplex(4096);
        let (reader, writer) = tokio::io::split(pipe);
        let (commands, pending) = mpsc::channel(1);
        let (events, _) = events::channel();
        let cancel = tokio_util::sync::CancellationToken::new();
        let (done, completion) = oneshot::channel();
        commands.send(Request { kind: "startCameraPreview".into(), args: json!({}), done, cancel: Some(cancel.clone()) }).await.unwrap();
        cancel.cancel();
        drop(commands);
        let result = serve_scoped(BufReader::new(reader), writer, pending, events, None, 0, 0, None).await;
        assert_eq!(result.code, "HOST_COMMANDS_CLOSED");
        assert!(completion.await.unwrap().is_err());
        let mut emitted = Vec::new();
        peer.read_to_end(&mut emitted).await.unwrap();
        assert!(emitted.is_empty());
    }

    #[test]
    fn source_picker_bridge_keeps_only_the_inventory_denial_class() {
        let error = json!({"code":"E_ACCESSDENIED","message":"synthetic private name"});
        assert!(command_failure("listCameras", &error).starts_with("ACCESS_DENIED:"));
        assert!(command_failure("listSources", &error).starts_with("ACCESS_DENIED:"));
        assert!(!command_failure("listSources", &error).contains("synthetic private name"));
        assert!(!command_failure("startCamera", &error).contains("ACCESS_DENIED"));
    }

    #[test]
    fn voice_ipc_rejections_keep_the_operation_and_a_fixed_cause() {
        let cases = [
            ("capabilities", "MEDIA_FAILED", "No se pudo comprobar si el motor local admite llamadas."),
            ("configureAudio", "NATIVE_CALL_FAILED", "El motor local no pudo preparar el audio de la llamada."),
            ("configureAudio", "INVALID_SENSITIVITY", "El motor rechazó la configuración de audio guardada."),
            ("connectVoice", "INVALID_ENDPOINT", "La dirección del servidor de voz recibida de Discord no es válida."),
            ("connectVoice", "DAVE_UNAVAILABLE", "El motor no admite el cifrado DAVE requerido para la llamada."),
            ("disconnect", "NATIVE_RELEASE_UNKNOWN", "El motor todavía no ha confirmado el cierre de la conexión de voz anterior."),
        ];
        for (command, code, expected) in cases {
            let reply = json!({"code":code,"message":"synthetic private device or token"});
            assert_eq!(command_failure(command, &reply), expected);
        }
    }

    #[test]
    fn voice_ipc_diagnostics_serialize_only_the_known_command_and_cause() {
        let arbitrary = "SYNTHETIC-PRIVATE-123";
        let reply = json!({"code":arbitrary,"message":arbitrary,"phase":arbitrary});
        assert_eq!(
            command_failure("connectVoice", &reply),
            "El motor local no pudo iniciar la conexión de voz."
        );
        assert!(classify_media_rejection(arbitrary, "INVALID_ENDPOINT").is_none());
        assert_eq!(
            serde_json::to_value(classify_media_rejection("connectVoice", arbitrary).unwrap()).unwrap(),
            json!({"command":"connectVoice","cause":"UNKNOWN"})
        );
        assert_eq!(
            serde_json::to_value(classify_media_rejection("connectVoice", "INVALID_ENDPOINT").unwrap()).unwrap(),
            json!({"command":"connectVoice","cause":"INVALID_ENDPOINT"})
        );
    }

    #[tokio::test]
    async fn a_confirmed_native_exit_releases_the_capture_lease_for_the_next_host() {
        let gate=Arc::new(tokio::sync::Semaphore::new(1));
        let permit=gate.clone().acquire_owned().await.unwrap();
        let mut lease=ExitLease {permit:Some(permit),gate:gate.clone(),confirmed:false};
        assert_eq!(gate.available_permits(),0);
        lease.confirmed=true;drop(lease);
        assert!(!gate.is_closed());
        assert!(gate.clone().try_acquire_owned().is_ok());
    }
    #[tokio::test]
    async fn an_unconfirmed_or_aborted_native_cleanup_cannot_reopen_the_capture_gate() {
        for abort_cleanup in [false,true] {
            let gate=Arc::new(tokio::sync::Semaphore::new(1));
            let permit=gate.clone().acquire_owned().await.unwrap();
            let lease=ExitLease {permit:Some(permit),gate:gate.clone(),confirmed:false};
            if abort_cleanup {
                let cleanup=tokio::spawn(async move {
                    let _lease=lease;
                    std::future::pending::<()>().await;
                });
                cleanup.abort();let _=cleanup.await;
            } else {drop(lease);}
            assert!(gate.is_closed());
            assert!(gate.clone().try_acquire_owned().is_err());
        }
    }
    #[tokio::test]
    async fn requested_shutdown_does_not_confirm_exit_until_the_process_owner_reports_it() {
        let (mut bridge,_)=MediaBridge::fake(|_,_|Ok(json!({})));
        let (done,closed)=watch::channel(None);
        bridge.process_closed=closed;
        let clone=bridge.clone();
        bridge.close();
        assert!(bridge.close.is_cancelled());
        assert!(tokio::time::timeout(Duration::from_millis(10),clone.await_closed()).await.is_err(),
            "the cancellation request cannot release the local capture barrier");
        done.send_replace(Some(Ok(())));
        assert_eq!(bridge.await_closed().await,Ok(()));
        assert_eq!(clone.await_closed().await,Ok(()));
    }
    #[tokio::test]
    async fn unconfirmed_exit_and_disappearing_owner_remain_errors_for_every_waiter() {
        let (mut bridge,_)=MediaBridge::fake(|_,_|Ok(json!({})));
        let (done,closed)=watch::channel(None);
        bridge.process_closed=closed;
        done.send_replace(Some(Err("Synthetic unconfirmed exit".into())));
        assert_eq!(bridge.close_and_wait().await,Err("Synthetic unconfirmed exit".into()));
        assert_eq!(bridge.clone().await_closed().await,Err("Synthetic unconfirmed exit".into()));
        let (done,closed)=watch::channel(None);bridge.process_closed=closed;drop(done);
        assert!(bridge.await_closed().await.is_err(),"losing the exit observer is not a confirmed stop");
    }
    #[tokio::test]
    async fn a_fake_without_a_native_process_has_a_deterministic_shutdown_receipt() {
        let (bridge,_)=MediaBridge::fake(|_,_|Ok(json!({})));
        assert_eq!(bridge.close_and_wait().await,Ok(()));
        assert_eq!(bridge.clone().close_and_wait().await,Ok(()));
        assert!(bridge.command("stats",json!({})).await.is_err());
    }
    #[tokio::test]
    async fn receiver_shutdown_and_wrong_scope_metadata_never_remove_main_call_frames() {
        let (main,_)=MediaBridge::fake(|_,_|Ok(json!({})));
        let frames=main.video_frames();let (receiver,_)=MediaBridge::fake_receiver(|_,_|Ok(json!({})),frames.clone());
        let receive_id=receiver.fake_video_id();
        {let mut frames=frames.lock().unwrap();assert!(frames.activate(1));assert!(frames.activate(receive_id));}
        let (events,mut values)=events::channel();
        emit_scoped_event(json!({"event":"videoStream","id":1,"state":"removed","active":false}),&events,Some(&frames),receiver.video_namespace,receiver.diagnostic_scope);
        assert!(values.try_recv().is_err());assert!(frames.lock().unwrap().active_ids().contains(&1));
        receiver.close();assert_eq!(frames.lock().unwrap().active_ids(),vec![1]);
        assert!(!main.close.is_cancelled());assert!(receiver.close.is_cancelled());
        main.command("stats",json!({})).await.unwrap();
        let (reopened,_)=MediaBridge::fake_receiver(|_,_|Ok(json!({})),frames.clone());
        assert_ne!(receive_id,reopened.fake_video_id());assert!(frames.lock().unwrap().activate(reopened.fake_video_id()));
        receiver.close();assert!(frames.lock().unwrap().active_ids().contains(&reopened.fake_video_id()));
    }
    #[tokio::test]
    async fn binary_video_lane_checks_pid_allowlist_latest_frame_and_detach() {
        use tokio::net::windows::named_pipe::ClientOptions;
        let name = format!(
            r"\\.\pipe\NotDiscord.Media.{}.Frames",
            uuid::Uuid::new_v4().simple()
        );
        let server = private_pipe(&name).unwrap();
        let mut client = ClientOptions::new().open(&name).unwrap();
        let frames: SharedVideoFrames = Default::default();
        frames.lock().unwrap().activate(7);
        let target = frames.clone();
        let task = tokio::spawn(read_video_lane(
            server,
            std::process::id(),
            target,
            eframe::egui::Context::default(),
        ));
        for (id, sequence, color) in [(8, 1, 9), (7, 1, 1), (7, 2, 2)] {
            let frame = VideoFrame {
                subscription_id: id,
                sequence,
                width: 2,
                height: 1,
                rgba: vec![color; 8],
            };
            client
                .write_all(&frame.header().unwrap().encode_header())
                .await
                .unwrap();
            client.write_all(&frame.rgba).await.unwrap();
        }
        let delivered = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if let Some(frame) = frames
                    .lock()
                    .unwrap()
                    .drain()
                    .into_iter()
                    .find(|frame| frame.sequence == 2)
                {
                    break frame;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(delivered.subscription_id, 7);
        assert_eq!(delivered.rgba, [2; 8]);
        let (events, _) = events::channel();
        emit_event(
            json!({"event":"videoStream","id":7,"active":false,"state":"removed"}),
            &events,
            Some(&frames),
        );
        let frame = VideoFrame {
            subscription_id: 7,
            sequence: 3,
            width: 2,
            height: 1,
            rgba: vec![3; 8],
        };
        client
            .write_all(&frame.header().unwrap().encode_header())
            .await
            .unwrap();
        client.write_all(&frame.rgba).await.unwrap();
        drop(client);
        assert!(task.await.unwrap().is_err());
        assert_eq!(frames.lock().unwrap().buffered_bytes(), 0);
        assert!(frames.lock().unwrap().active_ids().is_empty());
    }
    #[test]
    fn ready_requires_protocol_and_no_init() {
        assert!(
            validate_ready(&json!({"event":"ready","protocol":1,"nativeInitialized":false}))
                .is_ok()
        );
        assert!(
            validate_ready(&json!({"event":"ready","protocol":1,"nativeInitialized":true}))
                .is_err()
        );
        assert!(
            validate_ready(&json!({"event":"ready","protocol":2,"nativeInitialized":false}))
                .is_err()
        );
    }
    #[tokio::test]
    async fn bounds_are_checked_before_line_allocation() {
        let (data, mut tx) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let bytes = vec![b'x'; MAX_RESPONSE + 1];
            let _ = tx.write_all(&bytes).await;
        });
        assert!(
            read_frame(&mut BufReader::new(data))
                .await
                .unwrap_err()
                .contains("grande")
        );
    }
    #[tokio::test]
    async fn incomplete_or_invalid_utf8_frame_rejected() {
        for bytes in [b"{\"id\":1}".to_vec(), vec![255, b'\n']] {
            let mut input = BufReader::new(&bytes[..]);
            assert!(read_frame(&mut input).await.is_err());
        }
    }
    #[tokio::test]
    async fn operation_rejection_preserves_next_command_and_events() {
        let (client, server) = tokio::io::duplex(4096);
        let (read, write) = tokio::io::split(client);
        let (tx, rx) = mpsc::channel(16);
        let (events, mut notices) = events::channel();
        let work = tokio::spawn(serve(BufReader::new(read), write, rx, events));
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server);
            let mut read = BufReader::new(read);
            for fail in [true, false] {
                let request = read_frame(&mut read).await.unwrap().unwrap();
                let frame = if fail {
                    json!({"id":request["id"],"ok":false,"error":{"code":"CAMERA_NOT_LISTED"}})
                } else {
                    json!({"id":request["id"],"ok":true,"result":{"muted":true}})
                };
                write
                    .write_all(b"{\"event\":\"speaking\",\"active\":false}\n")
                    .await
                    .unwrap();
                write
                    .write_all(format!("{frame}\n").as_bytes())
                    .await
                    .unwrap();
            }
        });
        let bridge = MediaBridge {
            commands: Arc::new(tx),
            close: tokio_util::sync::CancellationToken::new(),
            process_closed: watch::channel(Some(Ok(()))).1,
            video_frames: Default::default(),
            video_namespace:0,
            diagnostic_scope:next_diagnostic_scope(),
                overloaded:Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        assert!(bridge.command("startCamera", json!({})).await.is_err());
        assert_eq!(
            bridge.command("mute", json!({"value":true})).await.unwrap()["muted"],
            true
        );
        assert_eq!(notices.recv().await.unwrap()["event"], "speaking");
        drop(bridge);
        work.await.unwrap();
    }
    #[tokio::test]
    async fn malformed_reply_closes_transport_and_pending_commands() {
        let (client, server) = tokio::io::duplex(4096);
        let (read, write) = tokio::io::split(client);
        let (tx, rx) = mpsc::channel(16);
        let (events, _) = events::channel();
        let task = tokio::spawn(serve(BufReader::new(read), write, rx, events));
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server);
            let mut read = BufReader::new(read);
            let _ = read_frame(&mut read).await;
            write.write_all(b"bad-json\n").await.unwrap();
        });
        let bridge = MediaBridge {
            commands: Arc::new(tx),
            close: tokio_util::sync::CancellationToken::new(),
            process_closed: watch::channel(Some(Ok(()))).1,
            video_frames: Default::default(),
            video_namespace:0,
            diagnostic_scope:next_diagnostic_scope(),
                overloaded:Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        assert!(bridge.command("stats", json!({})).await.is_err());
        task.await.unwrap();
        assert!(bridge.command("stats", json!({})).await.is_err());
    }
    #[tokio::test]
    async fn private_pipe_accepts_current_process_and_excludes_remote() {
        use tokio::net::windows::named_pipe::ClientOptions;
        let name = format!(
            r"\\.\pipe\NotDiscord.Media.{}",
            uuid::Uuid::new_v4().simple()
        );
        let server = private_pipe(&name).unwrap();
        let client = ClientOptions::new().open(&name).unwrap();
        server.connect().await.unwrap();
        let mut id = 0;
        assert_ne!(
            unsafe { GetNamedPipeClientProcessId(server.as_raw_handle(), &mut id) },
            0
        );
        assert_eq!(id, std::process::id());
        drop(client);
    }
    #[test]
    fn relative_distribution_paths_resolve_under_root() {
        let root = std::path::PathBuf::from(r"C:\NotDiscord");
        assert_eq!(
            resolve(&root, "media-runtime/NotDiscord.Media.exe"),
            root.join("media-runtime/NotDiscord.Media.exe")
        );
        assert_eq!(
            resolve(&root, r"D:\Runtime\Media.exe"),
            std::path::PathBuf::from(r"D:\Runtime\Media.exe")
        );
    }
    #[tokio::test]
    async fn fragmented_event_survives_cancelled_read_when_command_arrives() {
        let (client, server) = tokio::io::duplex(4096);
        let (read, write) = tokio::io::split(client);
        let (tx, rx) = mpsc::channel(16);
        let (events, mut notices) = events::channel();
        let task = tokio::spawn(serve(BufReader::new(read), write, rx, events));
        let (ready, fragment) = oneshot::channel();
        tokio::spawn(async move {
            let (read, mut write) = tokio::io::split(server);
            write.write_all(b"{\"event\":\"speak").await.unwrap();
            let _ = ready.send(());
            let mut read = BufReader::new(read);
            let request = read_frame(&mut read).await.unwrap().unwrap();
            write.write_all(b"ing\",\"active\":false}\n").await.unwrap();
            write
                .write_all(
                    format!(
                        "{}\n",
                        json!({"id":request["id"],"ok":true,"result":{"ok":true}})
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        });
        fragment.await.unwrap();
        tokio::task::yield_now().await;
        let bridge = MediaBridge {
            commands: Arc::new(tx),
            close: tokio_util::sync::CancellationToken::new(),
            process_closed: watch::channel(Some(Ok(()))).1,
            video_frames: Default::default(),
            video_namespace:0,
            diagnostic_scope:next_diagnostic_scope(),
                overloaded:Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        assert_eq!(
            bridge.command("stats", json!({})).await.unwrap()["ok"],
            true
        );
        assert_eq!(notices.recv().await.unwrap()["event"], "speaking");
        drop(bridge);
        task.await.unwrap();
    }
    #[tokio::test]
    #[ignore = "requires prepared third-party Electron runtime; no devices or network"]
    async fn packaged_rust_host_idle_gate() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .unwrap();
        let temporary = std::env::temp_dir().canonicalize().unwrap();
        let data = temporary.join(format!(
            "notdiscord-host-rust-gate-{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir(&data).unwrap();
        let (events, mut rx) = events::channel();
        let bridge = MediaBridge::start(&root, &data, events, eframe::egui::Context::default())
            .await
            .unwrap();
        let capabilities = bridge.command("capabilities", json!({})).await.unwrap();
        assert!(capabilities["voice"] == true && capabilities["dave"].as_u64().unwrap_or(0) >= 1);
        let stats = bridge.command("stats", json!({})).await.unwrap();
        assert!(stats["voice"].is_null() && stats["share"].is_null());
        assert_eq!(
            bridge.command("shutdown", json!({})).await.unwrap()["state"],
            "closed"
        );
        while let Ok(value) = rx.try_recv() {
            assert_ne!(value["event"], "mediaStage");
        }
        drop(bridge);
        tokio::time::sleep(Duration::from_millis(150)).await;
        let resolved = data.canonicalize().unwrap();
        if resolved.parent() == Some(temporary.as_path())
            && resolved.file_name().is_some_and(|n| {
                n.to_string_lossy()
                    .starts_with("notdiscord-host-rust-gate-")
            })
        {
            let _ = std::fs::remove_dir_all(&resolved);
        }
    }
}
