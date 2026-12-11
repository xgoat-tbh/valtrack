#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[path = "../autostart.rs"]
mod autostart;
#[path = "../updater.rs"]
mod updater;

use serde_json::{Map, Value};
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    COLOR_WINDOW, DEFAULT_GUI_FONT, DeleteObject, GetStockObject, HFONT,
};
use windows_sys::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegSetValueExW,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, ES_AUTOHSCROLL,
    ES_PASSWORD, GWLP_USERDATA, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowTextW,
    IsDialogMessageW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW, PostMessageW,
    PostQuitMessage, RegisterClassExW, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, SendMessageW,
    SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage, WM_APP, WM_CLOSE,
    WM_COMMAND, WM_CREATE, WM_DESTROY, WM_SETFONT, WNDCLASSEXW, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const IDC_REPO_EDIT: usize = 101;
const IDC_TOKEN_EDIT: usize = 102;
const IDC_INSTALL_BTN: usize = 103;
const IDC_STATUS_LBL: usize = 104;
const IDC_UNINSTALL_BTN: usize = 105;
const MSG_STATUS: u32 = WM_APP + 10;
const MSG_DONE: u32 = WM_APP + 11;
const MSG_UNINSTALL_DONE: u32 = WM_APP + 12;

struct SetupUi {
    repo_edit: HWND,
    token_edit: HWND,
    install_btn: HWND,
    uninstall_btn: HWND,
    status_lbl: HWND,
    status_text: Arc<Mutex<String>>,
    busy: bool,
}

struct SetupInstanceGuard(HANDLE);

impl Drop for SetupInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.0);
                self.0 = std::ptr::null_mut();
            }
        }
    }
}

fn acquire_setup_mutex() -> Option<SetupInstanceGuard> {
    let name = wide("Local\\ValTrack_Setup_SingleInstance_v1");
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            return Some(SetupInstanceGuard(std::ptr::null_mut()));
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(h);
            return None;
        }
        Some(SetupInstanceGuard(h))
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_hwnd_text(hwnd: HWND) -> String {
    unsafe {
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize]).trim().to_string()
    }
}

fn set_hwnd_text(hwnd: HWND, txt: &str) {
    let w = wide(txt);
    unsafe {
        let _ = SetWindowTextW(hwnd, w.as_ptr());
    }
}

fn post_status(hwnd: HWND, shared: &Arc<Mutex<String>>, msg: &str) {
    if let Ok(mut g) = shared.lock() {
        *g = msg.to_string();
    }
    unsafe {
        let _ = PostMessageW(hwnd, MSG_STATUS, 0, 0);
    }
}

fn update_saved_settings(repo: &str, token: &str) {
    let cfg_dir = updater::app_data_dir_fallback();
    let _ = fs::create_dir_all(&cfg_dir);
    let path = cfg_dir.join("settings.json");
    let mut obj = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_else(Map::new);

    obj.insert("update_repo".into(), Value::String(repo.to_string()));
    if !token.trim().is_empty() {
        obj.insert("github_token".into(), Value::String(token.trim().to_string()));
    }
    obj.insert("auto_update_enabled".into(), Value::Bool(true));
    if let Ok(json) = serde_json::to_string_pretty(&Value::Object(obj)) {
        let _ = fs::write(path, json);
    }
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_SHELL_LINK: Guid = Guid {
    data1: 0x00021401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: Guid = Guid {
    data1: 0x000214F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: Guid = Guid {
    data1: 0x0000010B,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[repr(C)]
struct ComPtr {
    vtbl: *const *const c_void,
}

/// Pure Win32 COM shortcut creation (`IShellLinkW` + `IPersistFile`) — zero script/PowerShell spawns.
fn create_shortcut_com(lnk_path: &Path, exe_path: &Path, work_dir: &Path, desc: &str) {
    if let Some(parent) = lnk_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let exe_w = wide(&exe_path.to_string_lossy());
    let dir_w = wide(&work_dir.to_string_lossy());
    let desc_w = wide(desc);
    let lnk_w = wide(&lnk_path.to_string_lossy());

    unsafe {
        let init_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let mut shell_link: *mut ComPtr = std::ptr::null_mut();
        let hr = CoCreateInstance(
            (&CLSID_SHELL_LINK as *const Guid).cast(),
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            (&IID_ISHELL_LINK_W as *const Guid).cast(),
            (&mut shell_link as *mut *mut ComPtr).cast(),
        );
        if hr >= 0 && !shell_link.is_null() {
            let vtbl = (*shell_link).vtbl;
            let set_path: unsafe extern "system" fn(*mut ComPtr, *const u16) -> i32 =
                std::mem::transmute(*vtbl.add(20));
            let set_dir: unsafe extern "system" fn(*mut ComPtr, *const u16) -> i32 =
                std::mem::transmute(*vtbl.add(9));
            let set_desc: unsafe extern "system" fn(*mut ComPtr, *const u16) -> i32 =
                std::mem::transmute(*vtbl.add(7));
            let set_icon: unsafe extern "system" fn(*mut ComPtr, *const u16, i32) -> i32 =
                std::mem::transmute(*vtbl.add(17));
            let query: unsafe extern "system" fn(*mut ComPtr, *const c_void, *mut *mut ComPtr) -> i32 =
                std::mem::transmute(*vtbl.add(0));
            let release: unsafe extern "system" fn(*mut ComPtr) -> u32 =
                std::mem::transmute(*vtbl.add(2));

            let _ = set_path(shell_link, exe_w.as_ptr());
            let _ = set_dir(shell_link, dir_w.as_ptr());
            let _ = set_desc(shell_link, desc_w.as_ptr());
            let _ = set_icon(shell_link, exe_w.as_ptr(), 0);

            let mut persist: *mut ComPtr = std::ptr::null_mut();
            if query(shell_link, (&IID_IPERSIST_FILE as *const Guid).cast(), &mut persist) >= 0
                && !persist.is_null()
            {
                let pv = (*persist).vtbl;
                let save: unsafe extern "system" fn(*mut ComPtr, *const u16, i32) -> i32 =
                    std::mem::transmute(*pv.add(6));
                let prelease: unsafe extern "system" fn(*mut ComPtr) -> u32 =
                    std::mem::transmute(*pv.add(2));
                let _ = save(persist, lnk_w.as_ptr(), 1);
                let _ = prelease(persist);
            }
            let _ = release(shell_link);
        }
        if init_hr >= 0 {
            CoUninitialize();
        }
    }
}

fn register_uninstall_key(
    exe_path: &Path,
    install_dir: &Path,
    uninstaller_exe: &Path,
    version: &str,
) {
    let key_name = wide(autostart::UNINSTALL_SUBKEY);
    unsafe {
        let mut hkey: HKEY = std::ptr::null_mut();
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_name.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if rc != 0 || hkey.is_null() {
            return;
        }
        let set_sz = |name: &str, val: &str| {
            let nw = wide(name);
            let vw = wide(val);
            let _ = RegSetValueExW(
                hkey,
                nw.as_ptr(),
                0,
                REG_SZ,
                vw.as_ptr().cast(),
                (vw.len() * 2) as u32,
            );
        };
        let set_dw = |name: &str, val: u32| {
            let nw = wide(name);
            let _ = RegSetValueExW(
                hkey,
                nw.as_ptr(),
                0,
                REG_DWORD,
                (&val as *const u32).cast(),
                4,
            );
        };

        set_sz("DisplayName", "ValTrack — VALORANT Live Tactical Companion");
        set_sz("Publisher", "xgoat-tbh");
        set_sz("DisplayVersion", version);
        set_sz("DisplayIcon", &exe_path.to_string_lossy());
        set_sz("InstallLocation", &install_dir.to_string_lossy());
        if uninstaller_exe.is_file() {
            set_sz(
                "UninstallString",
                &format!("\"{}\" --uninstall", uninstaller_exe.display()),
            );
        } else if let Ok(self_exe) = std::env::current_exe() {
            set_sz("UninstallString", &format!("\"{}\" --uninstall", self_exe.display()));
        } else {
            set_sz("UninstallString", &format!("\"{}\" --uninstall", exe_path.display()));
        }
        set_dw("NoModify", 1);
        set_dw("NoRepair", 1);
        let _ = RegCloseKey(hkey);
    }
    autostart::register_single_install(exe_path, install_dir, version);
}

fn read_auto_launch_setting() -> bool {
    let path = updater::app_data_dir_fallback().join("settings.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("auto_launch_valorant").and_then(Value::as_bool))
        .unwrap_or(false)
}

fn check_single_install_block() -> Option<String> {
    if let Some(existing) = autostart::find_existing_install() {
        return Some(format!(
            "ValTrack is already installed at {} (detected in {}). Two ValTrack installations are not permitted on one device.",
            existing.exe_path.display(),
            existing.source
        ));
    }
    for (_pid, proc_path) in autostart::find_running_valtrack_processes() {
        if !autostart::is_cargo_dev_binary(&proc_path) {
            return Some(format!(
                "ValTrack is currently active at {}. Only one ValTrack instance/installation is permitted per device.",
                proc_path.display()
            ));
        }
    }
    None
}

fn perform_uninstall() -> Result<(), String> {
    let target_dir = autostart::find_existing_install()
        .map(|e| e.install_dir)
        .unwrap_or_else(updater::install_dir);

    autostart::request_graceful_valtrack_shutdown(Some(&target_dir));

    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let _ = fs::remove_file(PathBuf::from(profile).join("Desktop").join("ValTrack.lnk"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let _ = fs::remove_file(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs")
                .join("ValTrack.lnk"),
        );
    }

    autostart::clear_all_valtrack_registry();

    let cur_exe = std::env::current_exe().ok();
    let self_inside_dir = cur_exe
        .as_ref()
        .is_some_and(|p| p.starts_with(&target_dir));

    if target_dir.exists() {
        if self_inside_dir {
            if let Ok(entries) = fs::read_dir(&target_dir) {
                for ent in entries.flatten() {
                    let p = ent.path();
                    if cur_exe.as_ref().is_some_and(|c| autostart::paths_equal(c, &p)) {
                        continue;
                    }
                    if p.is_dir() {
                        let _ = fs::remove_dir_all(&p);
                    } else {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
            if let Some(ref c) = cur_exe {
                autostart::schedule_delete_on_reboot(c);
            }
            autostart::schedule_delete_on_reboot(&target_dir);
        } else {
            let _ = fs::remove_dir_all(&target_dir);
        }
    }
    Ok(())
}

fn perform_install(
    hwnd: HWND,
    status_shared: &Arc<Mutex<String>>,
    repo: &str,
    token: &str,
) -> Result<PathBuf, String> {
    if let Some(block_msg) = check_single_install_block() {
        return Err(block_msg);
    }
    post_status(hwnd, status_shared, &format!("Checking latest release on {repo}..."));
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .unwrap_or_else(|_| reqwest::blocking::Client::new());

    let mut installed_version = updater::CURRENT_VERSION.to_string();
    let binary_bytes: Vec<u8> = match updater::check_latest_release(&client, repo, token) {
        Ok(rel) => {
            post_status(
                hwnd,
                status_shared,
                &format!("Downloading ValTrack {}...", rel.version),
            );
            installed_version = rel.version.clone();
            updater::download_release_binary(&client, &rel, token)?
        }
        Err(remote_err) => {
            // Check clean offline sibling `valtrack.exe` fallback next to `valtrack-setup.exe`.
            let sibling = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("valtrack.exe")));
            if let Some(ref sib) = sibling
                && sib.is_file()
                && let Ok(bytes) = fs::read(sib)
                && bytes.len() > 500_000
                && &bytes[..2] == b"MZ"
            {
                post_status(
                    hwnd,
                    status_shared,
                    "Remote release unreachable — installing local sibling valtrack.exe...",
                );
                bytes
            } else {
                return Err(remote_err);
            }
        }
    };

    post_status(hwnd, status_shared, "Installing binary & shortcuts...");
    let target_dir = updater::install_dir();
    fs::create_dir_all(&target_dir)
        .map_err(|e| format!("Failed creating install dir {}: {e}", target_dir.display()))?;
    let target_exe = target_dir.join("valtrack.exe");
    let staged_exe = target_dir.join("valtrack.new.exe");
    let old_exe = target_dir.join("valtrack.old.exe");
    let _ = fs::remove_file(&old_exe);
    let _ = fs::remove_file(&staged_exe);
    fs::write(&staged_exe, &binary_bytes)
        .map_err(|e| format!("Failed staging {}: {e}", staged_exe.display()))?;
    if target_exe.exists() {
        let _ = fs::rename(&target_exe, &old_exe);
    }
    if let Err(e) = fs::rename(&staged_exe, &target_exe) {
        let _ = fs::rename(&old_exe, &target_exe);
        let _ = fs::remove_file(&staged_exe);
        return Err(format!("Failed writing {}: {e}", target_exe.display()));
    }

    let uninstaller_exe = target_dir.join("uninstaller.exe");
    if let Ok(self_exe) = std::env::current_exe()
        && !autostart::paths_equal(&self_exe, &uninstaller_exe)
    {
        let _ = fs::copy(&self_exe, &uninstaller_exe);
    }

    update_saved_settings(repo, "");
    register_uninstall_key(&target_exe, &target_dir, &uninstaller_exe, &installed_version);
    autostart::sync_valorant_autolaunch_for_exe(read_auto_launch_setting(), &target_exe);

    if let Some(profile) = std::env::var_os("USERPROFILE") {
        let desktop_lnk = PathBuf::from(profile).join("Desktop").join("ValTrack.lnk");
        create_shortcut_com(
            &desktop_lnk,
            &target_exe,
            &target_dir,
            "ValTrack — VALORANT Live Tactical Companion",
        );
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let start_lnk = PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("ValTrack.lnk");
        create_shortcut_com(
            &start_lnk,
            &target_exe,
            &target_dir,
            "ValTrack — VALORANT Live Tactical Companion",
        );
    }

    post_status(hwnd, status_shared, "Launching ValTrack...");
    let _ = updater::spawn_clean_relaunch(&target_exe);
    Ok(target_exe)
}

fn sync_setup_ui_state(ui: &SetupUi) {
    unsafe {
        if let Some(block_msg) = check_single_install_block() {
            set_hwnd_text(ui.install_btn, "Already Installed");
            let _ = EnableWindow(ui.install_btn, 0);
            let _ = EnableWindow(ui.uninstall_btn, 1);
            set_hwnd_text(ui.status_lbl, &block_msg);
        } else {
            set_hwnd_text(ui.install_btn, "Install Latest ValTrack");
            let _ = EnableWindow(ui.install_btn, 1);
            let _ = EnableWindow(ui.uninstall_btn, 0);
            set_hwnd_text(
                ui.status_lbl,
                "Ready. Target: %LOCALAPPDATA%\\Programs\\ValTrack",
            );
        }
    }
}

unsafe extern "system" fn setup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let font = GetStockObject(DEFAULT_GUI_FONT) as HFONT;
            let static_cls = wide("STATIC");
            let edit_cls = wide("EDIT");
            let btn_cls = wide("BUTTON");

            let mk_lbl = |text: &str, x: i32, y: i32, w: i32, h: i32, id: usize| -> HWND {
                let tw = wide(text);
                let hw = CreateWindowExW(
                    0,
                    static_cls.as_ptr(),
                    tw.as_ptr(),
                    WS_CHILD | WS_VISIBLE,
                    x,
                    y,
                    w,
                    h,
                    hwnd,
                    id as _,
                    hinst,
                    std::ptr::null(),
                );
                let _ = SendMessageW(hw, WM_SETFONT, font as WPARAM, 1);
                hw
            };

            let _ = mk_lbl("ValTrack Evergreen Setup (Always fetches latest update)", 18, 16, 420, 20, 90);
            let _ = mk_lbl("GitHub Update Repository (owner/repo):", 18, 46, 420, 18, 91);
            let repo_def = wide(updater::DEFAULT_UPDATE_REPO);
            let repo_edit = CreateWindowExW(
                0,
                edit_cls.as_ptr(),
                repo_def.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32,
                18,
                66,
                416,
                24,
                hwnd,
                IDC_REPO_EDIT as _,
                hinst,
                std::ptr::null(),
            );
            let _ = SendMessageW(repo_edit, WM_SETFONT, font as WPARAM, 1);

            let _ = mk_lbl("Optional Private Repo Read-Only Token (if repo is private):", 18, 102, 420, 18, 92);
            let empty_w = wide("");
            let token_edit = CreateWindowExW(
                0,
                edit_cls.as_ptr(),
                empty_w.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
                18,
                122,
                416,
                24,
                hwnd,
                IDC_TOKEN_EDIT as _,
                hinst,
                std::ptr::null(),
            );
            let _ = SendMessageW(token_edit, WM_SETFONT, font as WPARAM, 1);

            let btn_w = wide("Install Latest ValTrack");
            let install_btn = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                btn_w.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
                18,
                162,
                214,
                32,
                hwnd,
                IDC_INSTALL_BTN as _,
                hinst,
                std::ptr::null(),
            );
            let _ = SendMessageW(install_btn, WM_SETFONT, font as WPARAM, 1);

            let uninst_w = wide("Uninstall Existing");
            let uninstall_btn = CreateWindowExW(
                0,
                btn_cls.as_ptr(),
                uninst_w.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
                244,
                162,
                190,
                32,
                hwnd,
                IDC_UNINSTALL_BTN as _,
                hinst,
                std::ptr::null(),
            );
            let _ = SendMessageW(uninstall_btn, WM_SETFONT, font as WPARAM, 1);

            let status_lbl = mk_lbl(
                "Checking existing installation...",
                18,
                204,
                416,
                48,
                IDC_STATUS_LBL,
            );

            let state = Box::new(SetupUi {
                repo_edit,
                token_edit,
                install_btn,
                uninstall_btn,
                status_lbl,
                status_text: Arc::new(Mutex::new(String::new())),
                busy: false,
            });
            sync_setup_ui_state(&state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(state) as isize);
            0
        },
        WM_COMMAND => unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupUi;
            if !ptr.is_null() {
                let ui = &mut *ptr;
                let ctrl_id = wparam & 0xFFFF;
                if ctrl_id == IDC_INSTALL_BTN && !ui.busy {
                    if let Some(block_msg) = check_single_install_block() {
                        sync_setup_ui_state(ui);
                        let m = wide(&block_msg);
                        let t = wide("ValTrack Setup");
                        let _ = MessageBoxW(hwnd, m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
                        return 0;
                    }
                    ui.busy = true;
                    set_hwnd_text(ui.install_btn, "INSTALLING...");
                    let _ = EnableWindow(ui.install_btn, 0);
                    let _ = EnableWindow(ui.uninstall_btn, 0);
                    let repo = read_hwnd_text(ui.repo_edit);
                    let token = read_hwnd_text(ui.token_edit);
                    let status_arc = Arc::clone(&ui.status_text);
                    let hwnd_val = hwnd as isize;
                    set_hwnd_text(ui.status_lbl, "Starting installation...");
                    let _ = thread::spawn(move || {
                        let h = hwnd_val as HWND;
                        let res = perform_install(h, &status_arc, &repo, &token);
                        let ok_flag = if let Err(ref e) = res {
                            post_status(h, &status_arc, &format!("Error: {e}"));
                            0usize
                        } else {
                            1usize
                        };
                        let _ = PostMessageW(h, MSG_DONE, ok_flag, 0);
                    });
                } else if ctrl_id == IDC_UNINSTALL_BTN && !ui.busy {
                    ui.busy = true;
                    let _ = EnableWindow(ui.install_btn, 0);
                    let _ = EnableWindow(ui.uninstall_btn, 0);
                    set_hwnd_text(ui.uninstall_btn, "UNINSTALLING...");
                    set_hwnd_text(ui.status_lbl, "Removing existing ValTrack installation...");
                    let status_arc = Arc::clone(&ui.status_text);
                    let hwnd_val = hwnd as isize;
                    let _ = thread::spawn(move || {
                        let h = hwnd_val as HWND;
                        let ok_flag = match perform_uninstall() {
                            Ok(()) => {
                                post_status(h, &status_arc, "Existing ValTrack removed.");
                                1usize
                            }
                            Err(e) => {
                                post_status(h, &status_arc, &format!("Uninstall error: {e}"));
                                0usize
                            }
                        };
                        let _ = PostMessageW(h, MSG_UNINSTALL_DONE, ok_flag, 0);
                    });
                }
            }
            0
        },
        MSG_STATUS => unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupUi;
            if !ptr.is_null() {
                let ui = &*ptr;
                if let Ok(txt) = ui.status_text.lock() {
                    set_hwnd_text(ui.status_lbl, &txt);
                }
            }
            0
        },
        MSG_DONE => unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupUi;
            if !ptr.is_null() {
                let ui = &mut *ptr;
                ui.busy = false;
                if wparam == 1 {
                    let _ = DestroyWindow(hwnd);
                } else {
                    sync_setup_ui_state(ui);
                    let msg_txt = ui
                        .status_text
                        .lock()
                        .map(|s| s.clone())
                        .unwrap_or_else(|_| "Install failed".into());
                    let m = wide(&msg_txt);
                    let t = wide("ValTrack Setup");
                    let _ = MessageBoxW(hwnd, m.as_ptr(), t.as_ptr(), MB_OK | MB_ICONERROR);
                }
            }
            0
        },
        MSG_UNINSTALL_DONE => unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupUi;
            if !ptr.is_null() {
                let ui = &mut *ptr;
                ui.busy = false;
                set_hwnd_text(ui.uninstall_btn, "Uninstall Existing");
                sync_setup_ui_state(ui);
                let msg_txt = ui
                    .status_text
                    .lock()
                    .map(|s| s.clone())
                    .unwrap_or_else(|_| "Uninstall complete.".into());
                let m = wide(&msg_txt);
                let t = wide("ValTrack Setup");
                let icon = if wparam == 1 {
                    MB_ICONINFORMATION
                } else {
                    MB_ICONERROR
                };
                let _ = MessageBoxW(hwnd, m.as_ptr(), t.as_ptr(), MB_OK | icon);
            }
            0
        },
        WM_CLOSE => unsafe {
            let _ = DestroyWindow(hwnd);
            0
        },
        WM_DESTROY => unsafe {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut SetupUi;
            if !ptr.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
            }
            let _ = DeleteObject(GetStockObject(DEFAULT_GUI_FONT));
            PostQuitMessage(0);
            0
        },
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--uninstall") {
        let _ = perform_uninstall();
        return;
    }
    if args.iter().any(|a| a == "--uninstall") {
        let _ = perform_uninstall();
        return;
    }
    let Some(_setup_guard) = acquire_setup_mutex() else {
        let m = wide("ValTrack Setup is already running on this device.");
        let t = wide("ValTrack Setup");
        unsafe {
            let _ = MessageBoxW(
                std::ptr::null_mut(),
                m.as_ptr(),
                t.as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        return;
    };
    if args.iter().any(|a| a == "--auto") {
        let shared = Arc::new(Mutex::new(String::new()));
        if let Err(e) = perform_install(
            std::ptr::null_mut(),
            &shared,
            updater::DEFAULT_UPDATE_REPO,
            "",
        ) {
            eprintln!("Install error: {e}");
            std::process::exit(1);
        }
        return;
    }

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = wide("ValTrackSetupWnd");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(setup_wnd_proc),
            hInstance: hinst,
            hbrBackground: (COLOR_WINDOW + 1) as _,
            lpszClassName: cls.as_ptr(),
            ..std::mem::zeroed()
        };
        let _ = RegisterClassExW(&wc);

        let win_w = 468;
        let win_h = 300;
        let x = (GetSystemMetrics(SM_CXSCREEN) - win_w) / 2;
        let y = (GetSystemMetrics(SM_CYSCREEN) - win_h) / 2;
        let title = wide("ValTrack Setup — Evergreen Installer");
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            x.max(0),
            y.max(0),
            win_w,
            win_h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }
        let _ = ShowWindow(hwnd, SW_SHOW);

        let mut msg: windows_sys::Win32::UI::WindowsAndMessaging::MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
