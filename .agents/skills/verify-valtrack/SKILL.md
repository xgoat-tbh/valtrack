---
name: verify-valtrack
description: >-
  Run ValTrack's full verification pipeline (Rust unit/map-simulation tests, warning-free release builds, headless Chromium DOM/Canvas checks, and Windows Defender scans). Use after editing Rust source, web assets, or maps/*.json files.
---

# Verify ValTrack

Follow these steps whenever Rust code, `src/web/*` assets, or `maps/*.json` change:

1. **Run Rust unit & 13-map deterministic simulator tests:**
   ```powershell
   cargo test -- --nocapture
   ```
   Confirm zero failures across parser/security checks AND the 13-map schema + raycast first-contact verification suite (`130+` off-angles).

2. **Build warning-free release binaries (replacing release EXEs):**
   ```powershell
   cargo build --release --bin valtrack --bin valtrack-setup --bin valtrack-keygen
   ```
   Verify clean compilation with zero warnings and updated `target\release\valtrack.exe` and `target\release\valtrack-setup.exe`.

3. **Verify embedded web UI & 60 FPS Off-Angle Simulator in headless Chrome:**
   - Start a temporary local HTTP harness serving `src/web/` + `maps/` + `minimaps/` (or inspect rendered pages) in `C:\Program Files\Google\Chrome\Application\chrome.exe --headless`.
   - Assert zero console/runtime errors, zero broken images or fonts, correct layout across Auth Gate, Career Hub, Live 5v5 Scoreboard (`Off-Angles` button), and Off-Angle Simulator (`Play/Pause`, `0.5x`, `-1/+1` frame step, `Kill / First Contact` pulse, `← Back to Live Match`).
   - Capture screenshots and visually inspect them.

4. **Windows Defender scan on release executables:**
   ```powershell
   & "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -File "d:\Projects\Pregame\target\release\valtrack.exe"
   & "$env:ProgramFiles\Windows Defender\MpCmdRun.exe" -Scan -ScanType 3 -File "d:\Projects\Pregame\target\release\valtrack-setup.exe"
   ```
   Confirm `0` threats detected and remove any temporary verification scripts.
