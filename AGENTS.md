# ValTrack Workspace Rules

## Architecture & Asset Policy
- Keep the desktop UI purely self-contained in `src/web/` (HTML5, CSS3, Vanilla JS) served over `app://localhost/`. Do NOT add frontend frameworks (React, Vue, Tailwind) or external CDN links (Google Fonts, scripts, icons). Bundle `.woff2` fonts, minimap PNGs, and `maps/*.json` directly inside the binary using `include_bytes!` / `include_str!`.
- Maintain ValTrack's sharp chamfered tactical aesthetic (`0px` card/button border radius, `1px solid rgba(255, 255, 255, 0.08)` structural lines, `#0B0E14` app background, `#121722` elevated panels, `#22D3EE` player/ally accents, `#F43F5E` enemy accents). Do NOT use pure `#000000` backgrounds or blurry neon glows.
- Keep **zero AI/LLM integrations** anywhere in the repository: no Gemini/LLM SDKs, API keys, endpoints, prompt builders, global screen-capture hotkeys (`Ctrl+2`), or AI copy.

## WebView2 & Security Hygiene
- Never interpolate user/telemetry strings into inline HTML event attributes (`onerror="..."`, `onclick="..."`). Attach event listeners cleanly via `data-*` attributes or capture-phase DOM listeners.
- Validate hex colors strictly (`/^[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/`) before injecting into inline CSS variables, enforce a strict `Content-Security-Policy` on `app://localhost/`, and return `404` on unknown routes.
- Never overwrite `#main-stage` destructively on background worker polls while `activeView === "off_angles"`; patch only navigation/header chrome so the 60 FPS canvas loop, zoom/pan camera, and timeline playback never reset.

## Win32, Networking & Release Hygiene
- Never spawn `cmd.exe` or `powershell.exe` from Rust binaries. Use `std::fs`, Win32 COM (`IShellLinkW`), and native Win32/BCrypt/DPAPI APIs cleanly.
- Preserve frameless maximize `WM_GETMINMAXINFO` work-area constraints in `src/ui.rs` so maximized windows never overlap the taskbar or block Alt-Tab.
- Enforce `https://` origin checks and mandatory SHA-256 verification on auto-updater downloads, and validate external URLs (`https://` only outside localhost dev) before `ShellExecuteW`.
- Keep Riot Client lockfile/session polling strictly read-only (`GET` only) and preserve IPv4 binding/Cloudflare failover on external telemetry clients.
- Rebuild and replace `target/release/valtrack.exe` and `target/release/valtrack-setup.exe` with zero compiler warnings whenever source or web assets change.
