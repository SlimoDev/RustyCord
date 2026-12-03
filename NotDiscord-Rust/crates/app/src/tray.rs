//! The hidden Win32 owner receives Shell notifications even when the root is
//! hidden. Its callbacks only enqueue commands for the application's UI thread.
use eframe::egui::{Context, ViewportCommand, ViewportId};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{cell::Cell, mem::size_of, sync::OnceLock};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
            DeleteObject, GetMonitorInfoW, HGDIOBJ, MONITOR_DEFAULTTONEAREST,
            MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_NOSOUND,
                NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT,
                NINF_KEY, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFYICONDATAW_0,
                NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const WINDOW_CLASS: PCWSTR = w!("NotDiscord.TrayHost.v1");
const CALLBACK: u32 = WM_APP + 17;
const ICON_ID: u32 = 1;
const OPEN: u32 = 1;
const CHECK: u32 = 2;
const QUIT: u32 = 3;
const MENU: [(u32, &str); 4] = [
    (OPEN, "Abrir NotDiscord"),
    (CHECK, "Buscar actualizaciones…"),
    (0, ""),
    (QUIT, "Salir de NotDiscord"),
];

#[derive(Default)]
pub struct Events {
    pub open: bool,
    pub check: bool,
    pub quit: bool,
    pub end_session: bool,
    pub taskbar_created: bool,
    pub display_changed: bool,
    pub notice_clicked: bool,
}

struct Host {
    ctx: Context,
    on_end_session: Box<dyn Fn()>,
    events: Cell<Events>,
    taskbar_message: u32,
    check_enabled: Cell<bool>,
    menu_open: Cell<bool>,
}

impl Host {
    fn enqueue(&self, record: impl FnOnce(&mut Events)) {
        let mut events = self.events.take();
        record(&mut events);
        self.events.set(events);
        self.ctx.request_repaint_of(ViewportId::ROOT);
    }
}

struct Icon(HICON);

impl Drop for Icon {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

pub struct Tray {
    owner: HWND,
    host: Box<Host>,
    icons: Option<(Icon, Icon)>,
    registered: bool,
    attempted: bool,
    media_active: bool,
    status: String,
}

impl Tray {
    pub fn new(ctx: &Context, identity: &str, on_end_session: impl Fn() + 'static) -> Option<Self> {
        let module = unsafe { GetModuleHandleW(None) }.ok()?;
        let module = HINSTANCE(module.0);
        static CLASS_REGISTERED: OnceLock<bool> = OnceLock::new();
        if !*CLASS_REGISTERED.get_or_init(|| {
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: module,
                lpszClassName: WINDOW_CLASS,
                ..Default::default()
            };
            unsafe { RegisterClassW(&class) != 0 }
        }) {
            return None;
        }
        let host = Box::new(Host {
            ctx: ctx.clone(),
            on_end_session: Box::new(on_end_session),
            events: Cell::new(Events::default()),
            taskbar_message: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
            check_enabled: Cell::new(false),
            menu_open: Cell::new(false),
        });
        if host.taskbar_message == 0 {
            return None;
        }
        let owner = unsafe {
            // A hidden top-level window receives TaskbarCreated broadcasts and
            // system session notifications. It never takes a taskbar slot.
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                WINDOW_CLASS,
                &HSTRING::from(identity),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(module),
                Some((&*host as *const Host).cast()),
            )
        }
        .ok()?;
        Some(Self {
            owner,
            host,
            icons: None,
            registered: false,
            attempted: false,
            media_active: false,
            status: String::new(),
        })
    }

    pub fn events(&mut self) -> Events {
        let events = self.host.events.take();
        if events.taskbar_created {
            self.unregister();
        }
        events
    }

    pub fn sync(&mut self, enabled: bool, media_active: bool, can_check: bool) -> bool {
        self.host.check_enabled.set(can_check);
        if !enabled {
            self.unregister();
            return false;
        }
        let media_changed = self.media_active != media_active;
        self.media_active = media_active;
        if self.registered {
            if media_changed && !self.refresh() {
                self.unregister();
            }
        } else if !self.attempted {
            self.register();
        }
        self.registered
    }

    /// Confirm that the Shell can still reach the icon immediately before hiding.
    pub fn verify(&mut self) -> bool {
        if self.registered && self.refresh() {
            return true;
        }
        self.unregister();
        self.register()
    }

    fn id(&self) -> NOTIFYICONDATAW {
        icon_id(self.owner)
    }

    fn icon_data(&self) -> NOTIFYICONDATAW {
        let mut data = self.id();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.uCallbackMessage = CALLBACK;
        if let Some((idle, active)) = &self.icons {
            data.hIcon = if self.media_active { active.0 } else { idle.0 };
        }
        let lead = if self.media_active {
            "NotDiscord · Llamada o medios activos"
        } else {
            "NotDiscord"
        };
        let tip = if self.status.is_empty() {
            lead.to_owned()
        } else {
            format!("{lead}\n{}", self.status)
        };
        put_utf16(&mut data.szTip, &tip);
        data
    }

    fn register(&mut self) -> bool {
        self.attempted = true;
        self.icons = self.icons.take().or_else(make_icons);
        if self.icons.is_none() {
            return false;
        }
        let mut data = self.icon_data();
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return false;
        }
        data.Anonymous = NOTIFYICONDATAW_0 {
            uVersion: NOTIFYICON_VERSION_4,
        };
        self.registered = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) }.as_bool();
        if !self.registered {
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
        }
        self.registered
    }

    fn refresh(&self) -> bool {
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.icon_data()) }.as_bool()
    }

    pub fn unregister(&mut self) {
        if self.registered {
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.id()) };
            self.registered = false;
        }
        self.attempted = false;
    }

    pub fn set_status(&mut self, status: &str) {
        self.status.clear();
        self.status.push_str(status);
        if self.registered && !self.refresh() {
            self.unregister();
        }
    }

    pub fn notify(&self, title: &str, message: &str) -> bool {
        if !self.registered {
            return false;
        }
        let mut data = self.id();
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        put_utf16(&mut data.szInfoTitle, title);
        put_utf16(&mut data.szInfo, message);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.unregister();
        let _ = unsafe { DestroyWindow(self.owner) };
    }
}

pub fn allow_activation_foreground(identity: &str) {
    if let Ok(window) = unsafe { FindWindowW(WINDOW_CLASS, &HSTRING::from(identity)) } {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        if pid != 0 {
            let _ = unsafe { AllowSetForegroundWindow(pid) };
        }
    }
}

pub fn root_window(handle: &impl HasWindowHandle) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = handle.window_handle().ok()?.as_raw() else {
        return None;
    };
    Some(HWND(handle.hwnd.get() as _))
}

pub fn visible(root: HWND) -> bool {
    unsafe { IsWindowVisible(root) }.as_bool()
}

pub fn hide(ctx: &Context, root: HWND) {
    let _ = unsafe { ShowWindow(root, SW_HIDE) };
    ctx.send_viewport_cmd(ViewportCommand::Visible(false));
}

pub fn restore(ctx: &Context, root: Option<HWND>) {
    if let Some(root) = root {
        unsafe {
            let _ = ShowWindow(
                root,
                if IsIconic(root).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            if MonitorFromWindow(root, MONITOR_DEFAULTTONULL).is_invalid() {
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(MonitorFromWindow(root, MONITOR_DEFAULTTONEAREST), &mut info)
                    .as_bool()
                {
                    let _ = SetWindowPos(
                        root,
                        None,
                        info.rcWork.left,
                        info.rcWork.top,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            }
            if !SetForegroundWindow(root).as_bool() {
                let info = FLASHWINFO {
                    cbSize: size_of::<FLASHWINFO>() as u32,
                    hwnd: root,
                    dwFlags: FLASHW_TRAY,
                    uCount: 1,
                    dwTimeout: 0,
                };
                let _ = FlashWindowEx(&info);
            }
        }
    }
    // Keep winit's cached visibility in step with the synchronous restore.
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
}

fn put_utf16(out: &mut [u16], value: &str) {
    let mut cursor = 0;
    for ch in value.chars() {
        let mut encoded = [0; 2];
        let units = ch.encode_utf16(&mut encoded);
        let end = cursor + units.len();
        if end >= out.len() {
            break;
        }
        out[cursor..end].copy_from_slice(units);
        cursor = end;
    }
}

fn icon_id(owner: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: owner,
        uID: ICON_ID,
        ..Default::default()
    }
}

fn make_icons() -> Option<(Icon, Icon)> {
    const SIZE: u32 = 32;
    let bytes = include_bytes!("../../../assets/discord.ico");
    let mut image = image::load_from_memory(bytes)
        .ok()?
        .resize_exact(SIZE, SIZE, image::imageops::FilterType::Triangle)
        .into_rgba8();
    let idle = make_icon(&image)?;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let radius = (x as i32 - 25).pow(2) + (y as i32 - 25).pow(2);
        if radius <= 36 {
            *pixel = if radius <= 20 {
                image::Rgba([49, 203, 118, 255])
            } else {
                image::Rgba([20, 27, 34, 255])
            };
        }
    }
    Some((idle, make_icon(&image)?))
}

fn make_icon(image: &image::RgbaImage) -> Option<Icon> {
    let width = image.width() as i32;
    let height = image.height() as i32;
    let bitmap_info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = std::ptr::null_mut();
    let color =
        unsafe { CreateDIBSection(None, &bitmap_info, DIB_RGB_COLORS, &mut pixels, None, 0) }
            .ok()?;
    // The 32-bit DIB supplies the transparent alpha channel. The monochrome
    // mask is required by CreateIconIndirect even for these alpha icons.
    let mask_bits = [0u8; 32 * 4];
    let mask = unsafe { CreateBitmap(width, height, 1, 1, Some(mask_bits.as_ptr().cast())) };
    let icon = if !pixels.is_null() && !mask.is_invalid() {
        let dst =
            unsafe { std::slice::from_raw_parts_mut(pixels.cast::<u8>(), image.as_raw().len()) };
        for (src, dst) in image.as_raw().chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
            dst.copy_from_slice(&[src[2], src[1], src[0], src[3]]);
        }
        let info = ICONINFO {
            fIcon: true.into(),
            hbmMask: mask,
            hbmColor: color,
            ..Default::default()
        };
        unsafe { CreateIconIndirect(&info) }.ok().map(Icon)
    } else {
        None
    };
    let _ = unsafe { DeleteObject(HGDIOBJ(color.0)) };
    if !mask.is_invalid() {
        let _ = unsafe { DeleteObject(HGDIOBJ(mask.0)) };
    }
    icon
}

struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        let _ = unsafe { DestroyMenu(self.0) };
    }
}

fn build_menu(can_check: bool) -> windows::core::Result<Menu> {
    let menu = Menu(unsafe { CreatePopupMenu()? });
    for (id, label) in MENU {
        if id == 0 {
            unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, PCWSTR::null())? };
        } else {
            let flags = if id == CHECK && !can_check {
                MF_STRING | MF_GRAYED
            } else {
                MF_STRING
            };
            unsafe { AppendMenuW(menu.0, flags, id as usize, &HSTRING::from(label))? };
        }
    }
    unsafe { SetMenuDefaultItem(menu.0, OPEN, 0)? };
    Ok(menu)
}

fn popup(owner: HWND, host: &Host) {
    if host.menu_open.replace(true) {
        return;
    }
    let result = build_menu(host.check_enabled.get())
        .ok()
        .map(|menu| unsafe {
            let icon = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: owner,
                uID: ICON_ID,
                ..Default::default()
            };
            // The Shell does not define wParam for WM_CONTEXTMENU with version 4.
            // Use the icon bounds for mouse and keyboard alike, including overflow.
            let (point, alignment) = if let Ok(rect) = Shell_NotifyIconGetRect(&icon) {
                (
                    POINT {
                        x: rect.left,
                        y: rect.top,
                    },
                    TPM_BOTTOMALIGN,
                )
            } else {
                let mut cursor = POINT::default();
                let _ = GetCursorPos(&mut cursor);
                (cursor, TPM_TOPALIGN)
            };
            let _ = SetForegroundWindow(owner);
            let command = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | alignment,
                point.x,
                point.y,
                None,
                owner,
                None,
            );
            let _ = PostMessageW(Some(owner), WM_NULL, WPARAM(0), LPARAM(0));
            if command.0 == 0 {
                let _ = Shell_NotifyIconW(NIM_SETFOCUS, &icon_id(owner));
            }
            command.0 as u32
        });
    host.menu_open.set(false);
    match result {
        Some(OPEN) => host.enqueue(|events| events.open = true),
        Some(CHECK) if host.check_enabled.get() => host.enqueue(|events| events.check = true),
        Some(QUIT) => host.enqueue(|events| events.quit = true),
        _ => {}
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize) };
    }
    let host = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Host).as_ref() };
    if let Some(host) = host {
        match message {
            WM_NCDESTROY => {
                unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            }
            WM_QUERYENDSESSION => return LRESULT(1),
            WM_ENDSESSION if wparam.0 != 0 => {
                // Windows can end the process as soon as this callback returns.
                (host.on_end_session)();
                let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &icon_id(hwnd)) };
                host.enqueue(|events| events.end_session = true);
                return LRESULT(0);
            }
            WM_DISPLAYCHANGE => host.enqueue(|events| events.display_changed = true),
            _ if message == host.taskbar_message => {
                host.enqueue(|events| events.taskbar_created = true)
            }
            CALLBACK if (lparam.0 as u32 >> 16) == ICON_ID => {
                let event = lparam.0 as u16 as u32;
                match event {
                    WM_CONTEXTMENU => popup(hwnd, host),
                    NIN_SELECT | WM_LBUTTONUP => host.enqueue(|events| events.open = true),
                    event if event == NIN_SELECT | NINF_KEY => {
                        host.enqueue(|events| events.open = true)
                    }
                    windows::Win32::UI::Shell::NIN_BALLOONUSERCLICK => {
                        host.enqueue(|events| events.notice_clicked = true);
                    }
                    _ => {}
                }
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_keeps_query_separate_from_permanent_exit() {
        let menu = build_menu(false).unwrap();
        unsafe {
            assert_eq!(GetMenuItemCount(Some(menu.0)), 4);
            assert_eq!(GetMenuItemID(menu.0, 0), OPEN);
            assert_eq!(GetMenuItemID(menu.0, 1), CHECK);
            assert_ne!(GetMenuState(menu.0, 2, MF_BYPOSITION) & MF_SEPARATOR.0, 0);
            assert_eq!(GetMenuItemID(menu.0, 3), QUIT);
            assert_ne!(GetMenuState(menu.0, CHECK, MF_BYCOMMAND) & MF_GRAYED.0, 0);
            for (id, expected) in MENU.into_iter().filter(|(id, _)| *id != 0) {
                let mut label = [0; 64];
                let length = GetMenuStringW(menu.0, id, Some(&mut label), MF_BYCOMMAND);
                assert_eq!(
                    String::from_utf16(&label[..length as usize]).unwrap(),
                    expected
                );
            }
        }
    }

    #[test]
    fn tooltip_keeps_a_terminator_and_complete_utf16_characters() {
        let mut buffer = [0; 4];
        put_utf16(&mut buffer, "a🎧b");
        assert_eq!(String::from_utf16(&buffer[..3]).unwrap(), "a🎧");
        assert_eq!(buffer[3], 0);
        let mut shorter = [0; 3];
        put_utf16(&mut shorter, "a🎧");
        assert_eq!(shorter, [b'a' as u16, 0, 0]);
    }
}
