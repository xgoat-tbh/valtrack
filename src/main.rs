#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod assets;
mod autostart;
mod licensing;
mod meta;
mod models;
mod parsers;
mod riot;
mod storage;
mod tray;
mod ui;
mod updater;
mod worker;

use models::load_settings;

#[cfg(target_os = "windows")]
mod single_instance {
    use crate::autostart;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE,
    };
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        FindWindowW, MB_ICONINFORMATION, MB_OK, MessageBoxW, PostMessageW, RegisterWindowMessageW,
        SW_RESTORE, SetForegroundWindow, ShowWindow,
    };

    pub struct Guard(HANDLE);

    impl Drop for Guard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = CloseHandle(self.0);
                    self.0 = std::ptr::null_mut();
                }
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn acquire_or_focus_existing(focus_existing: bool) -> Option<Guard> {
        unsafe {
            let global_name = wide("Global\\ValTrack_SingleInstance_v1");
            let mut handle = CreateMutexW(std::ptr::null(), 0, global_name.as_ptr());
            let mut err = GetLastError();
            if handle.is_null() && err == ERROR_ACCESS_DENIED {
                let local_name = wide("Local\\ValTrack_SingleInstance_v1");
                handle = CreateMutexW(std::ptr::null(), 0, local_name.as_ptr());
                err = GetLastError();
            }
            if handle.is_null() {
                return Some(Guard(std::ptr::null_mut()));
            }
            if err == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                if focus_existing {
                    let title = wide(autostart::WINDOW_TITLE);
                    let existing = FindWindowW(std::ptr::null(), title.as_ptr());
                    if !existing.is_null() {
                        let msg_name = wide(autostart::ACTIVATE_MSG_NAME);
                        let msg_id = RegisterWindowMessageW(msg_name.as_ptr());
                        if msg_id != 0 {
                            let _ = PostMessageW(existing, msg_id, 0, 0);
                        }
                        let _ = ShowWindow(existing, SW_RESTORE);
                        let _ = SetForegroundWindow(existing);
                    }
                }
                return None;
            }
            Some(Guard(handle))
        }
    }

    pub fn enforce_single_install_guard(guard: &mut Option<Guard>, silent: bool) -> bool {
        let Ok(cur_exe) = std::env::current_exe() else {
            return true;
        };
        if autostart::is_cargo_dev_binary(&cur_exe) {
            return true;
        }
        let Some(registered_exe) = autostart::find_registered_install_exe() else {
            return true;
        };
        if autostart::paths_equal(&cur_exe, &registered_exe) {
            return true;
        }

        // Release mutex first so the canonical installation can launch or focus cleanly.
        *guard = None;
        if !silent {
            let msg = format!(
                "ValTrack is already installed on this device at:\n{}\n\nTwo ValTrack installations cannot be used on one device. Opening your existing installation instead.",
                registered_exe.display()
            );
            let mw = wide(&msg);
            let tw = wide("ValTrack — Single Installation Enforced");
            unsafe {
                let _ = MessageBoxW(
                    std::ptr::null_mut(),
                    mw.as_ptr(),
                    tw.as_ptr(),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            let _ = crate::updater::spawn_clean_relaunch(&registered_exe);
        }
        false
    }
}

#[cfg(not(target_os = "windows"))]
mod single_instance {
    pub struct Guard;
    pub fn acquire_or_focus_existing(_focus_existing: bool) -> Option<Guard> {
        Some(Guard)
    }
    pub fn enforce_single_install_guard(_guard: &mut Option<Guard>, _silent: bool) -> bool {
        true
    }
}

fn main() {
    let watch_mode = std::env::args().any(|a| a == "--watch");
    let mut instance_guard = single_instance::acquire_or_focus_existing(!watch_mode);
    if instance_guard.is_none() {
        return;
    }
    if !single_instance::enforce_single_install_guard(&mut instance_guard, watch_mode) {
        return;
    }
    updater::cleanup_stale_old_binary();
    let mut settings = load_settings();
    autostart::sync_valorant_autolaunch(settings.auto_launch_valorant);

    if watch_mode {
        if !tray::wait_for_valorant_or_open() {
            return;
        }
        settings = load_settings();
    }

    if let Err(err) = ui::run_app(settings) {
        eprintln!("Fatal UI error: {err}");
    }
}
