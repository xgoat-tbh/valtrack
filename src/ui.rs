use crate::assets::{AssetIndex, fetch_or_load_png_bytes, is_allowed_valorant_asset_url};
use crate::licensing::{AuthStateView, DEFAULT_WEB_URL, open_external_url};
use crate::models::{
    AppSettings, AppState, BootProgress, CareerFormSummary, CareerHubView, ClientPhase,
    DodgeEvent, EncounterSummary, EquippedWeapon, GameModeKind, LiveScoreInfo, LockState,
    MatchPhaseKind, MatchViewModel, PlayerRowView, RecentMatchView, ServerPingView,
    SessionSummaryView, TeamSummary, ThreatBadge, UpdateStateView, WorkerAlert, app_data_dir,
    save_settings,
};
use crate::tray::{TrayAction, TrayHandle, app_icon_rgba_64};
use crate::worker::{SharedSnapshot, WorkerCmd, WorkerHandle, start_worker};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use wry::http::{Request, Response, StatusCode};
use wry::{RequestAsyncResponder, WebContext, WebViewBuilder};

#[cfg(target_os = "windows")]
use wry::{MemoryUsageLevel, Theme, WebViewBuilderExtWindows, WebViewExtWindows};

#[cfg(target_os = "windows")]
mod win_bounds {
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    use windows_sys::Win32::UI::Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetWindowRect, IsIconic, MINMAXINFO,
        PostMessageW, RegisterWindowMessageW, SW_RESTORE, SW_SHOW, SWP_NOZORDER, SWP_SHOWWINDOW,
        SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, WA_INACTIVE, WM_ACTIVATE,
        WM_CLOSE, WM_GETMINMAXINFO, WNDPROC,
    };

    static PREV_WNDPROC: AtomicIsize = AtomicIsize::new(0);
    static ACTIVATE_MSG: AtomicU32 = AtomicU32::new(0);
    static QUIT_MSG: AtomicU32 = AtomicU32::new(0);
    static FORCE_QUIT: AtomicBool = AtomicBool::new(false);

    pub fn take_force_quit() -> bool {
        FORCE_QUIT.swap(false, Ordering::AcqRel)
    }

    unsafe fn ensure_on_screen(hwnd: HWND) {
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        if unsafe { GetWindowRect(hwnd, &mut rc) } == 0 {
            return;
        }
        let w = rc.right - rc.left;
        let h = rc.bottom - rc.top;
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if !hmon.is_null() && unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
            let work = mi.rcWork;
            let off_screen = rc.right < work.left + 80
                || rc.left > work.right - 80
                || rc.bottom < work.top + 80
                || rc.top > work.bottom - 80
                || w < 400
                || h < 250;
            if off_screen {
                let target_w = 1360.min((work.right - work.left).max(640));
                let target_h = 840.min((work.bottom - work.top).max(480));
                let x = work.left + ((work.right - work.left) - target_w) / 2;
                let y = work.top + ((work.bottom - work.top) - target_h) / 2;
                let _ = unsafe {
                    SetWindowPos(
                        hwnd,
                        std::ptr::null_mut(),
                        x,
                        y,
                        target_w,
                        target_h,
                        SWP_NOZORDER | SWP_SHOWWINDOW,
                    )
                };
            }
        }
    }

    pub fn restore_and_focus_window(window: &tao::window::Window) {
        let hwnd = window.hwnd() as HWND;
        if hwnd.is_null() {
            return;
        }
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            if IsIconic(hwnd) != 0 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            ensure_on_screen(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    unsafe extern "system" fn valtrack_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let quit_msg = QUIT_MSG.load(Ordering::Relaxed);
        if quit_msg != 0 && msg == quit_msg {
            FORCE_QUIT.store(true, Ordering::Release);
            unsafe {
                let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            return 0;
        }
        let act_msg = ACTIVATE_MSG.load(Ordering::Relaxed);
        if act_msg != 0 && msg == act_msg {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOW);
                if IsIconic(hwnd) != 0 {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                ensure_on_screen(hwnd);
                let _ = SetForegroundWindow(hwnd);
            }
            return 0;
        }

        let prev = PREV_WNDPROC.load(Ordering::Relaxed);
        let ret = if prev != 0 {
            let prev_fn: WNDPROC = unsafe { std::mem::transmute(prev) };
            unsafe { CallWindowProcW(prev_fn, hwnd, msg, wparam, lparam) }
        } else {
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        };

        if msg == WM_ACTIVATE && (wparam & 0xFFFF) != (WA_INACTIVE as usize) {
            unsafe {
                if IsIconic(hwnd) == 0 {
                    ensure_on_screen(hwnd);
                }
            }
        }

        if msg == WM_GETMINMAXINFO && lparam != 0 {
            let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if !hmon.is_null() && unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
                let work = mi.rcWork;
                let mon = mi.rcMonitor;
                let mut abd: APPBARDATA = unsafe { std::mem::zeroed() };
                abd.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
                let bar_state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) };
                let autohide = (bar_state & (ABS_AUTOHIDE as usize)) != 0;
                let fills_mon = work.left == mon.left
                    && work.top == mon.top
                    && work.right == mon.right
                    && work.bottom == mon.bottom;
                // Keep frameless maximized bounds strictly inside work area (with 2px margin when taskbar auto-hides)
                // so Windows never enters exclusive borderless fullscreen or hides the taskbar/Alt-Tab switcher.
                let inset = if autohide || fills_mon { 2 } else { 0 };
                let mmi = unsafe { &mut *(lparam as *mut MINMAXINFO) };
                mmi.ptMaxPosition.x = work.left - mon.left;
                mmi.ptMaxPosition.y = work.top - mon.top;
                mmi.ptMaxSize.x = (work.right - work.left).max(640);
                mmi.ptMaxSize.y = (work.bottom - work.top - inset).max(480);
            }
        }
        ret
    }

    pub fn install_workarea_maximize_hook(window: &tao::window::Window) {
        let hwnd = window.hwnd() as HWND;
        if hwnd.is_null() {
            return;
        }
        let msg_name: Vec<u16> = crate::autostart::ACTIVATE_MSG_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let msg_id = unsafe { RegisterWindowMessageW(msg_name.as_ptr()) };
        ACTIVATE_MSG.store(msg_id, Ordering::Relaxed);

        let quit_name: Vec<u16> = crate::autostart::QUIT_MSG_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let quit_id = unsafe { RegisterWindowMessageW(quit_name.as_ptr()) };
        QUIT_MSG.store(quit_id, Ordering::Relaxed);
        let prev = unsafe {
            SetWindowLongPtrW(
                hwnd,
                GWLP_WNDPROC,
                valtrack_wndproc as *const () as isize,
            )
        };
        PREV_WNDPROC.store(prev, Ordering::Relaxed);
    }
}

#[cfg(not(target_os = "windows"))]
mod win_bounds {
    pub fn install_workarea_maximize_hook(_window: &tao::window::Window) {}
    pub fn restore_and_focus_window(_window: &tao::window::Window) {}
    pub fn take_force_quit() -> bool {
        false
    }
}

const HTML_INDEX: &[u8] = include_bytes!("web/index.html");
const CSS_APP: &[u8] = include_bytes!("web/app.css");
const JS_APP: &[u8] = include_bytes!("web/app.js");
const ICON_PNG: &[u8] = include_bytes!("web/icon.png");

const FONT_INTER_400: &[u8] = include_bytes!("web/fonts/inter_400.woff2");
const FONT_INTER_500: &[u8] = include_bytes!("web/fonts/inter_500.woff2");
const FONT_INTER_600: &[u8] = include_bytes!("web/fonts/inter_600.woff2");
const FONT_INTER_700: &[u8] = include_bytes!("web/fonts/inter_700.woff2");
const FONT_RAJDHANI_600: &[u8] = include_bytes!("web/fonts/rajdhani_600.woff2");
const FONT_RAJDHANI_700: &[u8] = include_bytes!("web/fonts/rajdhani_700.woff2");
const FONT_MONO_500: &[u8] = include_bytes!("web/fonts/jetbrains_mono_500.woff2");
const FONT_MONO_700: &[u8] = include_bytes!("web/fonts/jetbrains_mono_700.woff2");

#[derive(Debug, Clone)]
enum AppEvent {
    WorkerUpdated,
    IpcCommand(String),
    Tray(TrayAction),
}

#[derive(Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
enum IpcCmd {
    Ready,
    UpdateSettings { settings: AppSettings },
    SwapSides,
    RefreshAssets,
    PollNow,
    DumpDiagnostics,
    DismissDodge,
    CheckUpdate,
    InstallUpdate,
    Login {
        api_url: String,
        email: String,
        secret_or_key: String,
    },
    ActivateToken {
        api_url: String,
        raw_token: String,
    },
    Logout,
    OpenCheckout {
        url: Option<String>,
    },
    DragWindow,
    MinimizeWindow,
    MaximizeWindow,
    HideToTray,
    QuitApp,
}

struct IconJob {
    key: String,
    url: String,
    bw: u32,
    bh: u32,
}

struct RamIconCache {
    map: HashMap<String, Vec<u8>>,
    order: VecDeque<String>,
    max_entries: usize,
}

impl RamIconCache {
    fn new(max_entries: usize) -> Self {
        Self {
            map: HashMap::with_capacity(max_entries),
            order: VecDeque::with_capacity(max_entries),
            max_entries,
        }
    }

    fn get(&self, key: &str) -> Option<&Vec<u8>> {
        self.map.get(key)
    }

    fn insert(&mut self, key: String, bytes: Vec<u8>) {
        if self.map.contains_key(&key) {
            return;
        }
        if self.order.len() >= self.max_entries
            && let Some(oldest) = self.order.pop_front()
        {
            self.map.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, bytes);
    }
}

struct IconPool {
    tx: Sender<IconJob>,
    ram: Arc<Mutex<RamIconCache>>,
    in_flight: Arc<Mutex<HashMap<String, Vec<RequestAsyncResponder>>>>,
}

fn icon_bucket_dims(w: u32, h: u32) -> (u32, u32) {
    if w <= 128 && h <= 128 {
        (128, 128)
    } else if w <= 260 && h <= 140 {
        (260, 128)
    } else {
        (w.clamp(128, 1280), h.clamp(128, 720))
    }
}

fn png_ok_response(png: Vec<u8>) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, "image/png")
        .header(CACHE_CONTROL, "public, max-age=86400")
        .body(png)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn not_found_response() -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(CONTENT_TYPE, "text/plain")
        .body(Vec::new())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

impl IconPool {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel::<IconJob>();
        let shared_rx = Arc::new(Mutex::new(rx));
        let icons_dir = Arc::new(AssetIndex::icons_dir());
        let ram = Arc::new(Mutex::new(RamIconCache::new(384)));
        let in_flight: Arc<Mutex<HashMap<String, Vec<RequestAsyncResponder>>>> =
            Arc::new(Mutex::new(HashMap::new()));

        for idx in 0..3 {
            let rx_clone = Arc::clone(&shared_rx);
            let dir_clone = Arc::clone(&icons_dir);
            let ram_clone = Arc::clone(&ram);
            let flight_clone = Arc::clone(&in_flight);
            let _ = thread::Builder::new()
                .name(format!("icon-worker-{idx}"))
                .spawn(move || {
                    let client = crate::riot::build_ipv4_client(
                        "ValTrack/0.2",
                        None,
                        6,
                        14,
                    );
                    loop {
                        let job = {
                            let guard = rx_clone.lock().unwrap_or_else(|e| e.into_inner());
                            guard.recv()
                        };
                        let Ok(job) = job else { break };
                        let fetched = fetch_or_load_png_bytes(
                            &client,
                            &dir_clone,
                            &job.url,
                            job.bw,
                            job.bh,
                        );
                        if let Some(ref png) = fetched
                            && let Ok(mut rg) = ram_clone.lock()
                        {
                            rg.insert(job.key.clone(), png.clone());
                        }
                        let responders = {
                            let mut fg = flight_clone.lock().unwrap_or_else(|e| e.into_inner());
                            fg.remove(&job.key).unwrap_or_default()
                        };
                        for resp_ch in responders {
                            let resp = match &fetched {
                                Some(png) => png_ok_response(png.clone()),
                                None => not_found_response(),
                            };
                            resp_ch.respond(resp);
                        }
                    }
                });
        }

        Self { tx, ram, in_flight }
    }

    fn handle_img_request(&self, query: Option<&str>, responder: RequestAsyncResponder) {
        let mut raw_url = None;
        let mut w: u32 = 128;
        let mut h: u32 = 128;

        if let Some(q) = query {
            for pair in q.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    match k {
                        "u" => raw_url = Some(percent_decode(v)),
                        "w" => w = v.parse::<u32>().unwrap_or(128).clamp(16, 1280),
                        "h" => h = v.parse::<u32>().unwrap_or(128).clamp(16, 720),
                        _ => {}
                    }
                }
            }
        }

        if let Some(url) = raw_url
            && is_allowed_valorant_asset_url(&url)
        {
            let (bw, bh) = icon_bucket_dims(w, h);
            let key = format!("{url}@{bw}x{bh}");
            if let Ok(rg) = self.ram.lock()
                && let Some(bytes) = rg.get(&key)
            {
                responder.respond(png_ok_response(bytes.clone()));
                return;
            }
            let enqueue = {
                let mut fg = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(waiters) = fg.get_mut(&key) {
                    waiters.push(responder);
                    false
                } else {
                    fg.insert(key.clone(), vec![responder]);
                    true
                }
            };
            if enqueue {
                let _ = self.tx.send(IconJob { key, url, bw, bh });
            }
            return;
        }

        let resp = Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .header(CONTENT_TYPE, "text/plain")
            .body(Vec::new())
            .unwrap_or_else(|_| Response::new(Vec::new()));
        responder.respond(resp);
    }
}

pub fn run_app(initial_settings: AppSettings) -> Result<(), String> {
    let event_loop = EventLoopBuilder::<AppEvent>::with_user_event().build();
    let app_icon = Icon::from_rgba(app_icon_rgba_64(), 64, 64).ok();
    let mut wb = WindowBuilder::new()
        .with_title("ValTrack — VALORANT Companion")
        .with_decorations(false)
        .with_resizable(true)
        .with_inner_size(LogicalSize::new(1360.0, 840.0))
        .with_min_inner_size(LogicalSize::new(1040.0, 680.0))
        .with_always_on_top(initial_settings.always_on_top);
    if let Some(ico) = app_icon {
        wb = wb.with_window_icon(Some(ico));
    }
    let window = wb
        .build(&event_loop)
        .map_err(|e| format!("Failed creating window: {e}"))?;
    win_bounds::install_workarea_maximize_hook(&window);

    let worker_proxy = event_loop.create_proxy();
    let worker: WorkerHandle = start_worker(
        initial_settings.clone(),
        Arc::new(move || {
            let _ = worker_proxy.send_event(AppEvent::WorkerUpdated);
        }),
    );

    let tray_proxy = event_loop.create_proxy();
    let tray = TrayHandle::start(move |act| {
        let _ = tray_proxy.send_event(AppEvent::Tray(act));
    });

    let icon_pool = Arc::new(IconPool::new());
    let protocol_pool = Arc::clone(&icon_pool);
    let protocol_shared = Arc::clone(&worker.shared);
    let ipc_proxy = event_loop.create_proxy();

    let webview_dir = app_data_dir().join("webview2");
    let _ = std::fs::create_dir_all(&webview_dir);
    let mut web_ctx = WebContext::new(Some(webview_dir));

    let builder = WebViewBuilder::new_with_web_context(&mut web_ctx)
        .with_background_color((15, 25, 35, 255))
        .with_hotkeys_zoom(false)
        .with_asynchronous_custom_protocol("app".into(), move |_id, req, responder| {
            handle_custom_protocol(&protocol_pool, &protocol_shared, &req, responder);
        })
        .with_ipc_handler(move |req: Request<String>| {
            let _ = ipc_proxy.send_event(AppEvent::IpcCommand(req.body().clone()));
        })
        .with_url("app://localhost/");

    #[cfg(target_os = "windows")]
    let builder = builder
        .with_theme(Theme::Dark)
        .with_default_context_menus(false)
        .with_browser_accelerator_keys(false);

    #[cfg(not(debug_assertions))]
    let builder = builder.with_devtools(false);

    let webview = builder
        .build(&window)
        .map_err(|e| format!("Failed creating WebView: {e}"))?;

    let mut ui_state = UiController {
        settings: initial_settings,
        page_ready: false,
        last_pushed_json: None,
        applied_always_on_top: false,
        minimized_match_id: None,
        worker,
    };
    ui_state.sync_always_on_top(&window);

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;

        match event {
            Event::WindowEvent {
                event: WindowEvent::Resized(_),
                ..
            } => {
                ui_state.sync_always_on_top(&window);
                ui_state.push_if_ready(&window, &webview);
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                if !win_bounds::take_force_quit() && ui_state.settings.minimize_to_tray {
                    window.set_visible(false);
                    #[cfg(target_os = "windows")]
                    {
                        let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
                    }
                    tray.show_toast(
                        "ValTrack Minimized",
                        "Running silently in the system tray. Right-click or double-click the tray icon anytime.",
                        false,
                    );
                } else {
                    let _ = ui_state.worker.cmd_tx.send(WorkerCmd::Shutdown);
                    *control_flow = ControlFlow::Exit;
                }
            }
            Event::WindowEvent {
                event: WindowEvent::Focused(focused),
                ..
            } => {
                #[cfg(target_os = "windows")]
                {
                    let level = if focused {
                        MemoryUsageLevel::Normal
                    } else {
                        MemoryUsageLevel::Low
                    };
                    let _ = webview.set_memory_usage_level(level);
                }
                if focused {
                    ui_state.push_if_ready(&window, &webview);
                }
            }
            Event::UserEvent(AppEvent::WorkerUpdated) => {
                let relaunch_path = {
                    let mut guard = ui_state.worker.shared.lock().unwrap_or_else(|e| e.into_inner());
                    guard.relaunch_exe_path.take()
                };
                if let Some(exe_path) = relaunch_path {
                    let _ = ui_state.worker.cmd_tx.send(WorkerCmd::Shutdown);
                    window.set_visible(false);
                    let _ = crate::updater::spawn_clean_relaunch(&exe_path);
                    *control_flow = ControlFlow::Exit;
                } else {
                    ui_state.handle_alerts_and_visibility(&window, &webview, &tray);
                    ui_state.push_if_ready(&window, &webview);
                }
            }
            Event::UserEvent(AppEvent::IpcCommand(raw)) => {
                if let Ok(cmd) = serde_json::from_str::<IpcCmd>(&raw) {
                    let should_quit = matches!(cmd, IpcCmd::QuitApp)
                        || (matches!(cmd, IpcCmd::HideToTray) && !ui_state.settings.minimize_to_tray);
                    if should_quit {
                        let _ = ui_state.worker.cmd_tx.send(WorkerCmd::Shutdown);
                        *control_flow = ControlFlow::Exit;
                    } else if matches!(cmd, IpcCmd::HideToTray) {
                        window.set_visible(false);
                        #[cfg(target_os = "windows")]
                        {
                            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
                        }
                    } else {
                        ui_state.handle_ipc(cmd, &window, &webview);
                    }
                }
            }
            Event::UserEvent(AppEvent::Tray(action)) => match action {
                TrayAction::ShowWindow => {
                    window.set_visible(true);
                    window.set_minimized(false);
                    win_bounds::restore_and_focus_window(&window);
                    window.set_focus();
                    #[cfg(target_os = "windows")]
                    {
                        let _ = webview.set_memory_usage_level(MemoryUsageLevel::Normal);
                    }
                    ui_state.push_if_ready(&window, &webview);
                }
                TrayAction::ToggleAlwaysOnTop => {
                    let mut next = ui_state.settings.clone();
                    next.always_on_top = !next.always_on_top;
                    ui_state.apply_settings(next, &window, &webview);
                }
                TrayAction::Quit => {
                    let _ = ui_state.worker.cmd_tx.send(WorkerCmd::Shutdown);
                    *control_flow = ControlFlow::Exit;
                }
            },
            _ => {}
        }
    });
}

fn handle_custom_protocol(
    pool: &IconPool,
    _shared: &Arc<Mutex<SharedSnapshot>>,
    req: &Request<Vec<u8>>,
    responder: RequestAsyncResponder,
) {
    let path = req.uri().path();
    match path {
        "/" | "/index.html" => responder.respond(static_asset(HTML_INDEX, "text/html; charset=utf-8")),
        "/app.css" => responder.respond(static_asset(CSS_APP, "text/css; charset=utf-8")),
        "/app.js" => responder.respond(static_asset(
            JS_APP,
            "application/javascript; charset=utf-8",
        )),
        "/icon.png" => responder.respond(static_asset(ICON_PNG, "image/png")),
        "/fonts/inter_400.woff2" => responder.respond(static_asset(FONT_INTER_400, "font/woff2")),
        "/fonts/inter_500.woff2" => responder.respond(static_asset(FONT_INTER_500, "font/woff2")),
        "/fonts/inter_600.woff2" => responder.respond(static_asset(FONT_INTER_600, "font/woff2")),
        "/fonts/inter_700.woff2" => responder.respond(static_asset(FONT_INTER_700, "font/woff2")),
        "/fonts/rajdhani_600.woff2" => responder.respond(static_asset(FONT_RAJDHANI_600, "font/woff2")),
        "/fonts/rajdhani_700.woff2" => responder.respond(static_asset(FONT_RAJDHANI_700, "font/woff2")),
        "/fonts/jetbrains_mono_500.woff2" => responder.respond(static_asset(FONT_MONO_500, "font/woff2")),
        "/fonts/jetbrains_mono_700.woff2" => responder.respond(static_asset(FONT_MONO_700, "font/woff2")),
        "/img" => pool.handle_img_request(req.uri().query(), responder),
        _ => responder.respond(not_found_response()),
    }
}

fn static_asset(bytes: &[u8], content_type: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::OK)
        .header(CONTENT_TYPE, content_type)
        .header(CACHE_CONTROL, "no-cache")
        .header("X-Content-Type-Options", "nosniff")
        .header(
            "Content-Security-Policy",
            "default-src 'self'; img-src 'self' data: blob:; font-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; object-src 'none'; base-uri 'none'",
        )
        .body(bytes.to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

struct UiController {
    settings: AppSettings,
    page_ready: bool,
    last_pushed_json: Option<String>,
    applied_always_on_top: bool,
    minimized_match_id: Option<String>,
    worker: WorkerHandle,
}

impl UiController {
    fn handle_alerts_and_visibility(
        &mut self,
        window: &tao::window::Window,
        webview: &wry::WebView,
        tray: &TrayHandle,
    ) {
        let (is_authed, alerts, core_match_id, val_wake) = {
            let mut guard = self.worker.shared.lock().unwrap_or_else(|e| e.into_inner());
            let wake = std::mem::take(&mut guard.valorant_launch_wake);
            let authed = guard.auth_state.authenticated
                && !matches!(guard.state, AppState::AuthRequired(_));
            let drained: Vec<WorkerAlert> = if authed {
                guard.pending_alerts.drain(..).collect()
            } else {
                guard.pending_alerts.clear();
                Vec::new()
            };
            let cm = if authed
                && let AppState::Match(ref vm) = guard.state
                && vm.phase_kind == MatchPhaseKind::LiveMatch
                && vm.mode_kind != GameModeKind::ShootingRange
            {
                Some(vm.match_id.clone())
            } else {
                None
            };
            (authed, drained, cm, wake)
        };

        if val_wake && self.settings.auto_launch_valorant && !window.is_visible() {
            window.set_visible(true);
            window.set_minimized(false);
            win_bounds::restore_and_focus_window(window);
            window.set_focus();
            #[cfg(target_os = "windows")]
            {
                let _ = webview.set_memory_usage_level(MemoryUsageLevel::Normal);
            }
            self.push_if_ready(window, webview);
        }

        for alert in alerts {
            if !is_authed || !self.settings.alerts_enabled {
                continue;
            }
            let sound = self.settings.sound_alerts;
            match alert {
                WorkerAlert::MatchFound {
                    map_name,
                    queue_name,
                    side_label,
                    ..
                } => {
                    tray.show_toast(
                        &format!("Match Found: {map_name}"),
                        &format!("{queue_name} • Starting on {side_label}"),
                        sound,
                    );
                    if !window.is_visible() {
                        window.set_visible(true);
                        window.set_minimized(false);
                        window.set_focus();
                        #[cfg(target_os = "windows")]
                        {
                            let _ = webview.set_memory_usage_level(MemoryUsageLevel::Normal);
                        }
                    }
                }
                WorkerAlert::DodgeDetected {
                    map_name,
                    queue_name,
                    ..
                } => {
                    tray.show_toast(
                        "Lobby Dodged",
                        &format!("{map_name} ({queue_name}) returned to queue."),
                        sound,
                    );
                }
            }
        }

        if self.settings.auto_minimize_ingame
            && let Some(mid) = core_match_id
            && self.minimized_match_id.as_deref() != Some(&mid)
        {
            self.minimized_match_id = Some(mid);
            if self.settings.minimize_to_tray {
                window.set_visible(false);
            } else {
                window.set_minimized(true);
            }
            #[cfg(target_os = "windows")]
            {
                let _ = webview.set_memory_usage_level(MemoryUsageLevel::Low);
            }
        }
    }

    fn handle_ipc(
        &mut self,
        cmd: IpcCmd,
        window: &tao::window::Window,
        webview: &wry::WebView,
    ) {
        match cmd {
            IpcCmd::Ready => {
                self.page_ready = true;
                self.last_pushed_json = None;
                self.push_if_ready(window, webview);
            }
            IpcCmd::UpdateSettings { settings } => {
                self.apply_settings(settings, window, webview);
            }
            IpcCmd::SwapSides => {
                let mut next = self.settings.clone();
                next.swap_sides = !next.swap_sides;
                self.apply_settings(next, window, webview);
            }
            IpcCmd::RefreshAssets => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::RefreshAssets);
            }
            IpcCmd::PollNow => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::PollNow);
            }
            IpcCmd::DumpDiagnostics => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::DumpDiagnostics);
            }
            IpcCmd::DismissDodge => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::DismissDodge);
            }
            IpcCmd::CheckUpdate => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::CheckUpdate);
            }
            IpcCmd::InstallUpdate => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::InstallUpdate);
            }
            IpcCmd::Login {
                api_url,
                email,
                secret_or_key,
            } => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::LoginWithServer {
                    api_url,
                    email,
                    secret_or_key,
                });
            }
            IpcCmd::ActivateToken { api_url, raw_token } => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::ActivateToken {
                    api_url,
                    raw_token,
                });
            }
            IpcCmd::Logout => {
                let _ = self.worker.cmd_tx.send(WorkerCmd::Logout);
            }
            IpcCmd::OpenCheckout { url } => {
                let target = url
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(DEFAULT_WEB_URL);
                open_external_url(target);
            }
            IpcCmd::DragWindow => {
                let _ = window.drag_window();
            }
            IpcCmd::MinimizeWindow => {
                window.set_minimized(true);
            }
            IpcCmd::MaximizeWindow => {
                window.set_maximized(!window.is_maximized());
                self.sync_always_on_top(window);
                self.last_pushed_json = None;
                self.push_if_ready(window, webview);
            }
            IpcCmd::HideToTray | IpcCmd::QuitApp => {}
        }
    }

    fn sync_always_on_top(&mut self, window: &tao::window::Window) {
        let want = self.settings.always_on_top && !window.is_maximized();
        if want != self.applied_always_on_top {
            self.applied_always_on_top = want;
            window.set_always_on_top(want);
        }
    }

    fn apply_settings(
        &mut self,
        next: AppSettings,
        window: &tao::window::Window,
        webview: &wry::WebView,
    ) {
        self.settings = next.clone();
        save_settings(&self.settings);
        crate::autostart::sync_valorant_autolaunch(self.settings.auto_launch_valorant);
        self.sync_always_on_top(window);
        let _ = self
            .worker
            .cmd_tx
            .send(WorkerCmd::UpdateSettings(next));
        self.last_pushed_json = None;
        self.push_if_ready(window, webview);
    }

    fn push_if_ready(&mut self, window: &tao::window::Window, webview: &wry::WebView) {
        if !self.page_ready || !window.is_visible() || window.is_minimized() {
            return;
        }
        let snap: SharedSnapshot = {
            let guard = self.worker.shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.clone()
        };

        let dto = build_ui_snapshot(&snap.state, &snap, &self.settings, window.is_maximized());
        if let Ok(json) = serde_json::to_string(&dto) {
            if self.last_pushed_json.as_ref() == Some(&json) {
                return;
            }
            self.last_pushed_json = Some(json.clone());
            let _ = webview.evaluate_script(&format!("window.__applyState({json});"));
        }
    }
}

#[derive(Serialize)]
struct UiSnapshotDto {
    state_kind: &'static str,
    client_phase: ClientPhase,
    boot: BootProgress,
    window_maximized: bool,
    banner_title: String,
    detail: String,
    settings: AppSettings,
    status: StatusDto,
    career: Option<CareerDto>,
    match_view: Option<MatchDto>,
    map_meta: Vec<MapMetaDto>,
    auth: AuthStateView,
    updater: UpdateStateView,
}

#[derive(Serialize)]
struct StatusDto {
    assets_ready: bool,
    asset_status: String,
    meta_status: String,
    mmr_status: String,
    diag_status: Option<String>,
    active_season_short: Option<String>,
}

#[derive(Serialize)]
struct MapAgentMetaDto {
    agent_id: String,
    agent_name: String,
    role: String,
    agent_img: Option<String>,
    pick_pct: Option<f32>,
    meta_score: u32,
    note: String,
}

#[derive(Serialize)]
struct MapMetaDto {
    map_id: String,
    map_name: String,
    splash_img: Option<String>,
    list_img: Option<String>,
    source_tag: String,
    top_agents: Vec<MapAgentMetaDto>,
}

#[derive(Serialize)]
struct PartyMemberDto {
    puuid: String,
    name: Option<String>,
    tag: Option<String>,
    level: Option<u32>,
    rank_tier: u32,
    rank_name: String,
    rank_img: Option<String>,
    is_ready: bool,
    is_owner: bool,
    is_me: bool,
}

#[derive(Serialize)]
struct WalletDto {
    vp: u32,
    vp_img: Option<String>,
    radianite: u32,
    rp_img: Option<String>,
    kingdom_credits: u32,
    kc_img: Option<String>,
}

#[derive(Serialize)]
struct DailyOfferDto {
    offer_id: String,
    weapon_name: String,
    skin_name: String,
    skin_uuid: Option<String>,
    icon_img: Option<String>,
    vp_cost: u32,
    rarity_name: Option<String>,
    rarity_color_hex: Option<String>,
}

#[derive(Serialize)]
struct NightMarketOfferDto {
    offer_id: String,
    weapon_name: String,
    skin_name: String,
    skin_uuid: Option<String>,
    icon_img: Option<String>,
    base_vp: u32,
    discount_pct: u32,
    discount_vp: u32,
    rarity_name: Option<String>,
    rarity_color_hex: Option<String>,
}

#[derive(Serialize)]
struct AgentMasteryDto {
    agent_id: String,
    agent_name: String,
    agent_img: Option<String>,
    games: u32,
    wins: u32,
    avg_acs: u32,
    avg_kd: f32,
}

#[derive(Serialize)]
struct RoundDetailDto {
    round_num: u32,
    ally_won: bool,
    result_code: String,
    plant_site: Option<String>,
    ally_buy_tier: String,
    enemy_buy_tier: String,
    ally_loadout_val: u32,
    enemy_loadout_val: u32,
    my_kills: u32,
    my_died: bool,
    my_weapon_name: Option<String>,
    my_weapon_img: Option<String>,
}

#[derive(Serialize)]
struct KillPinDto {
    round_num: u32,
    killer_name: String,
    killer_is_ally: bool,
    killer_is_me: bool,
    killer_agent_img: Option<String>,
    victim_name: String,
    victim_is_ally: bool,
    victim_is_me: bool,
    killer_uv: Option<[f32; 2]>,
    victim_uv: [f32; 2],
    killer_callout: Option<String>,
    victim_callout: Option<String>,
    round_time_secs: Option<u32>,
    weapon_name: String,
    is_first_blood: bool,
}

#[derive(Serialize)]
struct PostMatchPlayerDto {
    puuid: String,
    is_me: bool,
    name: String,
    tag: String,
    agent_name: Option<String>,
    agent_img: Option<String>,
    rank_tier: u32,
    rank_color_hex: Option<String>,
    rank_img: Option<String>,
    acs: u32,
    kills: u32,
    deaths: u32,
    assists: u32,
    hs_pct: u32,
    first_bloods: u32,
    adr: u32,
    kast_pct: u32,
    multikills: u32,
    best_multikill: u8,
    clutches: u32,
}

#[derive(Serialize)]
struct PostMatchScoreboardDto {
    ally_rounds: i32,
    enemy_rounds: i32,
    map_radar_img: Option<String>,
    allies: Vec<PostMatchPlayerDto>,
    enemies: Vec<PostMatchPlayerDto>,
    rounds: Vec<RoundDetailDto>,
    kill_pins: Vec<KillPinDto>,
}

#[derive(Serialize)]
struct RecentMatchDto {
    match_id: String,
    map_name: String,
    map_list_img: Option<String>,
    queue_name: String,
    agent_img: Option<String>,
    rank_after: String,
    rr_after: i32,
    rr_delta: i32,
    perf_bonus: i32,
    rank_img: Option<String>,
    score_text: Option<String>,
    kda_text: Option<String>,
    acs: Option<u32>,
    hs_pct: Option<u32>,
    won: Option<bool>,
    scoreboard: Option<PostMatchScoreboardDto>,
}

#[derive(Serialize)]
struct CareerDto {
    my_name: Option<String>,
    my_tag: Option<String>,
    my_level: Option<u32>,
    my_card_wide_img: Option<String>,
    my_title: Option<String>,
    current_tier: u32,
    current_rank_name: String,
    current_rank_color_hex: Option<String>,
    current_rank_img: Option<String>,
    current_rr: Option<i32>,
    peak_rank_name: String,
    peak_rank_img: Option<String>,
    games: Option<u32>,
    wins: Option<u32>,
    win_rate: Option<u32>,
    leaderboard: Option<u32>,
    party_state: String,
    party_queue_name: String,
    party_members: Vec<PartyMemberDto>,
    recent_matches: Vec<RecentMatchDto>,
    form: Option<CareerFormSummary>,
    pings: Vec<ServerPingView>,
    wallet: Option<WalletDto>,
    daily_store: Vec<DailyOfferDto>,
    store_remaining_secs: Option<u64>,
    night_market: Vec<NightMarketOfferDto>,
    night_market_remaining_secs: Option<u64>,
    session: Option<SessionSummaryView>,
    top_agents: Vec<AgentMasteryDto>,
    last_dodge: Option<DodgeEvent>,
    dodge_history: Vec<DodgeEvent>,
}

#[derive(Serialize)]
struct RankDto {
    tier: u32,
    name: String,
    ranked: bool,
    leaderboard: Option<u32>,
    color_hex: Option<String>,
    icon_img: Option<String>,
}

#[derive(Serialize)]
struct ExtendedDto {
    rr: Option<i32>,
    peak_name: String,
    peak_img: Option<String>,
    peak_gap: Option<u32>,
    games: Option<u32>,
    wins: Option<u32>,
    win_rate: Option<u32>,
}

#[derive(Serialize)]
struct WeaponDto {
    weapon_uuid: String,
    weapon_name: String,
    category: String,
    skin_name: String,
    short_skin_name: String,
    icon_img: Option<String>,
    is_default: bool,
    is_key_inline: bool,
    rarity_name: Option<String>,
    rarity_color_hex: Option<String>,
}

#[derive(Serialize)]
struct PlayerDto {
    puuid: String,
    is_me: bool,
    is_captain: bool,
    name: Option<String>,
    tag: Option<String>,
    name_hidden: bool,
    level: Option<u32>,
    agent_name: Option<String>,
    agent_img: Option<String>,
    agent_role: Option<String>,
    agent_role_img: Option<String>,
    card_wide_img: Option<String>,
    card_small_img: Option<String>,
    player_title: Option<String>,
    lock_state: LockState,
    rank: RankDto,
    party: Option<String>,
    extended: Option<ExtendedDto>,
    win_streak: Option<u32>,
    threats: Vec<ThreatBadge>,
    encounter: Option<EncounterSummary>,
    loadout: Vec<WeaponDto>,
}

#[derive(Serialize)]
struct CompSuggestionDto {
    agent_id: String,
    agent_name: String,
    agent_img: Option<String>,
    role: String,
    reason: String,
}

#[derive(Serialize)]
struct MatchDto {
    phase_kind: MatchPhaseKind,
    mode_kind: GameModeKind,
    match_id: String,
    map_id: String,
    map_name: String,
    map_splash_img: Option<String>,
    map_radar_img: Option<String>,
    queue_name: String,
    is_ranked: bool,
    ally_team_id: Option<String>,
    enemy_team_id: Option<String>,
    ally_side_label: String,
    enemy_side_label: String,
    seconds_left: Option<u64>,
    server_pod_id: Option<String>,
    server_city: Option<String>,
    live_score: Option<LiveScoreInfo>,
    allies: Vec<PlayerDto>,
    enemies: Vec<PlayerDto>,
    ally_summary: TeamSummary,
    enemy_summary: TeamSummary,
    comp_suggestions: Vec<CompSuggestionDto>,
    is_demo: bool,
}

fn proxy_img(url: Option<&str>, w: u32, h: u32) -> Option<String> {
    url.filter(|s| !s.is_empty())
        .map(|u| format!("/img?u={}&w={w}&h={h}", percent_encode_query(u)))
}

fn resolve_agent_icon_url(assets: &AssetIndex, id: Option<&str>) -> Option<String> {
    let raw = id?.trim();
    if raw.is_empty() {
        return None;
    }
    let low = raw.to_ascii_lowercase();
    if let Some(u) = assets.agents.get(&low).and_then(|a| a.icon_url.clone()) {
        return Some(u);
    }
    if low.len() == 36 && low.chars().filter(|c| *c == '-').count() == 4 {
        return Some(format!(
            "https://media.valorant-api.com/agents/{low}/displayicon.png"
        ));
    }
    None
}

fn resolve_tier_icon_url(assets: &AssetIndex, tier: u32, large: bool) -> Option<String> {
    if let Some(t) = assets.tiers.get(&tier) {
        if large {
            if let Some(u) = t.icon_large.as_ref().or(t.icon_small.as_ref()) {
                return Some(u.clone());
            }
        } else if let Some(u) = t.icon_small.as_ref().or(t.icon_large.as_ref()) {
            return Some(u.clone());
        }
    }
    if (3..=27).contains(&tier) {
        let kind = if large { "largeicon.png" } else { "smallicon.png" };
        return Some(format!(
            "https://media.valorant-api.com/competitivetiers/03621f52-342b-cf4e-4f86-9350a49c6d04/{tier}/{kind}"
        ));
    }
    None
}

fn build_map_meta_dtos(snap: &SharedSnapshot) -> Vec<MapMetaDto> {
    crate::meta::build_map_meta_catalog(&snap.assets, snap.meta_index.as_ref())
        .into_iter()
        .map(|m| MapMetaDto {
            map_id: m.map_id,
            map_name: m.map_name,
            splash_img: proxy_img(m.splash_url.as_deref(), 520, 180),
            list_img: proxy_img(m.list_url.as_deref(), 320, 72),
            source_tag: m.source_tag,
            top_agents: m
                .top_agents
                .into_iter()
                .map(|a| MapAgentMetaDto {
                    agent_id: a.agent_id,
                    agent_name: a.agent_name,
                    role: a.role,
                    agent_img: proxy_img(a.agent_img_url.as_deref(), 48, 48),
                    pick_pct: a.pick_pct,
                    meta_score: a.meta_score,
                    note: a.note,
                })
                .collect(),
        })
        .collect()
}

fn build_ui_snapshot(
    state: &AppState,
    snap: &SharedSnapshot,
    settings: &AppSettings,
    window_maximized: bool,
) -> UiSnapshotDto {
    let assets = &snap.assets;
    let status = StatusDto {
        assets_ready: snap.assets_ready,
        asset_status: snap.asset_status.clone(),
        meta_status: snap.meta_status.clone(),
        mmr_status: snap.mmr_status.clone(),
        diag_status: snap.diag_status.clone(),
        active_season_short: assets
            .active_season_id
            .as_deref()
            .map(|s| s.chars().take(8).collect()),
    };

    let (state_kind, banner_title, detail, career, match_view, hide_catalog) = match state {
        AppState::AuthRequired(msg) => (
            "AUTH_REQUIRED",
            "SUBSCRIPTION REQUIRED".to_string(),
            msg.clone(),
            None,
            None,
            true,
        ),
        AppState::Waiting(msg) => (
            "WAITING",
            match snap.client_phase {
                ClientPhase::NoClient => "RIOT CLIENT OFFLINE",
                ClientPhase::ClientReady => "CLIENT READY // AWAITING VALORANT",
                ClientPhase::InGame => "IN GAME",
            }
            .to_string(),
            msg.clone(),
            None,
            None,
            false,
        ),
        AppState::Transitioning(msg) => (
            "TRANSITIONING",
            "MAP LOADING".to_string(),
            msg.clone(),
            None,
            None,
            false,
        ),
        AppState::Error(msg) => (
            "ERROR",
            "CONNECTION ISSUE".to_string(),
            msg.clone(),
            None,
            None,
            false,
        ),
        AppState::Menu(hub) => (
            "MENU",
            "CAREER HUB".to_string(),
            String::new(),
            Some(convert_career_dto(hub, assets)),
            None,
            false,
        ),
        AppState::Match(vm) => (
            "MATCH",
            vm.map_name.to_uppercase(),
            String::new(),
            None,
            Some(convert_match_dto(vm, assets)),
            false,
        ),
    };

    UiSnapshotDto {
        state_kind,
        client_phase: snap.client_phase,
        boot: snap.boot.clone(),
        window_maximized,
        banner_title,
        detail,
        settings: settings.clone(),
        status,
        career,
        match_view,
        map_meta: if hide_catalog {
            Vec::new()
        } else {
            build_map_meta_dtos(snap)
        },
        auth: snap.auth_state.clone(),
        updater: snap.update_state.clone(),
    }
}

fn convert_career_dto(hub: &CareerHubView, assets: &AssetIndex) -> CareerDto {
    let cur_rank_url = resolve_tier_icon_url(assets, hub.current_tier, true);
    let peak_rank_url = resolve_tier_icon_url(assets, hub.peak_tier, false);

    let party_members = hub
        .party_members
        .iter()
        .map(|pm| {
            let rk_url = resolve_tier_icon_url(assets, pm.rank_tier, false);
            PartyMemberDto {
                puuid: pm.puuid.clone(),
                name: pm.name.clone(),
                tag: pm.tag.clone(),
                level: pm.level,
                rank_tier: pm.rank_tier,
                rank_name: pm.rank_name.clone(),
                rank_img: proxy_img(rk_url.as_deref(), 32, 32),
                is_ready: pm.is_ready,
                is_owner: pm.is_owner,
                is_me: pm.is_me,
            }
        })
        .collect();

    let convert_recent = |m: &RecentMatchView| -> RecentMatchDto {
        let ag_url = resolve_agent_icon_url(assets, m.agent_id.as_deref());
        let map_url = assets
            .maps
            .get(&m.map_id)
            .and_then(|x| x.list_icon_url.as_deref());
        let rk_url = resolve_tier_icon_url(assets, m.tier_after, false);

        let scoreboard = m.scoreboard.as_ref().map(|sb| {
            let conv_players = |list: &[crate::models::PostMatchPlayerStat]| -> Vec<PostMatchPlayerDto> {
                list.iter()
                    .map(|p| {
                        let aurl = resolve_agent_icon_url(assets, p.agent_id.as_deref());
                        let rurl = resolve_tier_icon_url(assets, p.rank_tier, false);
                        PostMatchPlayerDto {
                            puuid: p.puuid.clone(),
                            is_me: p.is_me,
                            name: p.name.clone(),
                            tag: p.tag.clone(),
                            agent_name: p.agent_name.clone(),
                            agent_img: proxy_img(aurl.as_deref(), 44, 44),
                            rank_tier: p.rank_tier,
                            rank_color_hex: p.rank_color_hex.clone(),
                            rank_img: proxy_img(rurl.as_deref(), 36, 36),
                            acs: p.acs,
                            kills: p.kills,
                            deaths: p.deaths,
                            assists: p.assists,
                            hs_pct: p.hs_pct,
                            first_bloods: p.first_bloods,
                            adr: p.adr,
                            kast_pct: p.kast_pct,
                            multikills: p.multikills,
                            best_multikill: p.best_multikill,
                            clutches: p.clutches,
                        }
                    })
                    .collect()
            };
            let rounds = sb
                .rounds
                .iter()
                .map(|r| RoundDetailDto {
                    round_num: r.round_num,
                    ally_won: r.ally_won,
                    result_code: r.result_code.clone(),
                    plant_site: r.plant_site.clone(),
                    ally_buy_tier: r.ally_buy_tier.clone(),
                    enemy_buy_tier: r.enemy_buy_tier.clone(),
                    ally_loadout_val: r.ally_loadout_val,
                    enemy_loadout_val: r.enemy_loadout_val,
                    my_kills: r.my_kills,
                    my_died: r.my_died,
                    my_weapon_name: r.my_weapon_name.clone(),
                    my_weapon_img: proxy_img(r.my_weapon_icon_url.as_deref(), 160, 48),
                })
                .collect();
            let kill_pins = sb
                .kill_pins
                .iter()
                .map(|kp| {
                    let aurl = resolve_agent_icon_url(assets, kp.killer_agent_id.as_deref());
                    KillPinDto {
                        round_num: kp.round_num,
                        killer_name: kp.killer_name.clone(),
                        killer_is_ally: kp.killer_is_ally,
                        killer_is_me: kp.killer_is_me,
                        killer_agent_img: proxy_img(aurl.as_deref(), 32, 32),
                        victim_name: kp.victim_name.clone(),
                        victim_is_ally: kp.victim_is_ally,
                        victim_is_me: kp.victim_is_me,
                        killer_uv: kp.killer_uv,
                        victim_uv: kp.victim_uv,
                        killer_callout: kp.killer_callout.clone(),
                        victim_callout: kp.victim_callout.clone(),
                        round_time_secs: kp.round_time_secs,
                        weapon_name: kp.weapon_name.clone(),
                        is_first_blood: kp.is_first_blood,
                    }
                })
                .collect();
            let radar_url = assets
                .maps
                .get(&m.map_id)
                .and_then(|ma| ma.display_icon_url.as_deref());
            PostMatchScoreboardDto {
                ally_rounds: sb.ally_rounds,
                enemy_rounds: sb.enemy_rounds,
                map_radar_img: proxy_img(radar_url, 560, 560),
                allies: conv_players(&sb.allies),
                enemies: conv_players(&sb.enemies),
                rounds,
                kill_pins,
            }
        });

        RecentMatchDto {
            match_id: m.match_id.clone(),
            map_name: m.map_name.clone(),
            map_list_img: proxy_img(map_url, 220, 56),
            queue_name: m.queue_name.clone(),
            agent_img: proxy_img(ag_url.as_deref(), 64, 64),
            rank_after: m.rank_after.clone(),
            rr_after: m.rr_after,
            rr_delta: m.rr_delta,
            perf_bonus: m.perf_bonus,
            rank_img: proxy_img(rk_url.as_deref(), 48, 48),
            score_text: m.score_text.clone(),
            kda_text: m.kda_text.clone(),
            acs: m.acs,
            hs_pct: m.hs_pct,
            won: m.won,
            scoreboard,
        }
    };

    CareerDto {
        my_name: hub.my_name.clone(),
        my_tag: hub.my_tag.clone(),
        my_level: hub.my_level,
        my_card_wide_img: proxy_img(hub.my_card_wide_url.as_deref(), 420, 120),
        my_title: hub.my_title.clone(),
        current_tier: hub.current_tier,
        current_rank_name: hub.current_rank_name.clone(),
        current_rank_color_hex: hub.current_rank_color_hex.clone(),
        current_rank_img: proxy_img(cur_rank_url.as_deref(), 96, 96),
        current_rr: hub.current_rr,
        peak_rank_name: hub.peak_rank_name.clone(),
        peak_rank_img: proxy_img(peak_rank_url.as_deref(), 40, 40),
        games: hub.games,
        wins: hub.wins,
        win_rate: hub.win_rate,
        leaderboard: hub.leaderboard,
        party_state: hub.party_state.clone(),
        party_queue_name: hub.party_queue_name.clone(),
        party_members,
        recent_matches: hub.recent_matches.iter().map(convert_recent).collect(),
        form: hub.form.clone(),
        pings: hub.pings.clone(),
        wallet: hub.wallet.as_ref().map(|w| WalletDto {
            vp: w.vp,
            vp_img: proxy_img(w.vp_icon_url.as_deref(), 32, 32),
            radianite: w.radianite,
            rp_img: proxy_img(w.rp_icon_url.as_deref(), 32, 32),
            kingdom_credits: w.kingdom_credits,
            kc_img: proxy_img(w.kc_icon_url.as_deref(), 32, 32),
        }),
        daily_store: hub
            .daily_store
            .iter()
            .map(|o| DailyOfferDto {
                offer_id: o.offer_id.clone(),
                weapon_name: o.weapon_name.clone(),
                skin_name: o.skin_name.clone(),
                skin_uuid: o.skin_uuid.clone(),
                icon_img: proxy_img(o.icon_url.as_deref(), 240, 80),
                vp_cost: o.vp_cost,
                rarity_name: o.rarity_name.clone(),
                rarity_color_hex: o.rarity_color_hex.clone(),
            })
            .collect(),
        store_remaining_secs: hub.store_remaining_secs,
        night_market: hub
            .night_market
            .iter()
            .map(|o| NightMarketOfferDto {
                offer_id: o.offer_id.clone(),
                weapon_name: o.weapon_name.clone(),
                skin_name: o.skin_name.clone(),
                skin_uuid: o.skin_uuid.clone(),
                icon_img: proxy_img(o.icon_url.as_deref(), 240, 80),
                base_vp: o.base_vp,
                discount_pct: o.discount_pct,
                discount_vp: o.discount_vp,
                rarity_name: o.rarity_name.clone(),
                rarity_color_hex: o.rarity_color_hex.clone(),
            })
            .collect(),
        night_market_remaining_secs: hub.night_market_remaining_secs,
        session: hub.session.clone(),
        top_agents: hub
            .top_agents
            .iter()
            .map(|ag| {
                let aurl = resolve_agent_icon_url(assets, Some(&ag.agent_id));
                AgentMasteryDto {
                    agent_id: ag.agent_id.clone(),
                    agent_name: ag.agent_name.clone(),
                    agent_img: proxy_img(aurl.as_deref(), 48, 48),
                    games: ag.games,
                    wins: ag.wins,
                    avg_acs: ag.avg_acs,
                    avg_kd: ag.avg_kd,
                }
            })
            .collect(),
        last_dodge: hub.last_dodge.clone(),
        dodge_history: hub.dodge_history.clone(),
    }
}

fn convert_match_dto(vm: &MatchViewModel, assets: &AssetIndex) -> MatchDto {
    let splash_url = vm.map_splash_url.as_deref().or_else(|| {
        assets
            .maps
            .get(&vm.map_id)
            .and_then(|m| m.splash_url.as_deref().or(m.list_icon_url.as_deref()))
    });
    let radar_url = assets
        .maps
        .get(&vm.map_id)
        .and_then(|m| m.display_icon_url.as_deref());

    let conv_player = |p: &PlayerRowView| -> PlayerDto {
        let ag_url = resolve_agent_icon_url(assets, p.agent_id.as_deref());
        let rk_url = resolve_tier_icon_url(assets, p.rank.tier, false);

        let extended = p.extended.as_ref().map(|e| {
            let pk_url = if e.peak_tier >= 3 {
                resolve_tier_icon_url(assets, e.peak_tier, false)
            } else {
                None
            };
            ExtendedDto {
                rr: e.rr,
                peak_name: e.peak_name.clone(),
                peak_img: proxy_img(pk_url.as_deref(), 40, 40),
                peak_gap: e.peak_gap(p.rank.tier),
                games: e.games,
                wins: e.wins,
                win_rate: e.win_rate,
            }
        });

        let conv_weapon = |w: &EquippedWeapon| -> WeaponDto {
            WeaponDto {
                weapon_uuid: w.weapon_uuid.clone(),
                weapon_name: w.weapon_name.clone(),
                category: w.category.clone(),
                skin_name: w.skin_name.clone(),
                short_skin_name: w.short_skin_name.clone(),
                icon_img: proxy_img(w.icon_url.as_deref(), 220, 72),
                is_default: w.is_default,
                is_key_inline: w.is_key_inline,
                rarity_name: w.rarity_name.clone(),
                rarity_color_hex: w.rarity_color_hex.clone(),
            }
        };

        PlayerDto {
            puuid: p.puuid.clone(),
            is_me: p.is_me,
            is_captain: p.is_captain,
            name: p.name.clone(),
            tag: p.tag.clone(),
            name_hidden: p.name_hidden,
            level: p.level,
            agent_name: p.agent_name.clone(),
            agent_img: proxy_img(ag_url.as_deref(), 96, 96),
            agent_role: p.agent_role.clone(),
            agent_role_img: proxy_img(p.agent_role_icon_url.as_deref(), 32, 32),
            card_wide_img: proxy_img(p.card_wide_url.as_deref(), 420, 120),
            card_small_img: proxy_img(p.card_small_url.as_deref(), 160, 160),
            player_title: p.player_title.clone(),
            lock_state: p.lock_state,
            rank: RankDto {
                tier: p.rank.tier,
                name: p.rank.name.clone(),
                ranked: p.rank.ranked,
                leaderboard: p.rank.leaderboard,
                color_hex: p.rank.color_hex.clone(),
                icon_img: proxy_img(rk_url.as_deref(), 64, 64),
            },
            party: p.party.clone(),
            extended,
            win_streak: p.win_streak,
            threats: p.threats.clone(),
            encounter: p.encounter.clone(),
            loadout: p.loadout.iter().map(conv_weapon).collect(),
        }
    };

    let comp_suggestions = vm
        .comp_suggestions
        .iter()
        .map(|s| {
            let aurl = resolve_agent_icon_url(assets, Some(&s.agent_id));
            CompSuggestionDto {
                agent_id: s.agent_id.clone(),
                agent_name: s.agent_name.clone(),
                agent_img: proxy_img(aurl.as_deref(), 44, 44),
                role: s.role.clone(),
                reason: s.reason.clone(),
            }
        })
        .collect();

    MatchDto {
        phase_kind: vm.phase_kind,
        mode_kind: vm.mode_kind,
        match_id: vm.match_id.clone(),
        map_id: vm.map_id.clone(),
        map_name: vm.map_name.clone(),
        map_splash_img: proxy_img(splash_url, 1280, 360),
        map_radar_img: proxy_img(radar_url, 560, 560),
        queue_name: vm.queue_name.clone(),
        is_ranked: vm.is_ranked,
        ally_team_id: vm.ally_team_id.clone(),
        enemy_team_id: vm.enemy_team_id.clone(),
        ally_side_label: vm.ally_side_label.clone(),
        enemy_side_label: vm.enemy_side_label.clone(),
        seconds_left: vm.current_seconds_left(),
        server_pod_id: vm.server_pod_id.clone(),
        server_city: vm.server_city.clone(),
        live_score: vm.live_score.clone(),
        allies: vm.allies.iter().map(conv_player).collect(),
        enemies: vm.enemies.iter().map(conv_player).collect(),
        ally_summary: vm.ally_summary.clone(),
        enemy_summary: vm.enemy_summary.clone(),
        comp_suggestions,
        is_demo: vm.is_demo,
    }
}

fn percent_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Ok(h1), Ok(h2)) = (
                std::str::from_utf8(&bytes[i + 1..i + 2]).map(|s| u8::from_str_radix(s, 16)),
                std::str::from_utf8(&bytes[i + 2..i + 3]).map(|s| u8::from_str_radix(s, 16)),
            )
            && let (Ok(a), Ok(b)) = (h1, h2)
        {
            out.push((a << 4) | b);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsers::{demo_career_view, demo_match_view};

    #[test]
    fn test_img_proxy_roundtrip_and_dto() {
        let raw = "https://media.valorant-api.com/weapons/ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a/displayicon.png";
        let encoded = percent_encode_query(raw);
        assert_eq!(percent_decode(&encoded), raw);
        let url = proxy_img(Some(raw), 220, 72).unwrap();
        assert!(url.starts_with("/img?u=https%3A%2F%2F"));
        assert!(url.ends_with("&w=220&h=72"));

        let assets = AssetIndex::default();
        let demo_m = demo_match_view(&assets, MatchPhaseKind::LiveMatch, false, true, true);
        let dto = convert_match_dto(&demo_m, &assets);
        assert_eq!(dto.mode_kind, GameModeKind::TacticalBomb);
        assert_eq!(dto.allies.len(), 5);
        assert_eq!(dto.allies[0].loadout.len(), 21);
        assert!(dto.allies[3].agent_name.as_deref() == Some("Sova"));

        let snap = SharedSnapshot {
            assets: Arc::new(assets),
            assets_ready: true,
            lockfile_present: true,
            ..Default::default()
        };
        let settings = AppSettings::default();
        for state in [
            AppState::AuthRequired("License required".into()),
            AppState::Waiting("Ready".into()),
            AppState::Menu(Box::new(demo_career_view(&snap.assets))),
            AppState::Match(Box::new(demo_match_view(
                &snap.assets,
                MatchPhaseKind::Pregame,
                false,
                true,
                true,
            ))),
            AppState::Match(Box::new(demo_m)),
        ] {
            let ui_dto = build_ui_snapshot(&state, &snap, &settings, false);
            let json = serde_json::to_string(&ui_dto).expect("serialize UiSnapshotDto");
            assert!(json.contains("\"auth\""));
            assert!(!json.contains("\"coach\""));
            assert!(json.contains("\"updater\""));
            assert!(!json.is_empty());
        }
        assert!(is_allowed_valorant_asset_url("https://media.valorant-api.com/agents/x/icon.png"));
        assert!(!is_allowed_valorant_asset_url("https://media.valorant-api.com/@evil.com/x.png"));
        assert!(!is_allowed_valorant_asset_url("file:///c:/windows/win.ini"));
    }
}
