use std::fs;
use std::path::{Path, PathBuf};

pub const RUN_VALUE_NAME: &str = "ValTrack";
pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const APP_REG_SUBKEY: &str = r"Software\ValTrack";
pub const UNINSTALL_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\ValTrack";
#[allow(dead_code)]
pub const ACTIVATE_MSG_NAME: &str = "VALTRACK_ACTIVATE_INSTANCE";
#[allow(dead_code)]
pub const QUIT_MSG_NAME: &str = "VALTRACK_QUIT_INSTANCE";
#[allow(dead_code)]
pub const WINDOW_TITLE: &str = "ValTrack — VALORANT Companion";

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ExistingInstall {
    pub exe_path: PathBuf,
    pub install_dir: PathBuf,
    pub source: &'static str,
}

#[allow(dead_code)]
pub fn canonical_install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Programs").join("ValTrack")
}

#[allow(dead_code)]
pub fn legacy_install_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("ValorantPregame")
}

#[allow(dead_code)]
pub fn normalize_win_path_str(p: &Path) -> String {
    let resolved = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = resolved.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped.replace('/', "\\").to_ascii_lowercase()
}

#[allow(dead_code)]
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    normalize_win_path_str(a) == normalize_win_path_str(b)
}

#[allow(dead_code)]
pub fn is_cargo_dev_binary(exe: &Path) -> bool {
    let norm = normalize_win_path_str(exe);
    norm.contains(r"\target\debug\") || norm.contains(r"\target\release\")
}

#[allow(dead_code)]
pub fn format_run_command(exe_path: &Path) -> String {
    let clean = fs::canonicalize(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    let s = clean.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    format!("\"{stripped}\" --watch")
}

#[cfg(target_os = "windows")]
mod win {
    use super::*;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, STILL_ACTIVE};
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
        REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteTreeW,
        RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
        PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, PostMessageW, RegisterWindowMessageW,
    };

    pub fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read_reg_sz(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(root, wide(subkey).as_ptr(), 0, KEY_READ, &mut hkey) != 0
                || hkey.is_null()
            {
                return None;
            }
            let mut val_type = 0u32;
            let mut bytes_len = 0u32;
            let vw = wide(value_name);
            let rc1 = RegQueryValueExW(
                hkey,
                vw.as_ptr(),
                std::ptr::null(),
                &mut val_type,
                std::ptr::null_mut(),
                &mut bytes_len,
            );
            if rc1 != 0 || val_type != REG_SZ || bytes_len == 0 {
                let _ = RegCloseKey(hkey);
                return None;
            }
            let u16_len = (bytes_len as usize / 2).max(1);
            let mut buf = vec![0u16; u16_len];
            let rc2 = RegQueryValueExW(
                hkey,
                vw.as_ptr(),
                std::ptr::null(),
                &mut val_type,
                buf.as_mut_ptr().cast(),
                &mut bytes_len,
            );
            let _ = RegCloseKey(hkey);
            if rc2 != 0 {
                return None;
            }
            while buf.last() == Some(&0) {
                buf.pop();
            }
            let txt = String::from_utf16_lossy(&buf).trim().to_string();
            if txt.is_empty() { None } else { Some(txt) }
        }
    }

    fn write_reg_sz(subkey: &str, value_name: &str, value: &str) -> bool {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(subkey).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            );
            if rc != 0 || hkey.is_null() {
                return false;
            }
            let nw = wide(value_name);
            let vw = wide(value);
            let ok = RegSetValueExW(
                hkey,
                nw.as_ptr(),
                0,
                REG_SZ,
                vw.as_ptr().cast(),
                (vw.len() * 2) as u32,
            ) == 0;
            let _ = RegCloseKey(hkey);
            ok
        }
    }

    fn delete_reg_value(subkey: &str, value_name: &str) {
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, wide(subkey).as_ptr(), 0, KEY_WRITE, &mut hkey)
                == 0
                && !hkey.is_null()
            {
                let _ = RegDeleteValueW(hkey, wide(value_name).as_ptr());
                let _ = RegCloseKey(hkey);
            }
        }
    }

    #[allow(dead_code)]
    pub fn register_single_install(exe_path: &Path, install_dir: &Path, version: &str) {
        let exe_s = exe_path.to_string_lossy();
        let dir_s = install_dir.to_string_lossy();
        let _ = write_reg_sz(APP_REG_SUBKEY, "InstallPath", &exe_s);
        let _ = write_reg_sz(APP_REG_SUBKEY, "InstallLocation", &dir_s);
        let _ = write_reg_sz(APP_REG_SUBKEY, "DisplayVersion", version);
        unsafe {
            let mut hkey: HKEY = std::ptr::null_mut();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(APP_REG_SUBKEY).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            ) == 0
                && !hkey.is_null()
            {
                let single: u32 = 1;
                let _ = RegSetValueExW(
                    hkey,
                    wide("SingleInstallEnforced").as_ptr(),
                    0,
                    REG_DWORD,
                    (&single as *const u32).cast(),
                    4,
                );
                let _ = RegCloseKey(hkey);
            }
        }
    }

    #[allow(dead_code)]
    pub fn clear_all_valtrack_registry() {
        delete_reg_value(RUN_SUBKEY, RUN_VALUE_NAME);
        unsafe {
            let mut hk_uninst: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                wide(r"Software\Microsoft\Windows\CurrentVersion\Uninstall").as_ptr(),
                0,
                KEY_WRITE,
                &mut hk_uninst,
            ) == 0
                && !hk_uninst.is_null()
            {
                let _ = RegDeleteTreeW(hk_uninst, wide("ValTrack").as_ptr());
                let _ = RegCloseKey(hk_uninst);
            }

            let mut hk_soft: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                wide("Software").as_ptr(),
                0,
                KEY_WRITE,
                &mut hk_soft,
            ) == 0
                && !hk_soft.is_null()
            {
                let _ = RegDeleteTreeW(hk_soft, wide("ValTrack").as_ptr());
                let _ = RegCloseKey(hk_soft);
            }
        }
    }

    #[allow(dead_code)]
    pub fn find_registered_install_exe() -> Option<PathBuf> {
        let try_path = |raw: String| -> Option<PathBuf> {
            let cleaned = raw.trim().trim_matches('"');
            let p = PathBuf::from(cleaned);
            if p.is_file() {
                return Some(p);
            }
            if p.is_dir() {
                let sub = p.join("valtrack.exe");
                if sub.is_file() {
                    return Some(sub);
                }
            }
            None
        };

        for (root, subkey, val) in [
            (HKEY_CURRENT_USER, APP_REG_SUBKEY, "InstallPath"),
            (HKEY_CURRENT_USER, UNINSTALL_SUBKEY, "DisplayIcon"),
            (HKEY_CURRENT_USER, UNINSTALL_SUBKEY, "InstallLocation"),
            (HKEY_LOCAL_MACHINE, UNINSTALL_SUBKEY, "DisplayIcon"),
            (HKEY_LOCAL_MACHINE, UNINSTALL_SUBKEY, "InstallLocation"),
        ] {
            if let Some(v) = read_reg_sz(root, subkey, val)
                && let Some(found) = try_path(v)
            {
                return Some(found);
            }
        }
        let default_exe = canonical_install_dir().join("valtrack.exe");
        if default_exe.is_file() {
            return Some(default_exe);
        }
        None
    }

    #[allow(dead_code)]
    pub fn find_existing_install() -> Option<ExistingInstall> {
        let from_reg = |root: HKEY, subkey: &str, val: &str, src: &'static str| -> Option<ExistingInstall> {
            let raw = read_reg_sz(root, subkey, val)?;
            let cleaned = raw.trim().trim_matches('"');
            let p = PathBuf::from(cleaned);
            let exe_path = if p.is_dir() { p.join("valtrack.exe") } else { p };
            if exe_path.is_file() {
                let install_dir = exe_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(canonical_install_dir);
                Some(ExistingInstall {
                    exe_path,
                    install_dir,
                    source: src,
                })
            } else {
                None
            }
        };

        if let Some(hit) = from_reg(HKEY_CURRENT_USER, APP_REG_SUBKEY, "InstallPath", "registry (HKCU\\Software\\ValTrack)") {
            return Some(hit);
        }
        if let Some(hit) = from_reg(HKEY_CURRENT_USER, UNINSTALL_SUBKEY, "InstallLocation", "Windows Uninstall Registry (HKCU)")
            .or_else(|| from_reg(HKEY_CURRENT_USER, UNINSTALL_SUBKEY, "DisplayIcon", "Windows Uninstall Registry (HKCU)"))
        {
            return Some(hit);
        }
        if let Some(hit) = from_reg(HKEY_LOCAL_MACHINE, UNINSTALL_SUBKEY, "InstallLocation", "Windows Uninstall Registry (HKLM)")
            .or_else(|| from_reg(HKEY_LOCAL_MACHINE, UNINSTALL_SUBKEY, "DisplayIcon", "Windows Uninstall Registry (HKLM)"))
        {
            return Some(hit);
        }

        let canonical_exe = canonical_install_dir().join("valtrack.exe");
        if canonical_exe.is_file() {
            return Some(ExistingInstall {
                install_dir: canonical_install_dir(),
                exe_path: canonical_exe,
                source: "%LOCALAPPDATA%\\Programs\\ValTrack",
            });
        }

        let legacy_exe = legacy_install_dir().join("valtrack.exe");
        if legacy_exe.is_file() {
            return Some(ExistingInstall {
                install_dir: legacy_install_dir(),
                exe_path: legacy_exe,
                source: "%LOCALAPPDATA%\\ValorantPregame",
            });
        }

        for (_pid, exe_path) in find_running_valtrack_processes() {
            if !is_cargo_dev_binary(&exe_path) && exe_path.is_file() {
                let install_dir = exe_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(canonical_install_dir);
                return Some(ExistingInstall {
                    exe_path,
                    install_dir,
                    source: "running ValTrack process",
                });
            }
        }
        None
    }

    #[allow(dead_code)]
    pub fn sync_valorant_autolaunch_for_exe(enabled: bool, exe_path: &Path) {
        if enabled {
            let cmd = format_run_command(exe_path);
            let _ = write_reg_sz(RUN_SUBKEY, RUN_VALUE_NAME, &cmd);
        } else {
            delete_reg_value(RUN_SUBKEY, RUN_VALUE_NAME);
        }
    }

    #[allow(dead_code)]
    pub fn sync_valorant_autolaunch(enabled: bool) {
        if !enabled {
            delete_reg_value(RUN_SUBKEY, RUN_VALUE_NAME);
            return;
        }
        let target = find_registered_install_exe()
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_else(|| canonical_install_dir().join("valtrack.exe"));
        sync_valorant_autolaunch_for_exe(true, &target);
    }

    #[allow(dead_code)]
    pub fn is_valorant_running() -> bool {
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if !snap.is_null() && snap != (-1isize as HANDLE) {
                let mut pe: PROCESSENTRY32W = std::mem::zeroed();
                pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
                let mut ok = Process32FirstW(snap, &mut pe);
                while ok != 0 {
                    let end = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if name.eq_ignore_ascii_case("VALORANT-Win64-Shipping.exe")
                        || name.eq_ignore_ascii_case("VALORANT.exe")
                    {
                        let _ = CloseHandle(snap);
                        return true;
                    }
                    ok = Process32NextW(snap, &mut pe);
                }
                let _ = CloseHandle(snap);
            }

            let cls = wide("UnrealWindow");
            let ttl = wide("VALORANT  ");
            let hwnd = FindWindowW(cls.as_ptr(), ttl.as_ptr());
            !hwnd.is_null()
        }
    }

    #[allow(dead_code)]
    pub fn find_running_valtrack_processes() -> Vec<(u32, PathBuf)> {
        let mut out = Vec::new();
        let my_pid = std::process::id();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap.is_null() || snap == (-1isize as HANDLE) {
                return out;
            }
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut ok = Process32FirstW(snap, &mut pe);
            while ok != 0 {
                if pe.th32ProcessID != my_pid {
                    let end = pe
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(pe.szExeFile.len());
                    let name = String::from_utf16_lossy(&pe.szExeFile[..end]);
                    if name.eq_ignore_ascii_case("valtrack.exe") {
                        let hp = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pe.th32ProcessID);
                        let mut path_buf = PathBuf::from(&name);
                        if !hp.is_null() {
                            let mut wide_p = [0u16; 1024];
                            let mut sz = wide_p.len() as u32;
                            if QueryFullProcessImageNameW(hp, 0, wide_p.as_mut_ptr(), &mut sz) != 0
                            {
                                path_buf = PathBuf::from(String::from_utf16_lossy(
                                    &wide_p[..sz as usize],
                                ));
                            }
                            let _ = CloseHandle(hp);
                        }
                        out.push((pe.th32ProcessID, path_buf));
                    }
                }
                ok = Process32NextW(snap, &mut pe);
            }
            let _ = CloseHandle(snap);
        }
        out
    }

    #[allow(dead_code)]
    pub fn request_graceful_valtrack_shutdown(filter_install_dir: Option<&Path>) {
        let running: Vec<(u32, PathBuf)> = find_running_valtrack_processes()
            .into_iter()
            .filter(|(_pid, p)| match filter_install_dir {
                Some(dir) => !is_cargo_dev_binary(p) || p.starts_with(dir),
                None => !is_cargo_dev_binary(p),
            })
            .collect();
        if running.is_empty() {
            return;
        }

        unsafe {
            let hwnd: HWND = FindWindowW(std::ptr::null(), wide(WINDOW_TITLE).as_ptr());
            if !hwnd.is_null() {
                let qid = RegisterWindowMessageW(wide(QUIT_MSG_NAME).as_ptr());
                if qid != 0 {
                    let _ = PostMessageW(hwnd, qid, 0, 0);
                }
            }
            for (pid, _) in running {
                let hp = OpenProcess(
                    PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                    0,
                    pid,
                );
                if !hp.is_null() {
                    let _ = WaitForSingleObject(hp, 2500);
                    let mut code = 0u32;
                    if GetExitCodeProcess(hp, &mut code) != 0 && code == STILL_ACTIVE as u32 {
                        let _ = TerminateProcess(hp, 0);
                        let _ = WaitForSingleObject(hp, 1500);
                    }
                    let _ = CloseHandle(hp);
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn schedule_delete_on_reboot(path: &Path) {
        let pw = wide(&path.to_string_lossy());
        unsafe {
            let _ = MoveFileExW(pw.as_ptr(), std::ptr::null(), MOVEFILE_DELAY_UNTIL_REBOOT);
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win {
    use super::*;

    #[allow(dead_code)]
    pub fn register_single_install(_exe_path: &Path, _install_dir: &Path, _version: &str) {}
    #[allow(dead_code)]
    pub fn clear_all_valtrack_registry() {}
    #[allow(dead_code)]
    pub fn find_registered_install_exe() -> Option<PathBuf> {
        None
    }
    #[allow(dead_code)]
    pub fn find_existing_install() -> Option<ExistingInstall> {
        None
    }
    #[allow(dead_code)]
    pub fn sync_valorant_autolaunch_for_exe(_enabled: bool, _exe_path: &Path) {}
    #[allow(dead_code)]
    pub fn sync_valorant_autolaunch(_enabled: bool) {}
    #[allow(dead_code)]
    pub fn is_valorant_running() -> bool {
        false
    }
    #[allow(dead_code)]
    pub fn find_running_valtrack_processes() -> Vec<(u32, PathBuf)> {
        Vec::new()
    }
    #[allow(dead_code)]
    pub fn request_graceful_valtrack_shutdown(_filter_install_dir: Option<&Path>) {}
    #[allow(dead_code)]
    pub fn schedule_delete_on_reboot(_path: &Path) {}
}

pub use win::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_autostart_path_helpers_and_command_format() {
        let p = Path::new(r"C:\Users\Outcast\AppData\Local\Programs\ValTrack\valtrack.exe");
        assert!(!is_cargo_dev_binary(p));
        assert!(is_cargo_dev_binary(Path::new(
            r"D:\Projects\Pregame\target\release\valtrack.exe"
        )));
        assert!(is_cargo_dev_binary(Path::new(
            r"D:\Projects\Pregame\target\debug\valtrack.exe"
        )));

        assert_eq!(
            format_run_command(p),
            r#""C:\Users\Outcast\AppData\Local\Programs\ValTrack\valtrack.exe" --watch"#
        );

        let a = Path::new(r"C:\Programs\ValTrack\valtrack.exe");
        let b = Path::new(r"c:/Programs/ValTrack/valtrack.exe");
        assert!(paths_equal(a, b));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn test_windows_run_registry_read_roundtrip_without_polluting_user_env() {
        // Read current user state cleanly without mutating user's live Run/Uninstall keys,
        // and verify is_valorant_running + find_running_valtrack_processes execute without error.
        let _ = win::read_reg_sz(
            windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
            RUN_SUBKEY,
            RUN_VALUE_NAME,
        );
        let _ = is_valorant_running();
        let _ = find_running_valtrack_processes();
        let _ = find_existing_install();
    }
}
