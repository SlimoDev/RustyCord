//! On-demand STA player for a single downloaded attachment. No link, message,
//! HTML or filename from Discord is ever used as a document or application URL.
use std::{
    cell::{Cell, RefCell},
    fs,
    io::Write,
    os::windows::fs::MetadataExt,
    path::{Component, Path, PathBuf, Prefix},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use webview2_com::{
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler,
    Microsoft::Web::WebView2::Win32::*, NavigationCompletedEventHandler,
    NavigationStartingEventHandler, NewWindowRequestedEventHandler, ProcessFailedEventHandler,
    take_pwstr,
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w},
};

const START_ERROR: &str =
    "No se pudo abrir el reproductor. Comprueba WebView2 o descarga el archivo.";
const FILE_ERROR: &str = "No se pudo preparar el archivo multimedia. Puedes descargarlo para abrirlo con otra aplicación.";
const FAILED: &str = "El reproductor no pudo abrir el contenido. Prueba a descargar el archivo.";

fn document(filename: &str, video: bool) -> Option<String> {
    let tag = match (video, filename) {
        (true, "media.mp4" | "media.webm" | "media.mov" | "media.m4v" | "media.ogv") => "video",
        (
            false,
            "media.mp3" | "media.ogg" | "media.opus" | "media.wav" | "media.flac" | "media.m4a"
            | "media.aac" | "media.weba" | "media.webm",
        ) => "audio",
        _ => return None,
    };
    Some(format!(
        r#"<!doctype html><html lang="es"><head><meta charset="utf-8">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; media-src file:; base-uri 'none'; form-action 'none'">
<title>NotDiscord</title>
<style>
html,body{{margin:0;height:100%;background:#101116;color:#c7c8d1;color-scheme:dark}}
body{{display:grid;grid-template-rows:minmax(0,1fr) auto;place-items:center;font:13px 'Segoe UI',sans-serif}}
video{{width:100%;height:100%;background:#000}}audio{{width:calc(100% - 32px)}}
footer{{padding:10px 16px;text-align:center}}
</style></head><body>
<{tag} src="{filename}" controls autoplay playsinline controlslist="nodownload noremoteplayback" disablepictureinpicture></{tag}>
<footer>Si el códec no es compatible, descarga el archivo y ábrelo con otro reproductor.</footer>
</body></html>"#
    ))
}

// Only the file created here is ours. The worker owns media.ext and the folder.
struct Page(PathBuf);
impl Drop for Page {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
impl Page {
    fn create(path: &Path, video: bool) -> Result<Self, &'static str> {
        let html = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| document(name, video))
            .ok_or(FILE_ERROR)?;
        let parent = path.parent().ok_or(FILE_ERROR)?;
        let disk = matches!(path.components().next(), Some(Component::Prefix(component))
            if matches!(component.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)));
        if !path.is_absolute()
            || !disk
            || !fs::symlink_metadata(parent)
                .is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
            || !fs::symlink_metadata(path)
                .is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
        {
            return Err(FILE_ERROR);
        }
        let page = parent.join("player.html");
        let mut file = fs::File::create_new(&page).map_err(|_| FILE_ERROR)?;
        let page = Self(page);
        let written = file.write_all(html.as_bytes());
        drop(file);
        written.map_err(|_| FILE_ERROR)?;
        Ok(page)
    }
}

struct Profile(PathBuf);
impl Profile {
    fn create() -> Result<Self, &'static str> {
        let path = std::env::temp_dir().join(format!("NotDiscord-Player-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&path).map_err(|_| START_ERROR)?;
        Ok(Self(path))
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        // Chromium may still hold profile files briefly after Close.
        for delay in [0, 50, 100, 200, 400, 800] {
            std::thread::sleep(Duration::from_millis(delay));
            if !fs::symlink_metadata(&self.0)
                .is_ok_and(|m| m.is_dir() && m.file_attributes() & 0x400 == 0)
                || fs::remove_dir_all(&self.0).is_ok()
            {
                break;
            }
        }
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct PlayerWindow(HWND);
impl Drop for PlayerWindow {
    fn drop(&mut self) {
        let controller = CONTROLLER.with(|slot| slot.take());
        unsafe {
            if let Some(controller) = controller {
                let _ = controller.Close();
            }
            if IsWindow(Some(self.0)).as_bool() {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}
thread_local! {static CONTROLLER:RefCell<Option<ICoreWebView2Controller>>=const{RefCell::new(None)};}
fn resize(hwnd: HWND, controller: &ICoreWebView2Controller) -> windows::core::Result<()> {
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect)?;
        controller.SetBounds(rect)
    }
}
unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_SIZE => {
            if let Some(controller) = CONTROLLER.with(|slot| slot.borrow().clone()) {
                let _ = resize(hwnd, &controller);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
fn create_window(video: bool) -> windows::core::Result<PlayerWindow> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(window_proc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("NotDiscordAttachmentPlayer"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let (name, width, height) = if video {
            (w!("NotDiscord · Vídeo"), 900, 600)
        } else {
            (w!("NotDiscord · Audio"), 570, 200)
        };
        Ok(PlayerWindow(CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            name,
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?))
    }
}

fn pump(cancel: &AtomicBool) -> bool {
    if cancel.load(Ordering::Acquire) {
        return false;
    }
    unsafe {
        let mut msg = MSG::default();
        for _ in 0..64 {
            if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                break;
            }
            if msg.message == WM_QUIT {
                return false;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        MsgWaitForMultipleObjectsEx(None, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
    }
    !cancel.load(Ordering::Acquire)
}

fn wait<T>(rx: mpsc::Receiver<Option<T>>, cancel: &AtomicBool) -> Result<Option<T>, &'static str> {
    let deadline = Instant::now() + Duration::from_secs(20);
    while pump(cancel) {
        match rx.try_recv() {
            Ok(Some(item)) => return Ok(Some(item)),
            Err(mpsc::TryRecvError::Empty) if Instant::now() < deadline => {}
            _ => return Err(START_ERROR),
        }
    }
    Ok(None)
}

fn configure(web: &ICoreWebView2, uri: &str, failed: Rc<Cell<bool>>) -> windows::core::Result<()> {
    unsafe {
        let settings = web.Settings()?;
        settings.SetIsScriptEnabled(false)?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetAreDefaultContextMenusEnabled(false)?;
        settings.SetAreDefaultScriptDialogsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        settings.SetIsBuiltInErrorPageEnabled(false)?;
        settings
            .cast::<ICoreWebView2Settings3>()?
            .SetAreBrowserAcceleratorKeysEnabled(false)?;
        let expected = uri.to_owned();
        let mut token = 0;
        web.add_NavigationStarting(
            &NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut url = PWSTR::null();
                    args.Uri(&mut url)?;
                    args.SetCancel(take_pwstr(url) != expected)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                if let Some(args) = args {
                    args.SetCancel(true)?;
                    args.SetHandled(true)?;
                }
                Ok(())
            })),
            &mut token,
        )?;
        let load_failed = failed.clone();
        web.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let mut success = BOOL::default();
                if let Some(args) = args {
                    args.IsSuccess(&mut success)?;
                }
                if !success.as_bool() {
                    load_failed.set(true);
                }
                Ok(())
            })),
            &mut token,
        )?;
        web.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                failed.set(true);
                Ok(())
            })),
            &mut token,
        )?;
        web.Navigate(&HSTRING::from(uri))
    }
}

pub(super) fn play(path: &Path, video: bool, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Ok(());
    }
    let page = Page::create(path, video)?;
    let uri = url::Url::from_file_path(&page.0).map_err(|_| FILE_ERROR)?;
    let profile = Profile::create()?;
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .map_err(|_| START_ERROR)?;
    }
    let _apartment = Apartment;
    let window = create_window(video).map_err(|_| START_ERROR)?;
    let options = CoreWebView2EnvironmentOptions::default();
    unsafe {
        options.set_allow_single_sign_on_using_os_primary_account(false);
        options.set_are_browser_extensions_enabled(false);
        options.set_exclusive_user_data_folder_access(true);
        options.set_additional_browser_arguments(
            "--disable-background-networking --disable-sync --no-first-run --autoplay-policy=no-user-gesture-required --host-resolver-rules=\"MAP * ~NOTFOUND\"".into());
    }
    let options: ICoreWebView2EnvironmentOptions = options.into();
    let (tx, rx) = mpsc::channel();
    unsafe {
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(profile.0.as_os_str()),
            &options,
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                let _ = tx.send(env.filter(|_| result.is_ok()));
                Ok(())
            })),
        )
        .map_err(|_| START_ERROR)?;
    }
    let Some(environment) = wait(rx, cancel)? else {
        return Ok(());
    };
    let mut folder = PWSTR::null();
    unsafe {
        environment
            .cast::<ICoreWebView2Environment7>()
            .and_then(|env| env.UserDataFolder(&mut folder))
            .map_err(|_| START_ERROR)?;
    }
    if fs::canonicalize(take_pwstr(folder)).map_err(|_| START_ERROR)?
        != fs::canonicalize(&profile.0).map_err(|_| START_ERROR)?
    {
        return Err(START_ERROR.into());
    }
    let (tx, rx) = mpsc::channel();
    unsafe {
        environment
            .CreateCoreWebView2Controller(
                window.0,
                &CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |result, controller| {
                        let _ = tx.send(controller.filter(|_| result.is_ok()));
                        Ok(())
                    },
                )),
            )
            .map_err(|_| START_ERROR)?;
    }
    let Some(controller) = wait(rx, cancel)? else {
        return Ok(());
    };
    CONTROLLER.with(|slot| slot.replace(Some(controller.clone())));
    let failed = Rc::new(Cell::new(false));
    resize(window.0, &controller).map_err(|_| START_ERROR)?;
    unsafe {
        controller
            .cast::<ICoreWebView2Controller4>()
            .and_then(|c| c.SetAllowExternalDrop(false))
            .map_err(|_| START_ERROR)?;
        let web = controller.CoreWebView2().map_err(|_| START_ERROR)?;
        configure(&web, uri.as_str(), failed.clone()).map_err(|_| START_ERROR)?;
        controller.SetIsVisible(true).map_err(|_| START_ERROR)?;
        let _ = ShowWindow(window.0, SW_SHOW);
    }
    while pump(cancel) {
        if failed.get() {
            return Err(FAILED.into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_never_interpolates_discord_names_or_links() {
        for (video, name) in [
            (true, "media.mp4"),
            (false, "media.ogg"),
            (false, "media.webm"),
            (true, "media.webm"),
        ] {
            let html = document(name, video).unwrap();
            assert!(html.contains(if video { "<video " } else { "<audio " }));
            assert!(html.contains(" controls autoplay "));
            assert!(html.contains("default-src 'none'"));
            assert!(html.contains("media-src file:"));
            assert!(!html.contains("<script") && !html.contains("://"));
        }
        for name in [
            "../media.mp4",
            "media.mp4.html",
            "media.html",
            "https://invalid.example/evil.mp4",
            "media.mp4\" onerror=\"alert()",
            "video.mp3",
        ] {
            assert!(document(name, true).is_none() && document(name, false).is_none());
        }
        assert!(document("media.mp3", true).is_none());
        assert!(document("media.mp4", false).is_none());
    }

    #[test]
    fn only_owned_page_is_removed_and_cancel_never_opens_a_player() {
        let root = std::env::temp_dir().join(format!("nd-player-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let media = root.join("media.wav");
        fs::write(&media, b"synthetic").unwrap();
        play(&media, false, &AtomicBool::new(true)).unwrap();
        assert!(!root.join("player.html").exists());
        let page = Page::create(&media, false).unwrap();
        let contents = fs::read(&page.0).unwrap();
        assert!(Page::create(&media, false).is_err());
        assert_eq!(fs::read(&page.0).unwrap(), contents);
        drop(page);
        assert!(!root.join("player.html").exists());
        assert_eq!(fs::read(&media).unwrap(), b"synthetic");
        fs::remove_file(media).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
