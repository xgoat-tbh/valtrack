#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    ToggleAlwaysOnTop,
    Quit,
}

/// Shared 32x32 RGBA Obsidian V-Radar Crest emblem matching executable/tray branding.
pub fn app_icon_rgba_32() -> Vec<u8> {
    include_bytes!("../assets/icon_32.rgba").to_vec()
}

/// Shared 64x64 RGBA Obsidian V-Radar Crest emblem for HiDPI window/taskbar icons.
pub fn app_icon_rgba_64() -> Vec<u8> {
    include_bytes!("../assets/icon_64.rgba").to_vec()
}

#[cfg(target_os = "windows")]
mod win {
    use super::{TrayAction, app_icon_rgba_32};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_NOSOUND, NIM_ADD, NIM_DELETE,
        NIM_MODIFY, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos,
        GetMessageW, GetWindowLongPtrW, HICON, ICONINFO, KillTimer, MB_ICONASTERISK, MF_STRING,
        MSG, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
        SetForegroundWindow, SetTimer, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP, WM_CLOSE, WM_COMMAND,
        WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WM_TIMER,
        WNDCLASSEXW, WS_OVERLAPPED,
    };

    const TRAY_UID: u32 = 1;
    const MSG_TRAY: u32 = WM_APP + 1;
    const MSG_NOTICE: u32 = WM_APP + 2;
    const CMD_SHOW: usize = 1001;
    const CMD_AOT: usize = 1002;
    const CMD_QUIT: usize = 1003;

    struct NoticeItem {
        title: String,
        body: String,
        sound: bool,
    }

    struct TrayCtx {
        cb: Box<dyn Fn(TrayAction) + Send + Sync>,
        icon: HICON,
        taskbar_created_msg: u32,
        queue: Arc<Mutex<VecDeque<NoticeItem>>>,
    }

    pub struct TrayHandle {
        hwnd: isize,
        queue: Arc<Mutex<VecDeque<NoticeItem>>>,
        thread: Option<thread::JoinHandle<()>>,
    }

    impl TrayHandle {
        pub fn start<F>(on_action: F) -> Self
        where
            F: Fn(TrayAction) + Send + Sync + 'static,
        {
            let queue = Arc::new(Mutex::new(VecDeque::new()));
            let q_thread = Arc::clone(&queue);
            let (hwnd_tx, hwnd_rx) = std::sync::mpsc::channel::<isize>();

            let jh = thread::Builder::new()
                .name("valtrack-tray".into())
                .spawn(move || unsafe {
                    let hinst = GetModuleHandleW(std::ptr::null());
                    let cls_w = wide("ValTrackTrayWnd");
                    let wc = WNDCLASSEXW {
                        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                        lpfnWndProc: Some(tray_wnd_proc),
                        hInstance: hinst,
                        lpszClassName: cls_w.as_ptr(),
                        ..std::mem::zeroed()
                    };
                    let _ = RegisterClassExW(&wc);

                    let hwnd = CreateWindowExW(
                        0,
                        cls_w.as_ptr(),
                        cls_w.as_ptr(),
                        WS_OVERLAPPED,
                        0,
                        0,
                        0,
                        0,
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                        hinst,
                        std::ptr::null(),
                    );
                    if hwnd.is_null() {
                        let _ = hwnd_tx.send(0);
                        return;
                    }

                    let icon = create_hicon_32();
                    let taskbar_msg_name = wide("TaskbarCreated");
                    let taskbar_created_msg = RegisterWindowMessageW(taskbar_msg_name.as_ptr());

                    let ctx = Box::new(TrayCtx {
                        cb: Box::new(on_action),
                        icon,
                        taskbar_created_msg,
                        queue: q_thread,
                    });
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(ctx) as isize);
                    add_tray_icon(hwnd, icon);
                    let _ = hwnd_tx.send(hwnd as isize);

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                });

            let hwnd = hwnd_rx.recv().unwrap_or(0);
            Self {
                hwnd,
                queue,
                thread: jh.ok(),
            }
        }

        pub fn stop(mut self) {
            let hw = self.hwnd;
            self.hwnd = 0;
            if hw != 0 {
                unsafe {
                    let _ = PostMessageW(hw as HWND, WM_CLOSE, 0, 0);
                }
            }
            if let Some(jh) = self.thread.take() {
                let _ = jh.join();
            }
        }

        pub fn show_toast(&self, title: &str, body: &str, sound: bool) {
            if self.hwnd == 0 {
                return;
            }
            if let Ok(mut guard) = self.queue.lock() {
                guard.push_back(NoticeItem {
                    title: title.to_string(),
                    body: body.to_string(),
                    sound,
                });
            }
            unsafe {
                let _ = PostMessageW(self.hwnd as HWND, MSG_NOTICE, 0, 0);
            }
        }
    }

    impl Drop for TrayHandle {
        fn drop(&mut self) {
            if self.hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
                }
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn copy_wide_slice(dst: &mut [u16], text: &str) {
        dst.fill(0);
        let max_len = dst.len().saturating_sub(1);
        for (slot, ch) in dst.iter_mut().take(max_len).zip(text.encode_utf16()) {
            *slot = ch;
        }
    }

    unsafe fn create_hicon_32() -> HICON {
        let rgba = app_icon_rgba_32();
        let mut bgra = Vec::with_capacity(rgba.len());
        for px in rgba.chunks_exact(4) {
            bgra.push(px[2]);
            bgra.push(px[1]);
            bgra.push(px[0]);
            bgra.push(px[3]);
        }
        let color_bmp = unsafe { CreateBitmap(32, 32, 1, 32, bgra.as_ptr() as *const _) };
        let mask_bits = [0u32; 32];
        let mask_bmp = unsafe { CreateBitmap(32, 32, 1, 1, mask_bits.as_ptr() as *const _) };
        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let hicon = unsafe { CreateIconIndirect(&ii) };
        unsafe {
            if !color_bmp.is_null() {
                let _ = DeleteObject(color_bmp);
            }
            if !mask_bmp.is_null() {
                let _ = DeleteObject(mask_bmp);
            }
        }
        hicon
    }

    unsafe fn add_tray_icon(hwnd: HWND, icon: HICON) {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = MSG_TRAY;
        nid.hIcon = icon;
        copy_wide_slice(&mut nid.szTip, "ValTrack — VALORANT Companion");
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        }
    }

    unsafe fn show_context_menu(hwnd: HWND) {
        unsafe {
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return;
            }
            let l_show = wide("Open ValTrack");
            let l_aot = wide("Toggle Always on Top");
            let l_quit = wide("Quit ValTrack");
            let _ = AppendMenuW(menu, MF_STRING, CMD_SHOW, l_show.as_ptr());
            let _ = AppendMenuW(menu, MF_STRING, CMD_AOT, l_aot.as_ptr());
            let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, l_quit.as_ptr());

            let mut pt = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                std::ptr::null(),
            );
            let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
            let _ = DestroyMenu(menu);
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut TrayCtx;
        if !ptr.is_null() {
            let ctx = unsafe { &*ptr };
            if msg == ctx.taskbar_created_msg && ctx.taskbar_created_msg != 0 {
                unsafe { add_tray_icon(hwnd, ctx.icon) };
            }
            match msg {
                MSG_TRAY => {
                    let ev = lparam as u32;
                    if ev == WM_LBUTTONDBLCLK || ev == WM_LBUTTONUP {
                        (ctx.cb)(TrayAction::ShowWindow);
                    } else if ev == WM_RBUTTONUP {
                        unsafe { show_context_menu(hwnd) };
                    }
                    return 0;
                }
                MSG_NOTICE => {
                    while let Some(item) = ctx.queue.lock().ok().and_then(|mut q| q.pop_front()) {
                        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
                        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                        nid.hWnd = hwnd;
                        nid.uID = TRAY_UID;
                        nid.uFlags = NIF_INFO;
                        nid.dwInfoFlags = if item.sound {
                            NIIF_INFO
                        } else {
                            NIIF_INFO | NIIF_NOSOUND
                        };
                        copy_wide_slice(&mut nid.szInfoTitle, &item.title);
                        copy_wide_slice(&mut nid.szInfo, &item.body);
                        unsafe {
                            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                            if item.sound {
                                let _ = MessageBeep(MB_ICONASTERISK);
                            }
                        }
                    }
                    return 0;
                }
                WM_COMMAND => {
                    match wparam & 0xFFFF {
                        CMD_SHOW => (ctx.cb)(TrayAction::ShowWindow),
                        CMD_AOT => (ctx.cb)(TrayAction::ToggleAlwaysOnTop),
                        CMD_QUIT => (ctx.cb)(TrayAction::Quit),
                        _ => {}
                    }
                    return 0;
                }
                WM_CLOSE => {
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                    return 0;
                }
                WM_DESTROY => {
                    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = TRAY_UID;
                    unsafe {
                        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                        if !ctx.icon.is_null() {
                            let _ = DestroyIcon(ctx.icon);
                        }
                        let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        drop(Box::from_raw(ptr));
                        PostQuitMessage(0);
                    }
                    return 0;
                }
                _ => {}
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    const WATCH_TIMER_ID: usize = 1;
    const MSG_WATCH_OPEN: u32 = WM_APP + 20;
    const MSG_WATCH_QUIT: u32 = WM_APP + 21;

    struct WatchCtx {
        activate_msg: u32,
        quit_msg: u32,
        launch: bool,
    }

    unsafe extern "system" fn watch_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WatchCtx;
        if !ptr.is_null() {
            let ctx = unsafe { &mut *ptr };
            if (ctx.activate_msg != 0 && msg == ctx.activate_msg) || msg == MSG_WATCH_OPEN {
                ctx.launch = true;
                unsafe {
                    let _ = KillTimer(hwnd, WATCH_TIMER_ID);
                    let _ = DestroyWindow(hwnd);
                }
                return 0;
            }
            if (ctx.quit_msg != 0 && msg == ctx.quit_msg) || msg == MSG_WATCH_QUIT || msg == WM_CLOSE
            {
                ctx.launch = false;
                unsafe {
                    let _ = KillTimer(hwnd, WATCH_TIMER_ID);
                    let _ = DestroyWindow(hwnd);
                }
                return 0;
            }
            if msg == WM_TIMER && wparam == WATCH_TIMER_ID {
                if crate::autostart::is_valorant_running() {
                    ctx.launch = true;
                    unsafe {
                        let _ = KillTimer(hwnd, WATCH_TIMER_ID);
                        let _ = DestroyWindow(hwnd);
                    }
                }
                return 0;
            }
            if msg == WM_DESTROY {
                unsafe {
                    PostQuitMessage(0);
                }
                return 0;
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// Lightweight standby tray watcher (`--watch`) using ~2 MB RAM until VALORANT opens
    /// or the user explicitly activates ValTrack.
    pub fn wait_for_valorant_or_open() -> bool {
        if crate::autostart::is_valorant_running() {
            return true;
        }
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let cls_w = wide("ValTrackWatchWnd");
            let title_w = wide(crate::autostart::WINDOW_TITLE);
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(watch_wnd_proc),
                hInstance: hinst,
                lpszClassName: cls_w.as_ptr(),
                ..std::mem::zeroed()
            };
            let _ = RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                0,
                cls_w.as_ptr(),
                title_w.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                return true;
            }

            let activate_msg =
                RegisterWindowMessageW(wide(crate::autostart::ACTIVATE_MSG_NAME).as_ptr());
            let quit_msg = RegisterWindowMessageW(wide(crate::autostart::QUIT_MSG_NAME).as_ptr());
            let mut ctx = Box::new(WatchCtx {
                activate_msg,
                quit_msg,
                launch: false,
            });
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (&mut *ctx as *mut WatchCtx) as isize);

            let hw_val = hwnd as isize;
            let tray = TrayHandle::start(move |act| {
                let h = hw_val as HWND;
                match act {
                    TrayAction::ShowWindow => {
                        let _ = PostMessageW(h, MSG_WATCH_OPEN, 0, 0);
                    }
                    TrayAction::Quit => {
                        let _ = PostMessageW(h, MSG_WATCH_QUIT, 0, 0);
                    }
                    TrayAction::ToggleAlwaysOnTop => {}
                }
            });

            let _ = SetTimer(hwnd, WATCH_TIMER_ID, 1200, None);
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            tray.stop();
            ctx.launch
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win {
    use super::TrayAction;

    pub struct TrayHandle;

    impl TrayHandle {
        pub fn start<F>(_on_action: F) -> Self
        where
            F: Fn(TrayAction) + Send + Sync + 'static,
        {
            Self
        }

        pub fn stop(self) {}

        pub fn show_toast(&self, _title: &str, _body: &str, _sound: bool) {}
    }

    pub fn wait_for_valorant_or_open() -> bool {
        true
    }
}

pub use win::{TrayHandle, wait_for_valorant_or_open};
