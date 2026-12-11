use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn generate_icon_rgba_32() -> Vec<u8> {
    let mut rgba = vec![0u8; 32 * 32 * 4];
    for y in 0..32usize {
        for x in 0..32usize {
            let idx = (y * 32 + x) * 4;
            let chamfer_tl = x + y < 5;
            let chamfer_br = (31 - x) + (31 - y) < 5;
            if chamfer_tl || chamfer_br || x == 0 || y == 0 || x == 31 || y == 31 {
                continue;
            }
            let border = x == 1 || y == 1 || x == 30 || y == 30 || x + y == 5 || (31 - x) + (31 - y) == 5;
            // Geometric crimson V-emblem inside dark obsidian shield
            let xf = x as f32;
            let yf = y as f32;
            let left_wing = (7.0..=23.0).contains(&yf) && (xf - (7.0 + (yf - 7.0) * 0.55)).abs() <= 2.1;
            let right_wing = (12.0..=23.0).contains(&yf) && (xf - (24.5 - (yf - 12.0) * 0.65)).abs() <= 2.1;
            let teal_pip = (4..=7).contains(&y) && (23..=27).contains(&x);

            let (r, g, b, a) = if left_wing || right_wing {
                (255, 70, 85, 255)
            } else if teal_pip {
                (32, 208, 192, 255)
            } else if border {
                (255, 70, 85, 220)
            } else {
                (14, 22, 32, 255)
            };
            rgba[idx] = r;
            rgba[idx + 1] = g;
            rgba[idx + 2] = b;
            rgba[idx + 3] = a;
        }
    }
    rgba
}

fn write_ico_32(path: &Path) -> std::io::Result<()> {
    let rgba = generate_icon_rgba_32();
    let w = 32u32;
    let h = 32u32;
    let xor_size = (w * h * 4) as usize;
    let and_row_bytes = 4usize; // 32 pixels / 8 bits, DWORD-aligned
    let and_size = and_row_bytes * h as usize;
    let dib_size = 40 + xor_size + and_size;

    let mut out = Vec::with_capacity(6 + 16 + dib_size);
    // ICONDIR
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    // ICONDIRENTRY
    out.push(32);
    out.push(32);
    out.push(0);
    out.push(0);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&(dib_size as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes());
    // BITMAPINFOHEADER
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&((h * 2) as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((xor_size + and_size) as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    // Bottom-up BGRA pixels
    for y in (0..h as usize).rev() {
        for x in 0..w as usize {
            let idx = (y * 32 + x) * 4;
            out.push(rgba[idx + 2]);
            out.push(rgba[idx + 1]);
            out.push(rgba[idx]);
            out.push(rgba[idx + 3]);
        }
    }
    // AND mask (1bpp, transparent where alpha == 0)
    for y in (0..h as usize).rev() {
        let mut row = 0u32;
        for x in 0..w as usize {
            let a = rgba[(y * 32 + x) * 4 + 3];
            if a == 0 {
                row |= 1 << (31 - x);
            }
        }
        out.extend_from_slice(&row.to_be_bytes());
    }
    fs::write(path, out)
}

fn find_rc_exe() -> Option<PathBuf> {
    let kits = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(kits).ok()?;
    let mut best: Option<(String, PathBuf)> = None;
    for entry in entries.flatten() {
        let cand = entry.path().join(r"x64\rc.exe");
        if cand.is_file() {
            let ver = entry.file_name().to_string_lossy().into_owned();
            if best.as_ref().is_none_or(|(b, _)| ver > *b) {
                best = Some((ver, cand));
            }
        }
    }
    best.map(|(_, p)| p)
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/valtrack.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let Ok(out_dir) = env::var("OUT_DIR") else {
        return;
    };
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".into()));
    let checked_in_ico = manifest_dir.join("assets").join("valtrack.ico");
    let out_path = PathBuf::from(out_dir);
    let ico_path = if checked_in_ico.is_file() {
        checked_in_ico
    } else {
        let fallback_ico = out_path.join("app.ico");
        if write_ico_32(&fallback_ico).is_err() {
            return;
        }
        fallback_ico
    };
    let rc_path = out_path.join("app.rc");
    let manifest_path = out_path.join("app.manifest");
    let res_path = out_path.join("app.res");

    let manifest_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="0.2.0.0" processorArchitecture="amd64" name="xgoat-tbh.ValTrack" type="win32"/>
  <description>ValTrack Adaptive VALORANT Companion</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
      <supportedOS Id="{1f676c76-80e1-4239-95bb-83d0f6d0da78}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;
    if fs::write(&manifest_path, manifest_xml).is_err() {
        return;
    }

    let ico_escaped = ico_path.to_string_lossy().replace('\\', "\\\\");
    let man_escaped = manifest_path.to_string_lossy().replace('\\', "\\\\");
    let rc_text = format!(
        r#"1 ICON "{ico_escaped}"
1 24 "{man_escaped}"
1 VERSIONINFO
FILEVERSION 0,2,0,0
PRODUCTVERSION 0,2,0,0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "xgoat-tbh"
      VALUE "ProductName", "ValTrack"
      VALUE "FileDescription", "ValTrack - Adaptive VALORANT Companion & AI Coach"
      VALUE "FileVersion", "0.2.0.0"
      VALUE "ProductVersion", "0.2.0.0"
      VALUE "LegalCopyright", "Not endorsed by Riot Games."
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 0x04B0
  END
END
"#
    );
    if fs::write(&rc_path, rc_text).is_err() {
        return;
    }
    let Some(rc_exe) = find_rc_exe() else {
        return;
    };
    if let Ok(status) = Command::new(rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        && status.success()
        && res_path.is_file()
    {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
    }
}
