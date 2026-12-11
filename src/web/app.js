(() => {
  "use strict";

  const POPOUT_CATEGORIES = [
    ["all", "ALL"],
    ["Rifles", "RIFLES"],
    ["Sidearms", "SIDEARMS"],
    ["SMGs & Shotguns", "SMG/SHOT"],
    ["Snipers & Heavy", "SNIPER/HVY"],
    ["Melee", "MELEE"],
  ];

  let appState = null;
  let settingsOpen = false;
  let teamFilter = "all";
  let expandedPlayer = null;
  let skinBarCategory = "all";
  let skinBarScrollLeft = 0;
  let expandedMatch = null;
  let matchSubTab = "scoreboard";
  let selectedRoundNum = null;
  let heatmapFilterSide = "all";
  let heatmapFilterRound = "all";
  let bootDismissed = false;
  let lastMatchId = null;
  let countdownEndMs = null;
  let timerHandle = null;
  let authTab = "login"; // "login" | "token"
  let authEmailDraft = null;
  let authSecretDraft = "";
  let authApiUrlDraft = null;
  let authTokenDraft = "";

  const esc = (s) => {
    if (s === null || s === undefined) return "";
    return String(s)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;")
      .replace(/'/g, "&#39;");
  };

  window.__imgRetry = (img, fbLabel, cls) => {
    if (!img) return;
    const tries = Number(img.dataset.retries || 0);
    if (tries < 2) {
      img.dataset.retries = String(tries + 1);
      setTimeout(() => {
        if (!img.isConnected) return;
        const clean = (img.getAttribute("src") || "").replace(/([&?])_r=\d+/, "");
        if (!clean) return;
        img.src = clean + (clean.includes("?") ? "&" : "?") + "_r=" + (tries + 1);
      }, 900 * (tries + 1));
      return;
    }
    if (fbLabel) {
      const box = document.createElement("div");
      box.className = cls || "agent-empty";
      box.textContent = fbLabel;
      img.replaceWith(box);
      return;
    }
    img.style.visibility = "hidden";
  };

  const hexCss = (raw, fallback) => {
    if (!raw || typeof raw !== "string") return fallback;
    const h = raw.replace(/^#/, "").trim();
    if (!/^[0-9a-fA-F]{6}([0-9a-fA-F]{2})?$/.test(h)) return fallback;
    return `#${h.slice(0, 6)}`;
  };

  const fmtComma = (n) => {
    if (n === null || n === undefined || Number.isNaN(Number(n))) return "0";
    return Number(n).toLocaleString("en-US");
  };

  const fmtDuration = (secs) => {
    if (secs === null || secs === undefined || secs < 0) return "";
    const s = Math.max(0, Math.floor(Number(secs)));
    const d = Math.floor(s / 86400);
    const h = Math.floor((s % 86400) / 3600);
    const m = Math.floor((s % 3600) / 60);
    if (d > 0) return `${d}D ${h}H`;
    return `${h}H ${String(m).padStart(2, "0")}M`;
  };

  const shortWeaponTag = (name) => {
    switch ((name || "").toLowerCase()) {
      case "vandal":
        return "VND";
      case "phantom":
        return "PHN";
      case "operator":
        return "OP";
      case "melee":
      case "knife":
        return "KNIFE";
      default:
        return (name || "WEP").slice(0, 4).toUpperCase();
    }
  };

  const shortCity = (city) => {
    if (!city) return "Server";
    return city.charAt(0).toUpperCase() + city.slice(1);
  };

  const postIpc = (payload) => {
    try {
      if (window.ipc && typeof window.ipc.postMessage === "function") {
        window.ipc.postMessage(JSON.stringify(payload));
      }
    } catch (_err) {
      // Ignored outside native host
    }
  };

  const syncTimer = () => {
    if (timerHandle) {
      clearInterval(timerHandle);
      timerHandle = null;
    }
    const tick = () => {
      const el = document.getElementById("pregame-timer-val");
      if (!el || countdownEndMs === null) return;
      const left = Math.max(0, Math.ceil((countdownEndMs - Date.now()) / 1000));
      el.textContent = `${left}s`;
      el.classList.toggle("urgent", left <= 12);
    };
    if (countdownEndMs !== null && !document.hidden) {
      tick();
      timerHandle = setInterval(tick, 500);
    }
  };

  const setSettingsOpen = (open) => {
    settingsOpen = Boolean(open);
    const modal = document.getElementById("settings-modal");
    if (modal) modal.classList.toggle("hidden", !settingsOpen);
    document.getElementById("nav-settings-btn")?.classList.toggle("btn-active", settingsOpen);
    if (settingsOpen && appState) {
      syncSettingsModal(appState);
    }
  };

  const syncSettingsModal = (st) => {
    const s = st?.settings || {};
    const setChk = (id, v) => {
      const el = document.getElementById(id);
      if (el) el.checked = Boolean(v);
    };
    setChk("opt-ext", s.extended_stats);
    setChk("opt-loadouts", s.loadouts_enabled);
    setChk("opt-swap", s.swap_sides);
    setChk("opt-alerts", s.alerts_enabled);
    setChk("opt-sound", s.sound_alerts);
    setChk("opt-aot", s.always_on_top);
    setChk("opt-tray", s.minimize_to_tray);
    setChk("opt-autohide", s.auto_minimize_ingame);
    setChk("opt-auto-launch-val", s.auto_launch_valorant);
    setChk("opt-lowfx", s.low_fx);
    setChk("opt-capture", s.capture_enabled);
    setChk("opt-auto-update", s.auto_update_enabled);

    const syncInput = (id, val) => {
      const el = document.getElementById(id);
      if (el && document.activeElement !== el) {
        el.value = val || "";
      }
    };
    syncInput("opt-license-api", s.license_api_url || st?.auth?.api_url || "");

    const auth = st?.auth || {};
    const isAuthed = Boolean(auth.authenticated);
    const setTxt = (id, txt) => {
      const node = document.getElementById(id);
      if (node) node.textContent = txt;
    };
    setTxt("settings-auth-email", auth.email || "Not signed in");
    setTxt(
      "settings-auth-plan",
      isAuthed
        ? auth.days_remaining != null
          ? `${(auth.plan || "SUBSCRIBER").toUpperCase()} (${auth.days_remaining}d left)`
          : (auth.plan || "SUBSCRIBER").toUpperCase()
        : "LOCKED"
    );
    const hwid = auth.device_id || "";
    setTxt("settings-auth-hwid", hwid ? `${hwid.slice(0, 12)}...` : "Pending");
    setTxt("settings-auth-ip", auth.ip_hint || "Unbound");
    const logoutBtn = document.getElementById("btn-logout");
    if (logoutBtn) logoutBtn.classList.toggle("hidden", !isAuthed);

    const upd = st?.updater || {};
    const installBtn = document.getElementById("btn-install-update");
    if (installBtn) {
      installBtn.classList.toggle("hidden", !upd.update_available && !upd.installing);
      installBtn.textContent = upd.installing
        ? "INSTALLING..."
        : upd.latest_version
        ? `INSTALL v${upd.latest_version}`
        : "INSTALL UPDATE";
    }
    const updStatus = document.getElementById("settings-update-status");
    if (updStatus) {
      updStatus.textContent = upd.status_text || `ValTrack v${upd.current_version || "0.2.0"}`;
    }

    const statEl = document.getElementById("settings-status-line");
    if (statEl) {
      const parts = [
        `Assets: ${st?.status?.asset_status || "Ready"}`,
        `Meta: ${st?.status?.meta_status || "VLR Tier-1 Meta"}`,
        `MMR: ${st?.status?.mmr_status || "Ready"}`,
      ];
      if (st?.status?.diag_status) parts.push(st.status.diag_status);
      statEl.textContent = parts.join("  •  ");
    }
  };

  const collectAndSendSettings = () => {
    if (!appState) return;
    const el = (id) => document.getElementById(id);
    postIpc({
      cmd: "update_settings",
      settings: {
        always_on_top: Boolean(el("opt-aot")?.checked),
        extended_stats: Boolean(el("opt-ext")?.checked),
        loadouts_enabled: Boolean(el("opt-loadouts")?.checked),
        swap_sides: Boolean(el("opt-swap")?.checked),
        capture_enabled: Boolean(el("opt-capture")?.checked),
        low_fx: Boolean(el("opt-lowfx")?.checked),
        minimize_to_tray: Boolean(el("opt-tray")?.checked),
        auto_minimize_ingame: Boolean(el("opt-autohide")?.checked),
        auto_launch_valorant: Boolean(el("opt-auto-launch-val")?.checked),
        alerts_enabled: Boolean(el("opt-alerts")?.checked),
        sound_alerts: Boolean(el("opt-sound")?.checked),
        license_api_url: el("opt-license-api")?.value || "",
        auto_update_enabled: Boolean(el("opt-auto-update")?.checked),
        update_repo: appState?.settings?.update_repo || "xgoat-tbh/valtrack",
        github_token: appState?.settings?.github_token || "",
      },
    });
  };

  const bindShellEvents = () => {
    document.addEventListener(
      "error",
      (e) => {
        const img = e.target;
        if (!img || img.tagName !== "IMG") return;
        if (img.hasAttribute("data-err-hide")) {
          img.style.display = "none";
          return;
        }
        if (img.hasAttribute("data-err-retry")) {
          window.__imgRetry(
            img,
            img.getAttribute("data-err-fb") || undefined,
            img.getAttribute("data-err-cls") || undefined
          );
        }
      },
      true
    );

    const dragEl = document.getElementById("title-drag");
    dragEl.addEventListener("mousedown", (e) => {
      if (e.button === 0 && e.detail === 1) {
        postIpc({ cmd: "drag_window" });
      }
    });
    dragEl.addEventListener("dblclick", () => postIpc({ cmd: "maximize_window" }));

    document.getElementById("win-min").addEventListener("click", () => {
      postIpc({ cmd: "minimize_window" });
    });
    document.getElementById("win-max").addEventListener("click", () => {
      postIpc({ cmd: "maximize_window" });
    });
    document.getElementById("win-close").addEventListener("click", () => {
      postIpc({ cmd: "hide_to_tray" });
    });

    document.getElementById("nav-update-btn")?.addEventListener("click", () => {
      postIpc({ cmd: "install_update" });
    });
    document.getElementById("nav-settings-btn").addEventListener("click", () => {
      setSettingsOpen(!settingsOpen);
    });

    document.getElementById("btn-close-settings").addEventListener("click", () => {
      setSettingsOpen(false);
    });
    document.getElementById("settings-modal").addEventListener("click", (e) => {
      if (e.target && e.target.id === "settings-modal") {
        setSettingsOpen(false);
      }
    });

    [
      "opt-aot",
      "opt-ext",
      "opt-loadouts",
      "opt-swap",
      "opt-capture",
      "opt-lowfx",
      "opt-tray",
      "opt-autohide",
      "opt-auto-launch-val",
      "opt-alerts",
      "opt-sound",
      "opt-auto-update",
    ].forEach((id) => document.getElementById(id)?.addEventListener("change", collectAndSendSettings));

    const licInp = document.getElementById("opt-license-api");
    if (licInp) {
      licInp.addEventListener("change", collectAndSendSettings);
      licInp.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          collectAndSendSettings();
          licInp.blur();
        }
      });
    }

    document.getElementById("btn-open-checkout")?.addEventListener("click", () => {
      postIpc({ cmd: "open_checkout", url: appState?.auth?.checkout_url || null });
    });
    document.getElementById("btn-logout")?.addEventListener("click", () => {
      authSecretDraft = "";
      authTokenDraft = "";
      postIpc({ cmd: "logout" });
      setSettingsOpen(false);
    });
    document.addEventListener("contextmenu", (e) => e.preventDefault());
    document.addEventListener("visibilitychange", () => {
      document.body.classList.toggle("is-hidden", document.hidden);
      syncTimer();
    });

    document.getElementById("btn-check-update")?.addEventListener("click", () => postIpc({ cmd: "check_update" }));
    document.getElementById("btn-install-update")?.addEventListener("click", () => postIpc({ cmd: "install_update" }));
    document.getElementById("btn-refresh-assets")?.addEventListener("click", () => postIpc({ cmd: "refresh_assets" }));
    document.getElementById("btn-poll-now")?.addEventListener("click", () => postIpc({ cmd: "poll_now" }));
    document.getElementById("btn-dump-diag")?.addEventListener("click", () => postIpc({ cmd: "dump_diagnostics" }));
    document.getElementById("btn-quit")?.addEventListener("click", () => postIpc({ cmd: "quit_app" }));

    document.addEventListener("keydown", (e) => {
      const tag = e.target && e.target.tagName ? e.target.tagName.toUpperCase() : "";
      const typing = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
      if (e.key === "Escape") {
        if (typing && e.target.blur) {
          e.target.blur();
          return;
        }
        if (settingsOpen) {
          setSettingsOpen(false);
          return;
        }
        if (expandedPlayer) {
          expandedPlayer = null;
          skinBarScrollLeft = 0;
          renderApp();
          return;
        }
        postIpc({ cmd: "hide_to_tray" });
      }
    });
  };

  const updateBootScreen = (st) => {
    const overlay = document.getElementById("boot-overlay");
    if (!overlay || bootDismissed) return;
    const boot = st?.boot || {
      progress: 25,
      step: "01/04",
      message: "[01/04] MOUNTING LOCAL PROTOCOL & ASSETS...",
      ready: false,
    };
    const fill = document.getElementById("boot-bar-fill");
    const txt = document.getElementById("boot-step-text");
    if (fill) fill.style.width = `${Math.max(10, Math.min(100, boot.progress || 25))}%`;
    if (txt) txt.textContent = boot.message || "[01/04] INITIALIZING...";

    if (boot.ready) {
      bootDismissed = true;
      overlay.classList.add("boot-exit");
      setTimeout(() => {
        overlay.classList.add("hidden");
      }, 310);
    }
  };

  const syncHeaderControls = (st) => {
    document.body.classList.toggle("low-fx", Boolean(st.settings?.low_fx));
    const isLocked = st.state_kind === "AUTH_REQUIRED" || !st.auth?.authenticated;
    const mv = st.match_view;
    const isLiveView = !isLocked && st.client_phase === "IN_GAME" && Boolean(mv);
    document.body.classList.toggle("live-viewport", isLiveView);

    const phase = st.client_phase || "NO_CLIENT";
    const chip = document.getElementById("phase-tag");

    let chipTxt = isLocked ? "AUTH REQUIRED" : "NO CLIENT";
    let chipCls = "phase-tag phase-offline";
    if (!isLocked && phase === "IN_GAME") {
      if (mv?.mode_kind === "ShootingRange") {
        chipTxt = "PRACTICE RANGE";
        chipCls = "phase-tag phase-ready";
      } else if (mv?.mode_kind === "Deathmatch") {
        chipTxt = "DEATHMATCH";
        chipCls = "phase-tag phase-ingame";
      } else if (mv?.mode_kind === "TeamSkirmish") {
        chipTxt = (mv?.queue_name || "SKIRMISH").toUpperCase();
        chipCls = "phase-tag phase-ingame";
      } else {
        chipTxt = mv?.phase_kind === "LiveMatch" ? "IN MATCH" : "AGENT SELECT";
        chipCls = "phase-tag phase-ingame";
      }
    } else if (!isLocked && phase === "CLIENT_READY") {
      chipTxt = st.career ? "CAREER HUB" : "CLIENT READY";
      chipCls = "phase-tag phase-ready";
    }

    chip.textContent = chipTxt;
    chip.className = chipCls;

    const maxSvg = document.getElementById("win-max-svg");
    if (maxSvg) {
      maxSvg.innerHTML = st.window_maximized
        ? `<rect x="2" y="3.5" width="6.5" height="6.5" /><polyline points="3.8,3.5 3.8,2 10,2 10,8.2 8.5,8.2" />`
        : `<rect x="2.2" y="2.2" width="7.6" height="7.6" />`;
    }

    const updBtn = document.getElementById("nav-update-btn");
    if (updBtn) {
      const upd = st.updater || {};
      updBtn.classList.toggle("hidden", isLocked || (!upd.update_available && !upd.installing));
      updBtn.textContent = upd.installing
        ? "UPDATING..."
        : upd.latest_version
        ? `UPDATE v${upd.latest_version}`
        : "UPDATE READY";
    }

    if (settingsOpen) {
      syncSettingsModal(st);
    }
  };

  const renderUpdateBanner = (st) => {
    const upd = st?.updater;
    if (!upd || (!upd.update_available && !upd.installing)) return "";
    return `
      <div class="update-banner">
        <div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap;">
          <span class="tag tag-solid-crimson">NEW VERSION</span>
          <strong>ValTrack v${esc(upd.latest_version || "")}</strong>
          <span style="color:var(--text-sub)">${esc(upd.status_text || "Verified GitHub Release ready.")}</span>
        </div>
        <button id="btn-banner-install-update" class="btn btn-sm btn-crimson" type="button">
          ${upd.installing ? "INSTALLING UPDATE..." : "INSTALL &amp; RESTART"}
        </button>
      </div>
    `;
  };

  const renderWaitingHome = (st) => {
    const phase = st.client_phase || "NO_CLIENT";
    const isClientReady = phase === "CLIENT_READY";
    const cardCls = isClientReady ? "waiting-card ready" : "waiting-card offline";
    const title = isClientReady ? "RIOT CLIENT CONNECTED" : "WAITING FOR VALORANT";
    const sub =
      st.detail ||
      (isClientReady
        ? "Launch VALORANT to view teammate ranks, live side telemetry & match scouting."
        : "Launch Riot Client / VALORANT to view teammate ranks, live side telemetry & match scouting.");

    const riotBoxCls = isClientReady ? "wait-stat-box teal" : "wait-stat-box";
    const riotValTxt = isClientReady ? "Connected" : "Offline";
    const assetsReady = Boolean(st.status?.assets_ready);
    const assetBoxCls = assetsReady ? "wait-stat-box teal" : "wait-stat-box";
    const assetValTxt = assetsReady ? "Ready" : st.status?.asset_status || "Syncing...";

    return `
      <div class="waiting-center" style="flex-direction:column;gap:14px;">
        <div style="width:700px;max-width:92vw;">${renderUpdateBanner(st)}</div>
        <section class="${cardCls}">
          <svg class="waiting-emblem" viewBox="0 0 120 120" aria-hidden="true">
            <polygon points="60,8 106,34 106,86 60,112 14,86 14,34" fill="#0B0E14" stroke="rgba(255,255,255,0.35)" stroke-width="2.2" />
            <path d="M27,42 L60,72 L93,42 L84,54 L60,79 L36,54 Z" fill="#F43F5E" />
            <path d="M36,61 L60,83 L84,61 L75,73 L60,92 L45,73 Z" fill="#F43F5E" />
          </svg>
          <h1 class="waiting-title">${esc(title)}</h1>
          <p class="waiting-sub">${esc(sub)}</p>
          <div class="waiting-stats-grid">
            <div class="${riotBoxCls}">
              <span class="wait-stat-lbl">RIOT CLIENT</span>
              <span class="wait-stat-val">${esc(riotValTxt)}</span>
            </div>
            <div class="${assetBoxCls}">
              <span class="wait-stat-lbl">ASSETS</span>
              <span class="wait-stat-val">${esc(assetValTxt)}</span>
            </div>
          </div>
          <div class="waiting-actions">
            <button id="btn-wait-poll" class="btn btn-crimson" type="button">CHECK CLIENT</button>
            <button id="btn-wait-settings" class="btn" type="button">SETTINGS</button>
          </div>
        </section>
      </div>
    `;
  };

  const renderAuthGate = (st) => {
    const auth = st?.auth || {};
    const busy = Boolean(auth.checking);
    const emailVal = authEmailDraft !== null ? authEmailDraft : auth.email || "";
    const apiVal = authApiUrlDraft !== null ? authApiUrlDraft : auth.api_url || st?.settings?.license_api_url || "";
    const hwidShort = auth.device_id ? `${auth.device_id.slice(0, 12)}...${auth.device_id.slice(-4)}` : "Pending";
    const statusMsg = auth.status_text || st?.detail || "Sign in with your ValTrack subscription account to unlock live match intelligence.";

    return `
      <div class="waiting-center">
        <section class="auth-gate-card">
          <div class="auth-head">
            <svg class="waiting-emblem" style="width:54px;height:54px;margin-bottom:0;flex-shrink:0;" viewBox="0 0 120 120" aria-hidden="true">
              <polygon points="60,8 106,34 106,86 60,112 14,86 14,34" fill="#0B0E14" stroke="rgba(255,255,255,0.4)" stroke-width="2.5" />
              <path d="M27,42 L60,72 L93,42 L84,54 L60,79 L36,54 Z" fill="#F43F5E" />
              <path d="M36,61 L60,83 L84,61 L75,73 L60,92 L45,73 Z" fill="#F43F5E" />
            </svg>
            <div style="text-align:left;">
              <h1 class="waiting-title" style="font-size:24px;margin-bottom:4px;">VALTRACK SUBSCRIPTION ACCESS</h1>
              <p class="waiting-sub" style="margin:0;">Account-locked license &amp; IP/HWID verification required before Riot API polling unlocks.</p>
            </div>
          </div>

          <div class="auth-tabs">
            <button type="button" class="btn btn-sm ${authTab === "login" ? "btn-active" : ""}" data-auth-tab="login">ACCOUNT SIGN IN</button>
            <button type="button" class="btn btn-sm ${authTab === "token" ? "btn-active" : ""}" data-auth-tab="token">SIGNED LICENSE TOKEN</button>
          </div>

          <div class="auth-status-banner tnum">${esc(statusMsg)}</div>

          ${
            authTab === "login"
              ? `<div class="auth-form">
                   <div class="modal-two-col">
                     <div class="modal-field-row">
                       <label for="auth-email" class="modal-field-lbl">SUBSCRIBER EMAIL</label>
                       <input id="auth-email" class="field-input" type="email" placeholder="you@domain.com" value="${esc(emailVal)}" />
                     </div>
                     <div class="modal-field-row">
                       <label for="auth-secret" class="modal-field-lbl">PASSWORD OR LICENSE SECRET</label>
                       <input id="auth-secret" class="field-input" type="password" placeholder="Enter account password or license key" value="${esc(authSecretDraft)}" />
                     </div>
                   </div>
                   <div class="modal-field-row">
                     <label for="auth-api-url" class="modal-field-lbl">VALTRACK SERVER API URL (BLANK UNTIL WEBSITE DEPLOYED)</label>
                     <input id="auth-api-url" class="field-input" type="text" placeholder="https://api.yourdomain.com" value="${esc(apiVal)}" />
                   </div>
                 </div>`
              : `<div class="auth-form">
                   <div class="modal-field-row">
                     <label for="auth-token" class="modal-field-lbl">ECDSA P-256 SIGNED LICENSE TOKEN (VT1....)</label>
                     <input id="auth-token" class="field-input" type="text" placeholder="VT1.eyJlbWFpbCI6..." value="${esc(authTokenDraft)}" />
                   </div>
                   <div class="modal-field-row">
                     <label for="auth-api-url" class="modal-field-lbl">OPTIONAL SERVER API URL (FOR HEARTBEAT &amp; UPDATES)</label>
                     <input id="auth-api-url" class="field-input" type="text" placeholder="https://api.yourdomain.com" value="${esc(apiVal)}" />
                   </div>
                 </div>`
          }

          <div class="auth-hwid-strip tnum">
            <span>HWID: <strong style="color:var(--text)">${esc(hwidShort)}</strong></span>
            <span>IP BIND: <strong style="color:var(--ally-slate)">${esc(auth.ip_hint || "On server sign-in")}</strong></span>
            <span>SERVER: <strong style="color:${auth.has_server_api ? "var(--ally-slate)" : "var(--gold)"}">${auth.has_server_api ? "CONFIGURED" : "LOCAL / OFFLINE TOKEN"}</strong></span>
          </div>

          <div class="auth-actions">
            <div style="display:flex;gap:8px;flex-wrap:wrap;">
              ${
                authTab === "login"
                  ? `<button id="btn-auth-submit" class="btn btn-crimson" type="button" ${busy ? "disabled" : ""}>${busy ? "VERIFYING..." : "SIGN IN &amp; BIND DEVICE"}</button>`
                  : `<button id="btn-auth-activate" class="btn btn-crimson" type="button" ${busy ? "disabled" : ""}>${busy ? "VERIFYING..." : "ACTIVATE LICENSE TOKEN"}</button>`
              }
              <button id="btn-auth-checkout" class="btn btn-ally" type="button">BUY SUBSCRIPTION</button>
            </div>
            <button id="btn-auth-settings" class="btn btn-sm" type="button">SETTINGS</button>
          </div>
        </section>
      </div>
    `;
  };

  const renderCareerHub = (hub, st) => {
    const fullName = hub.my_name
      ? hub.my_tag
        ? `${hub.my_name}#${hub.my_tag}`
        : hub.my_name
      : "Unknown Agent";
    const tierCol = hexCss(hub.current_rank_color_hex, "var(--text)");
    const rrVal = hub.current_rr !== null && hub.current_rr !== undefined ? hub.current_rr : null;
    const rrPct = rrVal !== null ? Math.min(100, Math.max(0, rrVal)) : 0;

    const wrTxt =
      hub.games && hub.wins !== null && hub.wins !== undefined && hub.win_rate !== null
        ? `${hub.win_rate}% WR (${hub.wins}W - ${Math.max(0, hub.games - hub.wins)}L • ${hub.games}G)`
        : "No ranked act data yet";

    const dodgeHtml = hub.last_dodge
      ? `<div class="dodge-banner">
           <div style="display:flex;align-items:center;gap:10px;flex-wrap:wrap">
             <span class="tag tag-solid-crimson">MATCH DODGED</span>
             <strong>${esc(hub.last_dodge.map_name)} (${esc(hub.last_dodge.side_label)})</strong>
             <span style="color:var(--text-sub)">${esc(hub.last_dodge.queue_name)} • ${hub.last_dodge.locked_count}/${hub.last_dodge.total_count} locked</span>
           </div>
           <button id="btn-dismiss-dodge" class="btn btn-sm" type="button">DISMISS</button>
         </div>`
      : "";

    const formHtml = hub.form
      ? `<div class="form-strip">
           <div class="form-pips">
             <span class="mono" style="font-size:10px;color:var(--text-muted);margin-right:4px;">FORM</span>
             ${(hub.form.recent_wins || [])
               .slice(0, 6)
               .map((w) => `<span class="wl-pip ${w ? "w" : "l"}">${w ? "W" : "L"}</span>`)
               .join("")}
             ${
               hub.form.streak_count >= 2
                 ? `<span class="tag ${hub.form.streak_is_win ? "tag-ally" : "tag-crimson"}">${hub.form.streak_count}${hub.form.streak_is_win ? "W" : "L"} STREAK</span>`
                 : ""
             }
           </div>
           <div class="form-avgs tnum">
             ${[
               hub.form.avg_kd > 0 ? `${hub.form.avg_kd.toFixed(2)} K/D` : "",
               hub.form.avg_acs > 0 ? `${hub.form.avg_acs} ACS` : "",
               hub.form.avg_hs_pct > 0 ? `${Math.round(hub.form.avg_hs_pct)}% HS` : "",
             ]
               .filter(Boolean)
               .join("  •  ")}
           </div>
         </div>`
      : "";

    const partyMembersHtml =
      hub.party_members && hub.party_members.length > 0
        ? `<div class="party-list">
             ${hub.party_members
               .slice(0, 5)
               .map((pm) => {
                 const pname = pm.name ? (pm.tag ? `${pm.name}#${pm.tag}` : pm.name) : `Player ${(pm.puuid || "").slice(0, 6)}`;
                 return `<div class="party-row">
                   <div class="party-row-l">
                     ${pm.rank_img ? `<img decoding="async" src="${esc(pm.rank_img)}" data-err-retry="1" />` : ""}
                     <strong style="color:${pm.is_me ? "var(--text)" : "var(--text-sub)"}">${esc(pname)}</strong>
                     ${pm.is_owner ? `<span class="tag tag-gold tag-xs">HOST</span>` : ""}
                   </div>
                   <div class="party-row-r">
                     <span style="color:var(--text-sub)">${esc(pm.rank_name)}</span>
                     <span style="font-weight:700;color:${pm.is_ready ? "var(--ally-slate)" : "var(--text-muted)"}">${pm.is_ready ? "READY" : "IDLE"}</span>
                   </div>
                 </div>`;
               })
               .join("")}
           </div>`
        : `<div class="solo-banner">
             <span>Solo Queue / Lobby Ready</span>
             <span class="tag">${esc((hub.party_queue_name || "Competitive").toUpperCase())}</span>
           </div>`;

    const pingsHtml =
      hub.pings && hub.pings.length > 0
        ? `<div class="pings-row">
             ${hub.pings
               .slice(0, 4)
               .map((p) => {
                 const col =
                   p.ping_ms < 45 ? "var(--ally-slate)" : p.ping_ms <= 85 ? "var(--gold)" : "var(--crimson)";
                 const pct = Math.min(100, Math.max(10, Math.round((p.ping_ms / 130) * 100)));
                 return `<div class="ping-tile">
                   <div class="ping-top">
                     <span style="color:var(--text-sub)">${esc(shortCity(p.city))}</span>
                     <span class="mono tnum" style="color:${col}">${p.ping_ms}ms</span>
                   </div>
                   <div class="ping-bar"><div class="ping-bar-fill" style="width:${pct}%;background:${col}"></div></div>
                 </div>`;
               })
               .join("")}
           </div>`
        : "";

    const nmItems = Array.isArray(hub.night_market) ? hub.night_market : [];
    const storeSectionHtml =
      hub.wallet || (hub.daily_store && hub.daily_store.length > 0) || nmItems.length > 0
        ? `<section class="panel">
             <div class="panel-hdr">
               <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
                 <span class="panel-title">DAILY STORE</span>
                 ${
                   hub.store_remaining_secs !== null && hub.store_remaining_secs !== undefined
                     ? `<span class="tag">RESETS ${fmtDuration(hub.store_remaining_secs)}</span>`
                     : ""
                 }
               </div>
               ${
                 hub.wallet
                   ? `<div class="wallet-row">
                        <div class="currency-pill">${hub.wallet.vp_img ? `<img decoding="async" src="${esc(hub.wallet.vp_img)}" data-err-retry="1" />` : ""}<span class="tnum">${fmtComma(hub.wallet.vp)}</span><span style="color:var(--crimson)">VP</span></div>
                        <div class="currency-pill">${hub.wallet.rp_img ? `<img decoding="async" src="${esc(hub.wallet.rp_img)}" data-err-retry="1" />` : ""}<span class="tnum">${fmtComma(hub.wallet.radianite)}</span><span style="color:var(--text-sub)">RP</span></div>
                        <div class="currency-pill">${hub.wallet.kc_img ? `<img decoding="async" src="${esc(hub.wallet.kc_img)}" data-err-retry="1" />` : ""}<span class="tnum">${fmtComma(hub.wallet.kingdom_credits)}</span><span style="color:var(--ally-slate)">KC</span></div>
                      </div>`
                   : ""
               }
             </div>
             ${
               hub.daily_store && hub.daily_store.length > 0
                 ? `<div class="store-grid">
                      ${hub.daily_store
                        .slice(0, 4)
                        .map((o) => {
                          const rar = hexCss(o.rarity_color_hex, "#4a6584");
                          return `<div class="offer-card" style="--rar:${rar}">
                            <div class="offer-head">
                              <span class="offer-weapon">${esc(o.weapon_name)}</span>
                              ${o.vp_cost > 0 ? `<span class="offer-price tnum">${fmtComma(o.vp_cost)} VP</span>` : ""}
                            </div>
                            ${o.icon_img ? `<img class="offer-img" decoding="async" src="${esc(o.icon_img)}" data-err-retry="1" />` : `<div class="offer-img"></div>`}
                            <div class="offer-name" title="${esc(o.skin_name)}">${esc(o.skin_name)}</div>
                          </div>`;
                        })
                        .join("")}
                    </div>`
                 : ""
             }
             ${
               nmItems.length > 0
                 ? `<div class="panel-hdr" style="margin-top:4px;">
                      <div style="display:flex;align-items:center;gap:8px;">
                        <span class="panel-title">NIGHT.MARKET</span>
                        <span class="tag tag-gold">${hub.night_market_remaining_secs ? "ENDS " + fmtDuration(hub.night_market_remaining_secs) : nmItems.length + " OFFERS"}</span>
                      </div>
                    </div>
                    <div class="nightmarket-grid">
                      ${nmItems
                        .map((o) => {
                          const rar = hexCss(o.rarity_color_hex, "#D9A441");
                          return `<div class="offer-card" style="--rar:${rar}">
                            <div class="offer-head">
                              <span class="offer-weapon">${esc(o.weapon_name)} • -${o.discount_pct}%</span>
                              <span class="offer-price tnum"><span class="price-strike">${fmtComma(o.base_vp)}</span>${fmtComma(o.discount_vp)} VP</span>
                            </div>
                            ${o.icon_img ? `<img class="offer-img" loading="lazy" decoding="async" src="${esc(o.icon_img)}" data-err-retry="1" />` : `<div class="offer-img"></div>`}
                            <div class="offer-name" title="${esc(o.skin_name)}">${esc(o.skin_name)}</div>
                          </div>`;
                        })
                        .join("")}
                    </div>`
                 : ""
             }
           </section>`
        : "";

    const renderScoreboardTeam = (title, players, accent) => `
      <div>
        <div class="sb-team-head">
          <span style="color:${accent}">${esc(title)}</span>
          <span class="sb-num">ACS</span>
          <span class="sb-num">K / D / A</span>
          <span class="sb-num">ADR</span>
          <span class="sb-num">KAST</span>
          <span class="sb-num">HS%</span>
          <span class="sb-num">FB</span>
          <span class="sb-num">MK</span>
          <span class="sb-num">CL</span>
        </div>
        ${(players || [])
          .map((p) => {
            const pName = p.tag ? `${p.name}#${p.tag}` : p.name;
            const rcol = hexCss(p.rank_color_hex, "var(--text-sub)");
            const mkTxt = p.multikills > 0 ? (p.best_multikill >= 3 ? `${p.multikills} (${p.best_multikill}K)` : String(p.multikills)) : "0";
            return `<div class="sb-row ${p.is_me ? "me" : ""}">
                <div class="sb-player">
                  ${p.agent_img ? `<img class="ag" src="${esc(p.agent_img)}" data-err-retry="1" />` : `<span class="ag ag-empty"></span>`}
                  ${p.rank_img ? `<img class="rk" src="${esc(p.rank_img)}" data-err-retry="1" />` : `<span class="rk rk-empty"></span>`}
                  <span style="color:${p.is_me ? "var(--text)" : rcol}">${esc(pName)}</span>
                </div>
              <span class="sb-num sb-acs">${p.acs}</span>
              <span class="sb-num">${p.kills}/${p.deaths}/${p.assists}</span>
              <span class="sb-num" style="color:var(--text-sub)">${p.adr ?? 0}</span>
              <span class="sb-num" style="color:var(--text-sub)">${p.kast_pct ?? 0}%</span>
              <span class="sb-num" style="color:var(--text-sub)">${p.hs_pct}%</span>
              <span class="sb-num" style="color:${p.first_bloods >= 3 ? "var(--gold)" : "var(--text-sub)"}">${p.first_bloods}</span>
              <span class="sb-num" style="color:${p.best_multikill >= 4 ? "var(--gold)" : "var(--text-sub)"}">${esc(mkTxt)}</span>
              <span class="sb-num" style="color:${p.clutches > 0 ? "var(--ally-slate)" : "var(--text-sub)"}">${p.clutches ?? 0}</span>
            </div>`;
          })
          .join("")}
      </div>`;

    const renderScoreboardRounds = (sb) => {
      const rounds = Array.isArray(sb.rounds) ? sb.rounds : [];
      if (!rounds.length) {
        return `<div style="padding:8px;color:var(--text-muted)">Per-round economy breakdown unavailable.</div>`;
      }
      const activeRound = rounds.find((r) => r.round_num === selectedRoundNum) || rounds[0];
      return `
        <div class="rounds-strip">
          ${rounds
            .map((r) => {
              const isAct = activeRound && activeRound.round_num === r.round_num;
              const rcol = r.ally_won ? "var(--ally-slate)" : "var(--crimson)";
              return `<button type="button" class="round-pill ${isAct ? "active" : ""}" data-round-num="${r.round_num}" style="--rcol:${rcol}">
                <div class="round-pill-top">
                  <span>R${r.round_num}</span>
                  <span style="color:${rcol}">${r.ally_won ? "W" : "L"}${r.plant_site ? " • " + esc(r.plant_site) : ""}</span>
                </div>
                <div class="round-pill-buy">${esc(r.ally_buy_tier)}</div>
              </button>`;
            })
            .join("")}
        </div>
        ${
          activeRound
            ? `<div class="round-detail-bar">
                 <div>
                   <strong style="color:${activeRound.ally_won ? "var(--ally-slate)" : "var(--crimson)"};font-family:var(--font-display)">ROUND ${activeRound.round_num} — ${activeRound.ally_won ? "VICTORY" : "DEFEAT"}</strong>
                   <span style="color:var(--text-sub);margin-left:8px">${esc(activeRound.result_code)}</span>
                 </div>
                 <div style="display:flex;gap:14px;flex-wrap:wrap;color:var(--text-sub)">
                   <span>BUY: <strong style="color:var(--text)">${esc(activeRound.ally_buy_tier)}</strong> vs <strong>${esc(activeRound.enemy_buy_tier)}</strong></span>
                   <span>ECON: <strong style="color:var(--ally-slate)">${fmtComma(activeRound.ally_loadout_val)}</strong> vs <strong style="color:var(--crimson)">${fmtComma(activeRound.enemy_loadout_val)}</strong></span>
                   ${activeRound.plant_site ? `<span>PLANT: <strong style="color:var(--gold)">Site ${esc(activeRound.plant_site)}</strong></span>` : ""}
                   <span>YOU: <strong style="color:var(--text)">${activeRound.my_kills}K${activeRound.my_died ? " (Died)" : ""}</strong>${activeRound.my_weapon_name ? ` [${esc(activeRound.my_weapon_name)}]` : ""}</span>
                 </div>
               </div>`
            : ""
        }`;
    };

    const renderScoreboardHeatmap = (sb, m) => {
      const allKills = Array.isArray(sb.kill_pins) ? sb.kill_pins : [];
      if (!allKills.length) {
        return `<div style="padding:8px;color:var(--text-muted)">2D coordinate kill telemetry unavailable.</div>`;
      }
      const roundsSet = [...new Set(allKills.map((k) => k.round_num))].sort((a, b) => a - b);
      const filtered = allKills.filter((k) => {
        if (heatmapFilterSide === "ally" && !k.killer_is_ally) return false;
        if (heatmapFilterSide === "enemy" && k.killer_is_ally) return false;
        if (heatmapFilterRound !== "all" && String(k.round_num) !== String(heatmapFilterRound)) return false;
        return true;
      });
      return `
        <div class="meta-controls">
          <button type="button" class="btn btn-sm ${heatmapFilterSide === "all" ? "btn-crimson" : ""}" data-hm-side="all">ALL KILLS (${allKills.length})</button>
          <button type="button" class="btn btn-sm ${heatmapFilterSide === "ally" ? "btn-crimson" : ""}" data-hm-side="ally">ALLY KILLS</button>
          <button type="button" class="btn btn-sm ${heatmapFilterSide === "enemy" ? "btn-crimson" : ""}" data-hm-side="enemy">ENEMY KILLS</button>
          <select id="hm-round-sel" class="compact-select">
            <option value="all" ${heatmapFilterRound === "all" ? "selected" : ""}>All Rounds</option>
            ${roundsSet.map((rn) => `<option value="${rn}" ${String(heatmapFilterRound) === String(rn) ? "selected" : ""}>Round ${rn}</option>`).join("")}
          </select>
        </div>
        <div class="killmap-layout">
          <div class="radar-stage">
            ${sb.map_radar_img ? `<img decoding="async" src="${esc(sb.map_radar_img)}" alt="${esc(m.map_name)}" data-err-retry="1" />` : ""}
            <svg class="radar-svg" viewBox="0 0 1000 1000">
              <defs>
                <marker id="hm-atk" viewBox="0 0 10 10" refX="7" refY="5" markerWidth="4" markerHeight="4" orient="auto-start-reverse">
                  <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#F43F5E" />
                </marker>
                <marker id="hm-ally" viewBox="0 0 10 10" refX="7" refY="5" markerWidth="4" markerHeight="4" orient="auto-start-reverse">
                  <path d="M 0 1.5 L 9 5 L 0 8.5 z" fill="#22D3EE" />
                </marker>
              </defs>
              ${filtered
                .map((k) => {
                  const col = k.killer_is_ally ? "#22D3EE" : "#F43F5E";
                  const markerId = k.killer_is_ally ? "url(#hm-ally)" : "url(#hm-atk)";
                  const [vx, vy] = [k.victim_uv[0] * 1000, k.victim_uv[1] * 1000];
                  const hasKiller = Array.isArray(k.killer_uv) && k.killer_uv.length === 2;
                  const [kx, ky] = hasKiller ? [k.killer_uv[0] * 1000, k.killer_uv[1] * 1000] : [vx, vy];
                  return `
                    ${hasKiller ? `<line x1="${kx.toFixed(1)}" y1="${ky.toFixed(1)}" x2="${vx.toFixed(1)}" y2="${vy.toFixed(1)}" stroke="${col}" stroke-width="3.2" stroke-opacity="0.72" marker-end="${markerId}" />` : ""}
                    <circle cx="${vx.toFixed(1)}" cy="${vy.toFixed(1)}" r="8" fill="none" stroke="#F1F5F9" stroke-width="2.5" opacity="0.85" />
                    <circle cx="${kx.toFixed(1)}" cy="${ky.toFixed(1)}" r="${k.is_first_blood ? 12 : 9}" fill="${col}" stroke="${k.is_first_blood ? "#F59E0B" : "#0B0E14"}" stroke-width="${k.is_first_blood ? 4 : 3}" data-hm-kill-round="${k.round_num}" style="cursor:pointer">
                      <title>R${k.round_num}: ${esc(k.killer_name || "Player")} → ${esc(k.victim_name || "Player")} [${esc(k.weapon_name)}]${k.victim_callout ? ` at ${esc(k.victim_callout)}` : ""}${k.round_time_secs !== null && k.round_time_secs !== undefined ? ` (${k.round_time_secs}s)` : ""}</title>
                    </circle>`;
                })
                .join("")}
            </svg>
          </div>
          <div class="kill-list-panel">
            ${filtered
              .slice(0, 60)
              .map(
                (k) => `<div class="kill-feed-row ${String(heatmapFilterRound) === String(k.round_num) ? "active" : ""}" data-hm-kill-round="${k.round_num}">
                  <div style="display:flex;align-items:center;gap:6px;min-width:0;">
                    <span class="tag tag-xs">R${k.round_num}${k.round_time_secs !== null && k.round_time_secs !== undefined ? ` • ${k.round_time_secs}s` : ""}</span>
                    ${k.killer_agent_img ? `<img loading="lazy" decoding="async" src="${esc(k.killer_agent_img)}" style="width:18px;height:18px;flex-shrink:0;" data-err-hide="1" />` : ""}
                    <strong style="color:${k.killer_is_ally ? "var(--ally-slate)" : "var(--crimson)"};white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${esc(k.killer_name || "Player")}</strong>
                    <span style="color:var(--text-muted)">→</span>
                    <span style="white-space:nowrap;overflow:hidden;text-overflow:ellipsis;">${esc(k.victim_name || "Player")}</span>
                    ${k.victim_callout ? `<span class="tag tag-gold tag-xs">${esc(k.victim_callout)}</span>` : ""}
                  </div>
                  <div style="display:flex;align-items:center;gap:5px;flex-shrink:0;">
                    ${k.is_first_blood ? `<span class="tag tag-gold tag-xs">FB</span>` : ""}
                    <span class="tag tag-xs">${esc(k.weapon_name)}</span>
                  </div>
                </div>`
              )
              .join("")}
          </div>
        </div>`;
    };

    const matchesHtml =
      hub.recent_matches && hub.recent_matches.length > 0
        ? `<div class="recent-list">
             <div class="recent-head recent-cols">
               <span class="recent-hdr-match">MATCH</span>
               <span class="recent-hdr-rank">RANK</span>
               <span class="recent-hdr-c">RR</span>
               <span class="recent-hdr-c">SCORE</span>
               <span class="recent-hdr-c">K / D / A</span>
               <span class="recent-hdr-c">ACS / HS%</span>
               <span class="recent-hdr-r">RR CHANGE</span>
               <span></span>
             </div>
             ${hub.recent_matches
               .map((m, idx) => {
                 const winCol = m.won === true ? "var(--ally-slate)" : m.won === false ? "var(--crimson)" : "var(--text-muted)";
                 const hasSb = Boolean(m.scoreboard);
                 const isExp = hasSb && expandedMatch === m.match_id;
                 const deltaTxt = m.rr_delta >= 0 ? `+${m.rr_delta} RR` : `${m.rr_delta} RR`;
                 const deltaCls = m.rr_delta > 0 ? "tag-ally" : m.rr_delta < 0 ? "tag-crimson" : "";
                 const lazyAttr = idx > 2 ? 'loading="lazy" decoding="async"' : 'decoding="async"';
                 const hasPerf =
                   (m.acs !== null && m.acs !== undefined) || (m.hs_pct !== null && m.hs_pct !== undefined);
                 return `<div class="recent-wrap">
                   <div class="recent-row recent-cols ${hasSb ? "clickable" : ""}" data-match-id="${esc(m.match_id)}" style="--win-col:${winCol}">
                     ${m.agent_img ? `<img class="recent-agent" ${lazyAttr} src="${esc(m.agent_img)}" data-err-retry="1" data-err-fb="${esc((m.map_name || "AG").slice(0, 2).toUpperCase())}" data-err-cls="recent-agent agent-empty" />` : `<div class="recent-agent agent-empty">${esc((m.map_name || "?").slice(0, 2).toUpperCase())}</div>`}
                     ${m.map_list_img ? `<img class="recent-map-thumb" ${lazyAttr} src="${esc(m.map_list_img)}" data-err-retry="1" />` : `<div class="recent-map-thumb"></div>`}
                     <div class="recent-map-txt">
                       <strong>${esc(m.map_name)}</strong>
                       <span>${esc(m.queue_name)}</span>
                     </div>
                     <div class="recent-rank">
                       ${m.rank_img ? `<img ${lazyAttr} src="${esc(m.rank_img)}" data-err-retry="1" />` : `<span class="recent-rank-empty"></span>`}
                       <strong>${esc(m.rank_after)}</strong>
                     </div>
                     <div class="recent-rr-cur tnum">${m.rr_after} RR</div>
                     <div class="recent-score tnum" style="color:${winCol}">${esc(m.score_text || "—")}</div>
                     <div class="recent-kda tnum">${esc(m.kda_text || "—")}</div>
                     <div class="recent-perf tnum">
                       ${
                         hasPerf
                           ? `${m.acs !== null && m.acs !== undefined ? `<span>${m.acs} ACS</span>` : "<span>—</span>"}
                              ${m.hs_pct !== null && m.hs_pct !== undefined ? `<span>${m.hs_pct}% HS</span>` : ""}`
                           : `<span class="recent-empty-cell">—</span>`
                       }
                     </div>
                     <div class="recent-rr">
                       ${m.perf_bonus > 0 ? `<span class="tag tag-gold">+${m.perf_bonus} BONUS</span>` : ""}
                       <span class="tag recent-rr-tag ${deltaCls}">${deltaTxt}</span>
                     </div>
                     <div class="chev">${hasSb ? (isExp ? "▾" : "▸") : `<span style="opacity:0.28">—</span>`}</div>
                   </div>
                   ${
                     isExp && m.scoreboard
                       ? `<div class="scoreboard-box">
                            <div class="panel-hdr" style="border-bottom:1px solid var(--line);padding-bottom:6px;">
                              <div style="display:flex;gap:6px;flex-wrap:wrap;">
                                <button type="button" class="btn btn-sm ${matchSubTab === "scoreboard" ? "btn-crimson" : ""}" data-sb-tab="scoreboard">SCOREBOARD</button>
                                <button type="button" class="btn btn-sm ${matchSubTab === "rounds" ? "btn-crimson" : ""}" data-sb-tab="rounds">ROUNDS &amp; ECON (${(m.scoreboard.rounds || []).length})</button>
                                <button type="button" class="btn btn-sm ${matchSubTab === "heatmap" ? "btn-crimson" : ""}" data-sb-tab="heatmap">2D KILL HEATMAP (${(m.scoreboard.kill_pins || []).length})</button>
                              </div>
                              <div style="display:flex;align-items:center;gap:10px;">
                                <span class="mono" style="font-size:10.5px;color:var(--text-sub)">${esc(m.map_name.toUpperCase())} • ${m.scoreboard.ally_rounds} - ${m.scoreboard.enemy_rounds}</span>
                              </div>
                            </div>
                            ${
                              matchSubTab === "rounds"
                                ? renderScoreboardRounds(m.scoreboard)
                                : matchSubTab === "heatmap"
                                ? renderScoreboardHeatmap(m.scoreboard, m)
                                : `<div class="sb-teams-grid">
                                     ${renderScoreboardTeam(`ALLY TEAM (${m.scoreboard.ally_rounds})`, m.scoreboard.allies, "var(--ally-slate)")}
                                     ${renderScoreboardTeam(`ENEMY TEAM (${m.scoreboard.enemy_rounds})`, m.scoreboard.enemies, "var(--crimson)")}
                                   </div>`
                            }
                          </div>`
                       : ""
                   }
                 </div>`;
               })
               .join("")}
           </div>`
        : `<div class="enemy-hidden-box">No recent competitive matches found yet.</div>`;

    const sess = hub.session;
    const topAgents = Array.isArray(hub.top_agents) ? hub.top_agents : [];
    const sessionMasteryHtml =
      sess || topAgents.length > 0
        ? `<div class="session-mastery-grid">
             ${
               sess
                 ? `<section class="panel">
                      <div class="panel-hdr">
                        <span class="panel-title">TODAY'S SESSION</span>
                        <span class="tag ${sess.net_rr >= 0 ? "tag-ally" : "tag-crimson"}">${sess.net_rr >= 0 ? `+${sess.net_rr}` : sess.net_rr} RR</span>
                      </div>
                      <div class="session-stats-row">
                        <div class="session-metric"><strong>${sess.matches}</strong><span>MATCHES</span></div>
                        <div class="session-metric"><strong style="color:var(--ally-slate)">${sess.wins}W - ${sess.losses}L</strong><span>RECORD</span></div>
                        <div class="session-metric"><strong>${sess.avg_acs}</strong><span>AVG ACS</span></div>
                      </div>
                    </section>`
                 : ""
             }
             ${
               topAgents.length > 0
                 ? `<section class="panel">
                      <div class="panel-hdr"><span class="panel-title">TOP AGENTS (RECENT)</span></div>
                      <div class="mastery-list">
                        ${topAgents
                          .slice(0, 4)
                          .map((a) => {
                            const wr = Math.round((a.wins * 100) / Math.max(1, a.games));
                            return `<div class="mastery-pill">
                              ${a.agent_img ? `<img src="${esc(a.agent_img)}" data-err-retry="1" data-err-fb="${esc((a.agent_name || "AG").slice(0, 2).toUpperCase())}" data-err-cls="agent-empty" />` : ""}
                              <div>
                                <strong>${esc(a.agent_name)}</strong>
                                <span>${a.games}G • ${wr}% WR • ${a.avg_acs} ACS • ${a.avg_kd.toFixed(2)} KD</span>
                              </div>
                            </div>`;
                          })
                          .join("")}
                      </div>
                    </section>`
                 : ""
             }
           </div>`
        : "";

    return `
      <div class="stage-wrap">
        ${renderUpdateBanner(st)}
        ${dodgeHtml}
        <div class="career-top-grid">
          <section class="panel" style="--tier-col:${tierCol}">
            <div class="career-hero-main">
              ${hub.my_card_wide_img ? `<img class="hero-card-portrait" src="${esc(hub.my_card_wide_img)}" data-err-hide="1" />` : ""}
              ${hub.current_rank_img ? `<img class="hero-rank-emblem" src="${esc(hub.current_rank_img)}" data-err-retry="1" />` : ""}
              <div class="hero-meta">
                <div class="hero-name-row">
                  <span class="hero-name">${esc(fullName)}</span>
                  ${hub.my_level ? `<span class="tag">LV ${hub.my_level}</span>` : ""}
                  ${hub.my_title ? `<span class="tag tag-gold">${esc(hub.my_title)}</span>` : ""}
                </div>
                <div class="hero-rank-row">
                  <span class="hero-rank-label">${esc(hub.current_rank_name)}</span>
                  ${rrVal !== null ? `<span class="hero-rr-txt tnum">${rrVal} / 100 RR</span>` : ""}
                  ${hub.leaderboard ? `<span class="tag tag-gold">#${hub.leaderboard}</span>` : ""}
                </div>
                <div class="rr-track"><div class="rr-fill" style="width:${rrPct}%"></div></div>
                <div class="hero-substats">
                  <span class="peak-wrap">
                    ${hub.peak_rank_img ? `<img decoding="async" src="${esc(hub.peak_rank_img)}" data-err-hide="1" />` : ""}
                    PEAK: ${esc((hub.peak_rank_name || "Unranked").toUpperCase())}
                  </span>
                  <span>${esc(wrTxt)}</span>
                </div>
              </div>
            </div>
            ${formHtml}
          </section>

          <section class="panel">
            <div class="panel-hdr">
              <span class="panel-title">PARTY &amp; PINGS</span>
              <span class="tag ${hub.party_state === "MATCHMAKING" ? "tag-crimson" : "tag-ally"}">${esc((hub.party_queue_name || "COMPETITIVE").toUpperCase())} • ${esc(hub.party_state)}</span>
            </div>
            ${partyMembersHtml}
            ${pingsHtml}
          </section>
        </div>

        ${sessionMasteryHtml}
        ${storeSectionHtml}

        <div class="panel">
          <div class="panel-hdr">
            <span class="panel-title">RECENT COMPETITIVE MATCHES</span>
            <span class="mono" style="font-size:10.5px;color:var(--text-muted)">CLICK MATCH FOR SCOREBOARD, ROUNDS &amp; HEATMAP</span>
          </div>
          ${matchesHtml}
        </div>
      </div>
    `;
  };

  const renderPopoutBar = (selectedPopoutPlayer, skinsEnabled) => {
    if (!selectedPopoutPlayer) return "";
    const p = selectedPopoutPlayer.player;
    const dispName = p.name_hidden
      ? "Incognito"
      : p.name
      ? p.tag
        ? `${p.name}#${p.tag}`
        : p.name
      : `Player ${(p.puuid || "").slice(0, 6)}`;
    const cardImg = p.card_wide_img || p.card_small_img;
    const seasonDetail = p.extended
      ? p.extended.wins !== null && p.extended.games !== null && p.extended.win_rate !== null
        ? `Act: ${p.extended.wins}W-${Math.max(0, p.extended.games - p.extended.wins)}L (${p.extended.win_rate}%) • Peak ${p.extended.peak_name}`
        : `Peak ${p.extended.peak_name}`
      : "Private act stats";

    const allWeapons = Array.isArray(p.loadout) ? p.loadout : [];
    const shownWeapons =
      skinBarCategory === "all"
        ? allWeapons
        : allWeapons.filter((w) => (w.category || "Other") === skinBarCategory);

    return `
      <section id="skin-popout-bar" class="skin-popout-bar">
        <div class="skin-popout-head">
          <div class="skin-popout-id">
            ${cardImg ? `<img class="drawer-card-art" decoding="async" src="${esc(cardImg)}" data-err-hide="1" />` : ""}
            <span class="drawer-id-name">${esc(dispName)}</span>
            ${p.player_title ? `<span class="tag tag-gold tag-xs">${esc(p.player_title)}</span>` : ""}
            <span class="drawer-id-sub">${esc(seasonDetail)}</span>
            <span class="tag tag-xs">${allWeapons.length} SKINS</span>
          </div>
          <div class="skin-popout-cats">
            ${
              skinsEnabled
                ? POPOUT_CATEGORIES.map(([catKey, catLbl]) => {
                    const cnt =
                      catKey === "all"
                        ? allWeapons.length
                        : allWeapons.filter((w) => (w.category || "Other") === catKey).length;
                    if (catKey !== "all" && cnt === 0) return "";
                    return `<button type="button" class="btn btn-xs ${skinBarCategory === catKey ? "btn-crimson" : ""}" data-skin-cat="${esc(catKey)}">${catLbl}</button>`;
                  }).join("")
                : ""
            }
            <button id="btn-close-skinbar" class="btn btn-xs" type="button">CLOSE (ESC)</button>
          </div>
        </div>
        ${
          skinsEnabled && shownWeapons.length > 0
            ? `<div id="skin-popout-scroll" class="skin-popout-scroll">
                 ${shownWeapons
                   .map((w) => {
                     const rar = hexCss(w.rarity_color_hex, "#3b526a");
                     return `<div class="gun-tile" style="${w.is_default ? "" : `--rar:${rar}`}" title="${esc(w.weapon_name)}: ${esc(w.skin_name)}">
                       <div class="gun-tile-top">
                         <span>${esc(w.weapon_name)}</span>
                         ${w.rarity_name ? `<span>${esc(w.rarity_name)}</span>` : ""}
                       </div>
                       ${w.icon_img ? `<img decoding="async" src="${esc(w.icon_img)}" data-err-retry="1" />` : `<div style="height:30px"></div>`}
                       <div class="gun-tile-name">${esc(w.skin_name)}</div>
                     </div>`;
                   })
                   .join("")}
               </div>`
            : `<div class="drawer-id-sub" style="padding:4px 0;">${skinsEnabled ? "No equipped weapon skins exposed for this filter." : "Weapon skins are opted out in Settings."}</div>`
        }
      </section>
    `;
  };

  const renderPlayerRow = (p, teamPrefix, skinsEnabled) => {
    const gridColsCls = skinsEnabled ? "player-grid-cols" : "player-grid-cols no-skins";
    const rowKey = `${teamPrefix}:${p.puuid}`;
    const isSelected = expandedPlayer === rowKey;
    const lockCol =
      p.lock_state === "Locked"
        ? "var(--ally-slate)"
        : p.lock_state === "Selecting"
        ? "var(--gold)"
        : "var(--line)";
    const lockLbl = p.lock_state === "Locked" ? "LOCKED" : p.lock_state === "Selecting" ? "PICKING" : "IDLE";
    const roleTxt = p.agent_role ? `${lockLbl} • ${p.agent_role}` : lockLbl;
    const dispName = p.name_hidden
      ? "Incognito"
      : p.name
      ? p.tag
        ? `${p.name}#${p.tag}`
        : p.name
      : `Player ${(p.puuid || "").slice(0, 6)}`;
    const rankCol = hexCss(
      p.rank && p.rank.color_hex,
      p.rank && p.rank.ranked ? "var(--text)" : "var(--text-sub)"
    );
    const inlineWeapons = skinsEnabled ? (p.loadout || []).filter((w) => w.is_key_inline).slice(0, 4) : [];
    const hasDrawer =
      (skinsEnabled && p.loadout && p.loadout.length > 0) || Boolean(p.card_wide_img) || Boolean(p.player_title);

    const slotsHtml = skinsEnabled
      ? inlineWeapons.length > 0
        ? `<div class="col-loadout-inline">
             ${inlineWeapons
               .map((w) => {
                 const rar = hexCss(w.rarity_color_hex, "#3b526a");
                 return `<div class="skin-mini" style="${w.is_default ? "" : `--rar:${rar}`}" title="${esc(w.weapon_name)}: ${esc(w.skin_name)}">
                   <div class="skin-mini-top">${esc(shortWeaponTag(w.weapon_name))}</div>
                   ${w.icon_img ? `<img class="skin-mini-img" src="${esc(w.icon_img)}" data-err-retry="1" />` : `<div class="skin-mini-img"></div>`}
                   <div class="skin-mini-name">${esc(w.short_skin_name)}</div>
                 </div>`;
               })
               .join("")}
           </div>`
        : `<div class="muted-pill" style="justify-self:start">LOADOUT PRIVATE</div>`
      : "";

    const threatPills = [];
    const hasThreatStreak = Array.isArray(p.threats) && p.threats.some((t) => t.code === "STREAK");
    if (p.win_streak >= 2 && !hasThreatStreak) {
      threatPills.push(`<span class="tag tag-ally tag-xs">${p.win_streak}W</span>`);
    }
    if (Array.isArray(p.threats)) {
      p.threats.forEach((t) => {
        const cls =
          t.tone === "crimson"
            ? "tag-crimson"
            : t.tone === "gold" || t.tone === "amber"
            ? "tag-gold"
            : "tag-ally";
        threatPills.push(`<span class="tag ${cls} tag-xs" title="${esc(t.detail)}">${esc(t.label)}</span>`);
      });
    }
    if (p.encounter) {
      const tot = (p.encounter.times_with || 0) + (p.encounter.times_against || 0);
      if (tot > 0) {
        threatPills.push(`<span class="tag tag-xs">SEEN ${tot}x</span>`);
      }
    }

    return `
      <div class="player-row ${gridColsCls} ${p.is_me ? "me" : ""} ${isSelected ? "selected" : ""} ${hasDrawer ? "has-drawer" : ""}" data-player-key="${esc(rowKey)}" style="--lock-col:${lockCol}">
        <div class="col-agent">
          ${p.agent_img ? `<img class="agent-avatar" src="${esc(p.agent_img)}" data-err-retry="1" data-err-fb="${p.agent_name ? esc(p.agent_name.slice(0, 2).toUpperCase()) : "?"}" data-err-cls="agent-empty" />` : `<div class="agent-empty">${p.agent_name ? esc(p.agent_name.slice(0, 2).toUpperCase()) : "?"}</div>`}
          <div class="agent-info">
            <div class="agent-name ${p.agent_name ? "" : "dim"}">${esc((p.agent_name || "UNPICKED").toUpperCase())}</div>
            <div class="agent-role-line" style="color:${lockCol}">
              ${p.agent_role_img ? `<img src="${esc(p.agent_role_img)}" data-err-hide="1" />` : ""}
              <span>${esc(roleTxt)}</span>
            </div>
          </div>
        </div>

        <div class="col-ident">
          <div class="ident-top">
            <span class="ident-name">${esc(dispName)}</span>
            ${p.is_me ? `<span class="tag tag-solid-crimson tag-xs">YOU</span>` : ""}
          </div>
          <div class="ident-badges-row">
            ${p.level ? `<span class="lvl-txt">LV ${p.level}</span>` : `<span class="muted-pill">LV ?</span>`}
            ${p.is_captain ? `<span class="tag tag-gold tag-xs">CPT</span>` : ""}
            ${p.party ? `<span class="tag tag-ally tag-xs">STACK ${esc(p.party)}</span>` : ""}
            ${threatPills.join("")}
          </div>
        </div>

        <div class="col-rank">
          ${p.rank.icon_img ? `<img class="rank-icon" src="${esc(p.rank.icon_img)}" data-err-retry="1" />` : `<div class="rank-icon"></div>`}
          <div class="rank-top">
            <span class="rank-name" style="color:${rankCol}">${esc(p.rank.name)}</span>
            ${p.rank.leaderboard ? `<span class="tag tag-gold tag-xs">#${p.rank.leaderboard}</span>` : ""}
          </div>
        </div>

        <div class="col-rr">
          ${
            p.extended && p.extended.rr !== null && p.extended.rr !== undefined
              ? `<span class="rank-rr-txt tnum" style="color:${rankCol}">${p.extended.rr} RR</span>
                 <div class="mini-rr-bar"><div class="mini-rr-fill" style="width:${Math.min(100, Math.max(0, p.extended.rr))}%;background:${rankCol}"></div></div>`
              : `<span class="muted-pill">RR PRIVATE</span>`
          }
        </div>

        <div class="col-peak">
          ${
            p.extended
              ? `<div class="peak-line">
                   ${p.extended.peak_img ? `<img decoding="async" src="${esc(p.extended.peak_img)}" data-err-hide="1" />` : ""}
                   <span class="peak-txt">Peak ${esc(p.extended.peak_name)}</span>
                   ${p.extended.peak_gap ? `<span class="tag tag-gold tag-xs">+${p.extended.peak_gap}</span>` : ""}
                 </div>
                 <div class="wr-txt">
                   ${
                     p.extended.win_rate !== null && p.extended.win_rate !== undefined
                       ? `${p.extended.win_rate}% WR${p.extended.games ? ` • ${p.extended.games}G` : ""}`
                       : "WR Private"
                   }
                 </div>`
              : `<div class="muted-pill" style="display:inline-block">STATS PRIVATE</div>`
          }
        </div>

        ${slotsHtml}
        <div class="chev">${hasDrawer ? (isSelected ? "▾" : "▸") : ""}</div>
      </div>
    `;
  };

  const renderRangeView = (mv, st) => {
    const me = (mv.allies || []).find((p) => p.is_me) || (mv.allies || [])[0] || {};
    const skinsEnabled = Boolean(st.settings?.loadouts_enabled);
    const keyWeapons = skinsEnabled ? (me.loadout || []).filter((w) => w.is_key_inline).slice(0, 4) : [];
    const serverTxt = mv.server_city ? mv.server_city.toUpperCase() : "PRACTICE SERVER";
    const rowKey = me.puuid ? `ally:${me.puuid}` : null;
    const showAllArsenal = Boolean(expandedPlayer && expandedPlayer === rowKey);
    const dispName = me.name
      ? me.tag
        ? `${me.name}#${me.tag}`
        : me.name
      : "SOLO AGENT";

    return `
      <div class="match-viewport">
        <section class="match-banner" style="--side-col:var(--ally-slate)">
          ${mv.map_splash_img ? `<img class="match-banner-bg" decoding="async" src="${esc(mv.map_splash_img)}" data-err-hide="1" />` : ""}
          <div class="match-banner-scrim"></div>
          <div class="banner-left">
            <div class="banner-title-row">
              <span class="banner-map">THE RANGE</span>
              <span class="tag tag-ally">PRACTICE SESSION</span>
              <span class="tag">SOLO WARMUP</span>
            </div>
            <div class="banner-sub">
              <span>${esc(serverTxt)}</span>
              <span>•</span>
              <span>Sandbox Practice / Weapon Loadout Inspector</span>
            </div>
          </div>
          <div class="banner-right">
            <div class="side-pill">
              <strong>SOLO</strong>
              <span>NO SIDES</span>
            </div>
          </div>
        </section>

        <div class="range-workspace">
          <section class="range-panel">
            <div class="panel-hdr">
              <span class="panel-title">PRACTICE AGENT &amp; ARSENAL</span>
              ${
                skinsEnabled && rowKey && me.loadout && me.loadout.length > 0
                  ? `<button id="btn-range-toggle-skins" class="btn btn-xs ${showAllArsenal ? "btn-crimson" : ""}" data-range-row="${esc(rowKey)}" type="button">${
                      showAllArsenal ? "HIDE FULL ARSENAL" : `INSPECT ALL ${me.loadout.length} SKINS`
                    }</button>`
                  : ""
              }
            </div>

            <div class="range-agent-hero">
              ${me.agent_img ? `<img class="range-agent-portrait" src="${esc(me.agent_img)}" data-err-retry="1" data-err-fb="${me.agent_name ? esc(me.agent_name.slice(0, 2).toUpperCase()) : "?"}" data-err-cls="range-agent-portrait agent-empty" />` : `<div class="range-agent-portrait agent-empty">${me.agent_name ? esc(me.agent_name.slice(0, 2).toUpperCase()) : "?"}</div>`}
              <div class="range-agent-meta">
                <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
                  <strong style="font-family:var(--font-display);font-size:20px;letter-spacing:0.6px;">${esc((me.agent_name || "PRACTICE AGENT").toUpperCase())}</strong>
                  ${me.agent_role ? `<span class="tag tag-ally tag-xs">${esc(me.agent_role.toUpperCase())}</span>` : ""}
                  <span class="tag tag-solid-crimson tag-xs">PRACTICE</span>
                </div>
                <div style="font-size:13px;color:var(--text-sub);">${esc(dispName)} ${me.level ? `• LV ${me.level}` : ""}</div>
              </div>
            </div>

            ${
              keyWeapons.length > 0
                ? `<div class="range-arsenal-grid">
                     ${keyWeapons
                       .map((w) => {
                         const rar = hexCss(w.rarity_color_hex, "#3b526a");
                         return `<div class="range-gun-card" style="${w.is_default ? "" : `--rar:${rar}`}">
                           <div class="skin-mini-top">${esc(w.weapon_name)}</div>
                           ${w.icon_img ? `<img src="${esc(w.icon_img)}" data-err-retry="1" />` : `<div style="height:36px"></div>`}
                           <div class="gun-tile-name">${esc(w.short_skin_name || w.skin_name)}</div>
                         </div>`;
                       })
                       .join("")}
                   </div>`
                : ""
            }

            ${showAllArsenal ? renderPopoutBar({ player: me, team: "ally" }, skinsEnabled) : ""}
          </section>
        </div>
      </div>
    `;
  };

  const renderDeathmatchView = (mv, st) => {
    const skinsEnabled = Boolean(st.settings?.loadouts_enabled);
    const gridColsCls = skinsEnabled ? "player-grid-cols" : "player-grid-cols no-skins";
    const allPlayers = [...(mv.allies || []), ...(mv.enemies || [])];
    allPlayers.sort((a, b) => Number(b.is_me) - Number(a.is_me) || (b.rank?.tier || 0) - (a.rank?.tier || 0));

    let selectedPopoutPlayer = null;
    if (expandedPlayer) {
      for (const p of allPlayers) {
        if (`ffa:${p.puuid}` === expandedPlayer) selectedPopoutPlayer = { player: p, team: "ffa" };
      }
      if (!selectedPopoutPlayer) expandedPlayer = null;
    }

    const serverTxt = mv.server_city ? mv.server_city.toUpperCase() : "RIOT SERVER";

    return `
      <div class="match-viewport">
        <section class="match-banner" style="--side-col:var(--crimson)">
          ${mv.map_splash_img ? `<img class="match-banner-bg" decoding="async" src="${esc(mv.map_splash_img)}" data-err-hide="1" />` : ""}
          <div class="match-banner-scrim"></div>
          <div class="banner-left">
            <div class="banner-title-row">
              <span class="banner-map">${esc(mv.map_name.toUpperCase())}</span>
              <span class="tag tag-crimson">DEATHMATCH</span>
              <span class="tag">FREE-FOR-ALL • ${allPlayers.length} PLAYERS</span>
            </div>
            <div class="banner-sub">
              <span>${esc(serverTxt)}</span>
              <span>•</span>
              <span>Warmup FFA Lobby Scouting (Click player for arsenal skins)</span>
            </div>
          </div>
          <div class="banner-right">
            <div class="side-pill">
              <strong>FFA</strong>
              <span>NO TEAMS</span>
            </div>
          </div>
        </section>

        <section class="dm-players-panel">
          <div class="${gridColsCls} tbl-head">
            <span>AGENT</span>
            <span>PLAYER</span>
            <span>RANK</span>
            <span style="text-align:center">RR</span>
            <span>PEAK / WIN RATE</span>
            ${skinsEnabled ? `<span>KEY WEAPONS</span>` : ""}
            <span></span>
          </div>
          <div class="dm-players-scroll">
            ${allPlayers.map((p) => renderPlayerRow(p, "ffa", skinsEnabled)).join("")}
          </div>
        </section>

        ${renderPopoutBar(selectedPopoutPlayer, skinsEnabled)}
      </div>
    `;
  };

  const renderSkirmishView = (mv, st) => {
    const skinsEnabled = Boolean(st.settings?.loadouts_enabled);
    const hasEnemies = Array.isArray(mv.enemies) && mv.enemies.length > 0;
    const is10Mode = hasEnemies && teamFilter === "all";
    const gridColsCls = skinsEnabled ? "player-grid-cols" : "player-grid-cols no-skins";

    let selectedPopoutPlayer = null;
    if (expandedPlayer) {
      for (const p of mv.allies || []) {
        if (`ally:${p.puuid}` === expandedPlayer) selectedPopoutPlayer = { player: p, team: "ally" };
      }
      for (const p of mv.enemies || []) {
        if (`enemy:${p.puuid}` === expandedPlayer) selectedPopoutPlayer = { player: p, team: "enemy" };
      }
      if (!selectedPopoutPlayer) expandedPlayer = null;
    }

    const serverTxt = mv.server_city ? mv.server_city.toUpperCase() : "RIOT SERVER";
    const renderSkirmishTeam = (title, players, accent, prefix) => {
      const sparse = players.length <= 3;
      return `<section class="team-section live-team ${sparse ? "sparse-team" : ""}">
        <div class="team-hdr">
          <div class="team-hdr-l">
            <div class="team-notch" style="background:${accent}"></div>
            <span class="team-hdr-title" style="color:${accent}">${esc(title)}</span>
          </div>
        </div>
        <div class="${gridColsCls} tbl-head">
          <span>AGENT</span><span>PLAYER</span><span>RANK</span><span style="text-align:center">RR</span><span>PEAK / WIN RATE</span>
          ${skinsEnabled ? `<span>KEY WEAPONS</span>` : ""}<span></span>
        </div>
        <div class="team-players-list ${sparse ? "sparse" : ""}">
          ${players.map((p) => renderPlayerRow(p, prefix, skinsEnabled)).join("")}
        </div>
      </section>`;
    };

    const showAllies = teamFilter !== "enemies";
    const showEnemies = teamFilter !== "allies" && hasEnemies;
    const vpClasses = ["match-viewport", is10Mode ? "mode-10" : "", selectedPopoutPlayer ? "has-popout" : ""].filter(Boolean).join(" ");

    return `
      <div class="${vpClasses}">
        <section class="match-banner" style="--side-col:var(--ally-slate)">
          ${mv.map_splash_img ? `<img class="match-banner-bg" decoding="async" src="${esc(mv.map_splash_img)}" data-err-hide="1" />` : ""}
          <div class="match-banner-scrim"></div>
          <div class="banner-left">
            <div class="banner-title-row">
              <span class="banner-map">${esc(mv.map_name.toUpperCase())}</span>
              <span class="tag tag-ally">${esc(mv.queue_name.toUpperCase())}</span>
              <span class="tag">TEAM SKIRMISH</span>
            </div>
            <div class="banner-sub">
              <span>${esc(serverTxt)}</span>
              <span>•</span>
              <span>${mv.ally_summary?.avg_rank ? `ALLY AVG ${esc(mv.ally_summary.avg_rank)}` : "RESPAWN SKIRMISH"}</span>
            </div>
          </div>
          <div class="banner-right">
            ${
              hasEnemies
                ? `<div class="banner-team-filter">
                     ${[
                       ["all", `ALL ${mv.allies.length + mv.enemies.length}`],
                       ["allies", `ALLY ${mv.allies.length}`],
                       ["enemies", `ENEMY ${mv.enemies.length}`],
                     ]
                       .map(([k, lbl]) => `<button type="button" class="btn btn-xs ${teamFilter === k ? "btn-crimson" : ""}" data-filter="${k}">${lbl}</button>`)
                       .join("")}
                   </div>`
                : ""
            }
            ${
              mv.live_score
                ? `<div class="live-score-pill">
                     <strong class="tnum"><span style="color:var(--ally-slate)">${mv.live_score.ally_score}</span> - <span style="color:var(--crimson)">${mv.live_score.enemy_score}</span></strong>
                     <span>SKIRMISH SCORE</span>
                   </div>`
                : ""
            }
          </div>
        </section>

        <div class="teams-viewport-grid">
          ${showAllies ? renderSkirmishTeam(`ALLY SQUAD (${mv.allies.length})`, mv.allies, "var(--ally-slate)", "ally") : ""}
          ${showEnemies ? renderSkirmishTeam(`ENEMY SQUAD (${mv.enemies.length})`, mv.enemies, "var(--crimson)", "enemy") : ""}
        </div>

        ${renderPopoutBar(selectedPopoutPlayer, skinsEnabled)}
      </div>
    `;
  };

  const renderMatchView = (mv, st) => {
    const isAttack = mv.ally_side_label === "ATTACK";
    const isDefense = mv.ally_side_label === "DEFENSE";
    const sideCol = isAttack ? "var(--crimson)" : isDefense ? "var(--ally-slate)" : "var(--text-muted)";
    const serverTxt = mv.server_city ? mv.server_city.toUpperCase() : "RIOT SERVER";
    const avgTxt = mv.ally_summary?.avg_rank ? `ALLY AVG ${mv.ally_summary.avg_rank}` : "SCOUTING LIVE";
    const skinsEnabled = Boolean(st.settings?.loadouts_enabled);
    const hasEnemies = Array.isArray(mv.enemies) && mv.enemies.length > 0;
    const is10Mode = hasEnemies && teamFilter === "all";

    let selectedPopoutPlayer = null;
    if (expandedPlayer) {
      for (const p of mv.allies || []) {
        if (`ally:${p.puuid}` === expandedPlayer) selectedPopoutPlayer = { player: p, team: "ally" };
      }
      for (const p of mv.enemies || []) {
        if (`enemy:${p.puuid}` === expandedPlayer) selectedPopoutPlayer = { player: p, team: "enemy" };
      }
      if (!selectedPopoutPlayer) expandedPlayer = null;
    }

    const liveScoreHtml = mv.live_score
      ? `<div class="live-score-pill">
           <strong class="tnum"><span style="color:var(--ally-slate)">${mv.live_score.ally_score}</span> - <span style="color:var(--crimson)">${mv.live_score.enemy_score}</span></strong>
           <span>${esc(mv.live_score.half_label || "SCORE")}</span>
         </div>`
      : "";

    const timerHtml =
      mv.phase_kind === "Pregame" && mv.seconds_left !== null && mv.seconds_left !== undefined
        ? `<div class="timer-box">
             <span id="pregame-timer-val" class="timer-val tnum">${Math.ceil(mv.seconds_left)}s</span>
             <span>LOCK TIMER</span>
           </div>`
        : "";

    const filterInlineHtml = hasEnemies
      ? `<div class="banner-team-filter">
           ${[
             ["all", `ALL ${mv.allies.length + mv.enemies.length}`],
             ["allies", `ALLY ${mv.allies.length}`],
             ["enemies", `ENEMY ${mv.enemies.length}`],
           ]
             .map(
               ([k, lbl]) =>
                 `<button type="button" class="btn btn-xs ${teamFilter === k ? "btn-crimson" : ""}" data-filter="${k}">${lbl}</button>`
             )
             .join("")}
         </div>`
      : "";

    const renderCompBadges = (summary) => {
      const c = summary?.comp;
      if (!c) return "";
      const roleTags = [
        ["DUE", c.duelists],
        ["INI", c.initiators],
        ["CTR", c.controllers],
        ["SEN", c.sentinels],
      ]
        .filter(([, n]) => n > 0)
        .map(([lbl, n]) => `<span class="tag tag-xs">${lbl} ${n}</span>`)
        .join("");
      const warns = (c.missing_warnings || [])
        .map((w) => `<span class="tag tag-gold tag-xs">${esc(w)}</span>`)
        .join("");
      return `<div class="comp-badges">${roleTags}${warns}</div>`;
    };

    const gridColsCls = skinsEnabled ? "player-grid-cols" : "player-grid-cols no-skins";

    const compAdvisorHtml =
      mv.phase_kind === "Pregame" && mv.comp_suggestions && mv.comp_suggestions.length > 0
        ? `<div class="comp-advisor-bar">
             <span class="comp-advisor-lbl">DYNAMIC META PICKS // ${esc(mv.map_name.toUpperCase())}</span>
             ${mv.comp_suggestions
               .map(
                 (s) => `<div class="comp-pick-chip" title="${esc(s.reason)}">
                   ${s.agent_img ? `<img decoding="async" src="${esc(s.agent_img)}" data-err-hide="1" />` : ""}
                   <strong>${esc(s.agent_name)}</strong>
                   <span>${esc(s.role)} • ${esc(s.reason)}</span>
                 </div>`
               )
               .join("")}
           </div>`
        : "";

    const renderTeamSection = (title, sideLbl, summary, players, accent, prefix) => {
      const sparse = players.length <= 3;
      return `<section class="team-section live-team ${sparse ? "sparse-team" : ""}">
        <div class="team-hdr">
          <div class="team-hdr-l">
            <div class="team-notch" style="background:${accent}"></div>
            <span class="team-hdr-title" style="color:${accent}">${esc(title)} // ${esc(sideLbl)}</span>
            <span class="team-hdr-sub">AVG: ${esc(summary.avg_rank || "N/A")}  •  ${
              summary.stacks && summary.stacks.length > 0
                ? summary.stacks.map((s) => `Stack ${s.letter} (${s.members.length})`).join(" • ")
                : "Solo Queue"
            }</span>
          </div>
          ${renderCompBadges(summary)}
        </div>
        ${prefix === "ally" ? compAdvisorHtml : ""}
        <div class="${gridColsCls} tbl-head">
          <span>AGENT</span>
          <span>PLAYER</span>
          <span>RANK</span>
          <span style="text-align:center">RR</span>
          <span>PEAK / WIN RATE</span>
          ${skinsEnabled ? `<span>KEY WEAPONS</span>` : ""}
          <span></span>
        </div>
        <div class="team-players-list ${sparse ? "sparse" : ""}">
          ${players.map((p) => renderPlayerRow(p, prefix, skinsEnabled)).join("")}
        </div>
      </section>`;
    };

    const showAllies = teamFilter !== "enemies";
    const showEnemies = teamFilter !== "allies";
    const allyTag = mv.ally_team_id ? ` (${mv.ally_team_id.toUpperCase()})` : "";
    const enemyTag = mv.enemy_team_id ? ` (${mv.enemy_team_id.toUpperCase()})` : "";
    const vpClasses = ["match-viewport", is10Mode ? "mode-10" : "", selectedPopoutPlayer ? "has-popout" : ""]
      .filter(Boolean)
      .join(" ");
    const showEnemyHiddenMsg = mv.phase_kind === "Pregame" && mv.mode_kind === "TacticalBomb";

    return `
      <div class="${vpClasses}">
        <section class="match-banner" style="--side-col:${sideCol}">
          ${mv.map_splash_img ? `<img class="match-banner-bg" decoding="async" src="${esc(mv.map_splash_img)}" data-err-hide="1" />` : ""}
          <div class="match-banner-scrim"></div>
          <div class="banner-left">
            <div class="banner-title-row">
              <span class="banner-map">${esc(mv.map_name.toUpperCase())}</span>
              <span class="tag ${mv.is_ranked ? "tag-gold" : ""}">${esc(mv.queue_name.toUpperCase())}</span>
              ${mv.phase_kind === "LiveMatch" ? `<span class="tag tag-crimson">LIVE 5V5</span>` : `<span class="tag tag-ally">AGENT SELECT</span>`}
              ${st.settings.swap_sides ? `<span class="tag tag-gold">SIDES SWAPPED</span>` : ""}
            </div>
            <div class="banner-sub">
              <span>${esc(serverTxt)}</span>
              <span>•</span>
              <span>${esc(avgTxt)}</span>
            </div>
          </div>
          <div class="banner-right">
            ${filterInlineHtml}
            ${liveScoreHtml}
            <div class="side-pill">
              <strong>${esc(mv.ally_side_label === "N/A" ? "NO SIDES" : mv.ally_side_label)}</strong>
              <span>${mv.ally_team_id ? `${esc(mv.ally_team_id.toUpperCase())} • TEAM` : "STARTING SIDE"}</span>
            </div>
            ${mv.ally_side_label !== "N/A" ? `<button id="btn-flip-side" class="btn btn-xs" type="button">SWAP</button>` : ""}
            ${timerHtml}
          </div>
        </section>

        <div class="teams-viewport-grid">
          ${showAllies ? renderTeamSection("ALLY TEAM", `${mv.ally_side_label}${allyTag}`, mv.ally_summary, mv.allies, "var(--ally-slate)", "ally") : ""}
          ${
            showEnemies
              ? mv.enemies && mv.enemies.length > 0
                ? renderTeamSection("ENEMY TEAM", `${mv.enemy_side_label}${enemyTag}`, mv.enemy_summary, mv.enemies, "var(--crimson)", "enemy")
                : showEnemyHiddenMsg
                ? `<div class="enemy-hidden-box">
                     <span class="tag tag-crimson">ENEMY TEAM • ${esc(mv.enemy_side_label)}</span>
                     <span>Enemy ranks, agents, and skins are hidden by Riot during matchmaking Agent Select — full 5v5 scouting unlocks automatically when the match loads.</span>
                   </div>`
                : ""
              : ""
          }
        </div>

        ${renderPopoutBar(selectedPopoutPlayer, skinsEnabled)}
      </div>
    `;
  };

  const renderActiveMatchMode = (mv, st) => {
    switch (mv.mode_kind) {
      case "ShootingRange":
        return renderRangeView(mv, st);
      case "Deathmatch":
        return renderDeathmatchView(mv, st);
      case "TeamSkirmish":
        return renderSkirmishView(mv, st);
      default:
        return renderMatchView(mv, st);
    }
  };

  const renderApp = () => {
    if (!appState) return;
    updateBootScreen(appState);
    syncHeaderControls(appState);

    const activeEl = document.activeElement;
    const focusableIds = ["auth-email", "auth-secret", "auth-api-url", "auth-token"];
    const focusedId = activeEl && focusableIds.includes(activeEl.id) ? activeEl.id : null;
    const focusSelStart = focusedId ? activeEl.selectionStart : null;
    const focusSelEnd = focusedId ? activeEl.selectionEnd : null;

    const isLocked = appState.state_kind === "AUTH_REQUIRED" || !appState.auth?.authenticated;
    const stage = document.getElementById("main-stage");

    if (isLocked) {
      stage.innerHTML = renderAuthGate(appState);
    } else if (appState.client_phase === "IN_GAME" && appState.match_view) {
      stage.innerHTML = renderActiveMatchMode(appState.match_view, appState);
    } else if (appState.career) {
      stage.innerHTML = renderCareerHub(appState.career, appState);
    } else {
      stage.innerHTML = renderWaitingHome(appState);
    }

    const submitAuthLogin = () => {
      const api_url = (document.getElementById("auth-api-url")?.value || "").trim();
      const email = (document.getElementById("auth-email")?.value || "").trim();
      const secret_or_key = document.getElementById("auth-secret")?.value || "";
      postIpc({ cmd: "login", api_url, email, secret_or_key });
    };
    const submitAuthToken = () => {
      const api_url = (document.getElementById("auth-api-url")?.value || "").trim();
      const raw_token = (document.getElementById("auth-token")?.value || "").trim();
      postIpc({ cmd: "activate_token", api_url, raw_token });
    };

    stage.querySelectorAll("[data-auth-tab]").forEach((btn) => {
      btn.addEventListener("click", () => {
        authTab = btn.getAttribute("data-auth-tab") || "login";
        renderApp();
      });
    });

    const authEmailEl = document.getElementById("auth-email");
    if (authEmailEl) {
      authEmailEl.addEventListener("input", () => {
        authEmailDraft = authEmailEl.value;
      });
      authEmailEl.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          submitAuthLogin();
        }
      });
    }
    const authSecretEl = document.getElementById("auth-secret");
    if (authSecretEl) {
      authSecretEl.addEventListener("input", () => {
        authSecretDraft = authSecretEl.value;
      });
      authSecretEl.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          submitAuthLogin();
        }
      });
    }
    const authApiEl = document.getElementById("auth-api-url");
    if (authApiEl) {
      authApiEl.addEventListener("input", () => {
        authApiUrlDraft = authApiEl.value;
      });
      authApiEl.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          if (authTab === "token") submitAuthToken();
          else submitAuthLogin();
        }
      });
    }
    const authTokenEl = document.getElementById("auth-token");
    if (authTokenEl) {
      authTokenEl.addEventListener("input", () => {
        authTokenDraft = authTokenEl.value;
      });
      authTokenEl.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          submitAuthToken();
        }
      });
    }

    document.getElementById("btn-auth-submit")?.addEventListener("click", submitAuthLogin);
    document.getElementById("btn-auth-activate")?.addEventListener("click", submitAuthToken);
    document.getElementById("btn-auth-checkout")?.addEventListener("click", () => {
      postIpc({ cmd: "open_checkout", url: appState?.auth?.checkout_url || null });
    });
    document.getElementById("btn-auth-settings")?.addEventListener("click", () => {
      setSettingsOpen(true);
    });

    document.getElementById("btn-banner-install-update")?.addEventListener("click", () => {
      postIpc({ cmd: "install_update" });
    });

    document.getElementById("btn-range-toggle-skins")?.addEventListener("click", (e) => {
      const rk = e.currentTarget.getAttribute("data-range-row");
      expandedPlayer = expandedPlayer === rk ? null : rk;
      skinBarCategory = "all";
      skinBarScrollLeft = 0;
      renderApp();
    });

    document.getElementById("btn-wait-poll")?.addEventListener("click", () => {
      postIpc({ cmd: "poll_now" });
    });
    document.getElementById("btn-wait-settings")?.addEventListener("click", () => {
      setSettingsOpen(true);
    });

    document.getElementById("btn-dismiss-dodge")?.addEventListener("click", () => {
      postIpc({ cmd: "dismiss_dodge" });
    });

    document.getElementById("btn-flip-side")?.addEventListener("click", () => {
      postIpc({ cmd: "swap_sides" });
    });

    stage.querySelectorAll("[data-filter]").forEach((b) => {
      b.addEventListener("click", () => {
        teamFilter = b.getAttribute("data-filter") || "all";
        renderApp();
      });
    });

    stage.querySelectorAll("[data-sb-tab]").forEach((b) => {
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        matchSubTab = b.getAttribute("data-sb-tab") || "scoreboard";
        renderApp();
      });
    });

    stage.querySelectorAll("[data-round-num]").forEach((b) => {
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        selectedRoundNum = Number(b.getAttribute("data-round-num"));
        renderApp();
      });
    });

    stage.querySelectorAll("[data-hm-side]").forEach((b) => {
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        heatmapFilterSide = b.getAttribute("data-hm-side") || "all";
        renderApp();
      });
    });

    const hmRoundSel = document.getElementById("hm-round-sel");
    if (hmRoundSel) {
      hmRoundSel.addEventListener("change", (e) => {
        heatmapFilterRound = e.target.value || "all";
        renderApp();
      });
    }

    stage.querySelectorAll("[data-hm-kill-round]").forEach((el) => {
      el.addEventListener("click", (e) => {
        e.stopPropagation();
        const rn = el.getAttribute("data-hm-kill-round");
        heatmapFilterRound = String(heatmapFilterRound) === String(rn) ? "all" : String(rn);
        renderApp();
      });
    });

    stage.querySelectorAll(".player-row.has-drawer").forEach((row) => {
      row.addEventListener("click", () => {
        const key = row.getAttribute("data-player-key");
        if (expandedPlayer === key) {
          expandedPlayer = null;
          skinBarScrollLeft = 0;
        } else {
          expandedPlayer = key;
          skinBarCategory = "all";
          skinBarScrollLeft = 0;
        }
        renderApp();
      });
    });

    document.getElementById("btn-close-skinbar")?.addEventListener("click", () => {
      expandedPlayer = null;
      skinBarScrollLeft = 0;
      renderApp();
    });

    stage.querySelectorAll("[data-skin-cat]").forEach((btn) => {
      btn.addEventListener("click", () => {
        skinBarCategory = btn.getAttribute("data-skin-cat") || "all";
        skinBarScrollLeft = 0;
        renderApp();
      });
    });

    const skinScroll = document.getElementById("skin-popout-scroll");
    if (skinScroll) {
      skinScroll.scrollLeft = skinBarScrollLeft;
      skinScroll.addEventListener("scroll", () => {
        skinBarScrollLeft = skinScroll.scrollLeft;
      });
      skinScroll.addEventListener(
        "wheel",
        (e) => {
          if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) {
            e.preventDefault();
            skinScroll.scrollLeft += e.deltaY;
            skinBarScrollLeft = skinScroll.scrollLeft;
          }
        },
        { passive: false }
      );
    }

    stage.querySelectorAll(".recent-row.clickable").forEach((row) => {
      row.addEventListener("click", () => {
        const mid = row.getAttribute("data-match-id");
        expandedMatch = expandedMatch === mid ? null : mid;
        matchSubTab = "scoreboard";
        selectedRoundNum = null;
        heatmapFilterSide = "all";
        heatmapFilterRound = "all";
        renderApp();
      });
    });
  };

  window.__applyState = (next) => {
    appState = next;
    if (next?.auth?.authenticated) {
      authSecretDraft = "";
      authTokenDraft = "";
    }
    const mv = next && next.match_view;
    if (mv) {
      if (lastMatchId !== mv.match_id) {
        lastMatchId = mv.match_id;
        teamFilter = "all";
        expandedPlayer = null;
        skinBarCategory = "all";
        skinBarScrollLeft = 0;
      }
      if (
        mv.phase_kind === "Pregame" &&
        !mv.is_demo &&
        mv.seconds_left !== null &&
        mv.seconds_left !== undefined
      ) {
        const nextEnd = Date.now() + mv.seconds_left * 1000;
        if (countdownEndMs === null || Math.abs(nextEnd - countdownEndMs) > 1500) {
          countdownEndMs = nextEnd;
        }
      } else {
        countdownEndMs = null;
      }
    } else {
      lastMatchId = null;
      countdownEndMs = null;
    }

    renderApp();
    syncTimer();
  };

  window.addEventListener("DOMContentLoaded", () => {
    bindShellEvents();
    postIpc({ cmd: "ready" });
  });
})();
