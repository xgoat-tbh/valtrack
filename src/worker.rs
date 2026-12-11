use crate::assets::{AssetIndex, prewarm_core_icons};
use crate::licensing::{
    AuthStateView, HeartbeatOutcome, LicenseRuntime, save_stored_session, server_heartbeat,
    server_login,
};
use crate::meta::MetaIndex;
use crate::models::{
    AppSettings, AppState, BACKOFF_MAX_SECS, BootProgress, CareerHubView, ClientPhase,
    DodgeEvent, ExtendedStats, MatchPhaseKind, MatchViewModel, POLL_IDLE_SECS,
    POLL_INGAME_SECS, POLL_INGAME_SCORE_SECS, POLL_MENU_SECS, POLL_PREGAME_SECS,
    POLL_TRANSITION_SECS, UpdateStateView, WorkerAlert, app_data_dir,
};
use crate::parsers::{
    ExtraPlayerSources, apply_live_score_and_halftime, build_career_hub,
    build_core_game_view_model, build_pregame_view_model, current_season_id,
    merge_extended_stats, parse_storefront_full, parse_wallet, summarize_mmr,
};
use crate::riot::{
    CareerCache, CloudHenrikAuth, HenrikFallback, MatchContext, PollSnapshot, RiotClient,
    RiotError, save_capture,
};
use crate::storage::EncounterDb;
use crate::updater::{self, CURRENT_VERSION, ReleaseInfo};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub enum WorkerCmd {
    UpdateSettings(AppSettings),
    RefreshAssets,
    DismissDodge,
    DumpDiagnostics,
    PollNow,
    CheckUpdate,
    InstallUpdate,
    LoginWithServer {
        api_url: String,
        email: String,
        secret_or_key: String,
    },
    ActivateToken {
        api_url: String,
        raw_token: String,
    },
    Logout,
    RebuildSnapshot,
    Shutdown,
}

fn career_ext_cache_path() -> PathBuf {
    app_data_dir().join("career_ext_cache.json")
}

fn load_career_ext_cache() -> HashMap<String, ExtendedStats> {
    fs::read_to_string(career_ext_cache_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_career_ext_cache(map: &HashMap<String, ExtendedStats>) {
    let p = career_ext_cache_path();
    if let Some(parent) = p.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(map) {
        let _ = fs::write(p, json);
    }
}

#[derive(Debug, Clone)]
pub struct SharedSnapshot {
    pub state: AppState,
    pub client_phase: ClientPhase,
    pub boot: BootProgress,
    pub assets: Arc<AssetIndex>,
    pub meta_index: Option<MetaIndex>,
    pub assets_ready: bool,
    pub asset_status: String,
    pub meta_status: String,
    pub mmr_status: String,
    pub diag_status: Option<String>,
    pub lockfile_present: bool,
    pub pending_alerts: Vec<WorkerAlert>,
    pub auth_state: AuthStateView,
    pub update_state: UpdateStateView,
    pub relaunch_exe_path: Option<PathBuf>,
    pub valorant_launch_wake: bool,
    pub last_updated: Instant,
}

impl Default for SharedSnapshot {
    fn default() -> Self {
        Self {
            state: AppState::AuthRequired("Verify ValTrack subscription to continue.".into()),
            client_phase: ClientPhase::NoClient,
            boot: BootProgress::default(),
            assets: Arc::new(AssetIndex::default()),
            meta_index: None,
            assets_ready: false,
            asset_status: "Initializing...".into(),
            meta_status: "Built-in Map Matrix".into(),
            mmr_status: "Ready".into(),
            diag_status: None,
            lockfile_present: false,
            pending_alerts: Vec::new(),
            auth_state: AuthStateView::default(),
            update_state: UpdateStateView {
                current_version: CURRENT_VERSION.to_string(),
                status_text: format!("ValTrack v{CURRENT_VERSION}"),
                ..Default::default()
            },
            relaunch_exe_path: None,
            valorant_launch_wake: false,
            last_updated: Instant::now(),
        }
    }
}

pub struct WorkerHandle {
    pub shared: Arc<Mutex<SharedSnapshot>>,
    pub cmd_tx: Sender<WorkerCmd>,
}

struct PregameTracker {
    match_id: String,
    map_id: String,
    map_name: String,
    queue_name: String,
    side_label: String,
    locked: usize,
    total: usize,
    phase_state: String,
    seconds_left: f64,
    last_seen: Instant,
    transition_started: Option<Instant>,
}

pub fn start_worker(
    initial_settings: AppSettings,
    notify: Arc<dyn Fn() + Send + Sync>,
) -> WorkerHandle {
    let cached_assets = AssetIndex::load_cached().unwrap_or_default();
    let assets_ready = !cached_assets.agents.is_empty() && !cached_assets.is_stale();
    let asset_status = if cached_assets.agents.is_empty() {
        "Syncing VALORANT assets...".to_string()
    } else {
        format!(
            "Cached ({} agents, {} skins)",
            cached_assets.agents.len(),
            cached_assets.weapons.skins.len()
        )
    };
    let cached_meta = MetaIndex::load_cached();
    let meta_status = cached_meta
        .as_ref()
        .map(|m| m.source_summary.clone())
        .unwrap_or_else(|| "Map Matrix Ready (syncing VCT meta...)".into());

    let encounter_db = EncounterDb::load();
    let license = LicenseRuntime::load_initial();
    let initial_auth_view = license.to_view(&initial_settings.license_api_url);
    let initial_state = if license.is_authenticated() {
        AppState::Waiting("Waiting for Riot Client...".to_string())
    } else {
        AppState::AuthRequired(license.status_text.clone())
    };

    let shared = Arc::new(Mutex::new(SharedSnapshot {
        state: initial_state,
        client_phase: ClientPhase::NoClient,
        boot: BootProgress {
            progress: 25,
            step: "01/04".into(),
            message: "[01/04] MOUNTING LOCAL PROTOCOL & ASSETS...".into(),
            ready: false,
        },
        assets: Arc::new(cached_assets),
        meta_index: cached_meta.clone(),
        assets_ready,
        asset_status,
        meta_status,
        mmr_status: "Ready".to_string(),
        diag_status: None,
        lockfile_present: RiotClient::lockfile_exists(),
        pending_alerts: Vec::new(),
        auth_state: initial_auth_view,
        update_state: UpdateStateView {
            current_version: CURRENT_VERSION.to_string(),
            status_text: format!("ValTrack v{CURRENT_VERSION}"),
            ..Default::default()
        },
        relaunch_exe_path: None,
        valorant_launch_wake: false,
        last_updated: Instant::now(),
    }));

    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let wake_tx = cmd_tx.clone();
    let shared_clone = Arc::clone(&shared);

    thread::Builder::new()
        .name("riot-poller".to_string())
        .spawn(move || {
            worker_loop(
                initial_settings,
                shared_clone,
                wake_tx,
                cmd_rx,
                notify,
                encounter_db,
                cached_meta,
                license,
            );
        })
        .expect("spawn riot poller thread");

    WorkerHandle { shared, cmd_tx }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn apply_encounters_to_match(vm: &mut MatchViewModel, db: &EncounterDb) {
    for row in vm.allies.iter_mut().chain(vm.enemies.iter_mut()) {
        row.encounter = db.get(&row.puuid).cloned();
    }
}

fn set_boot_stage(
    shared: &Arc<Mutex<SharedSnapshot>>,
    progress: u8,
    step: &str,
    message: &str,
    ready: bool,
    notify: &(dyn Fn() + Send + Sync),
) {
    if let Ok(mut guard) = shared.lock() {
        guard.boot = BootProgress {
            progress,
            step: step.to_string(),
            message: message.to_string(),
            ready,
        };
    }
    notify();
}

#[allow(clippy::too_many_arguments)]
fn spawn_update_check(
    shared: Arc<Mutex<SharedSnapshot>>,
    cached_release: Arc<Mutex<Option<ReleaseInfo>>>,
    update_busy: Arc<Mutex<bool>>,
    api_url: String,
    bearer_token: String,
    device_id: String,
    repo: String,
    token: String,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    {
        let mut busy = update_busy.lock().unwrap();
        if *busy {
            return;
        }
        *busy = true;
    }
    if let Ok(mut guard) = shared.lock() {
        guard.update_state.checking = true;
        guard.update_state.status_text = if !api_url.is_empty() {
            "Checking licensed ValTrack update feed...".into()
        } else {
            format!("Checking {repo} releases...")
        };
    }
    notify();

    let _ = thread::Builder::new()
        .name("update-check".to_string())
        .spawn(move || {
            let client = reqwest::blocking::Client::new();
            let res = if !api_url.trim().is_empty() && !bearer_token.trim().is_empty() {
                updater::check_backend_update(&client, &api_url, &bearer_token, &device_id)
            } else {
                updater::check_latest_release(&client, &repo, &token)
            };
            {
                let mut guard = shared.lock().unwrap();
                guard.update_state.checking = false;
                guard.update_state.current_version = CURRENT_VERSION.to_string();
                match res {
                    Ok(info) => {
                        let avail = updater::is_newer_version(&info.version, CURRENT_VERSION);
                        guard.update_state.latest_version = Some(info.version.clone());
                        guard.update_state.update_available = avail;
                        guard.update_state.download_url = Some(info.browser_download_url.clone());
                        if avail {
                            guard.update_state.status_text =
                                format!("Update v{} ready to install", info.version);
                            *cached_release.lock().unwrap() = Some(info);
                        } else {
                            guard.update_state.status_text =
                                format!("Up to date (v{CURRENT_VERSION})");
                            *cached_release.lock().unwrap() = None;
                        }
                    }
                    Err(e) => {
                        guard.update_state.update_available = false;
                        guard.update_state.status_text = e;
                    }
                }
            }
            *update_busy.lock().unwrap() = false;
            notify();
        });
}

#[allow(clippy::too_many_arguments)]
fn spawn_update_install(
    shared: Arc<Mutex<SharedSnapshot>>,
    cached_release: Arc<Mutex<Option<ReleaseInfo>>>,
    update_busy: Arc<Mutex<bool>>,
    api_url: String,
    bearer_token: String,
    device_id: String,
    repo: String,
    token: String,
    notify: Arc<dyn Fn() + Send + Sync>,
) {
    {
        let mut busy = update_busy.lock().unwrap();
        if *busy {
            return;
        }
        *busy = true;
    }
    if let Ok(mut guard) = shared.lock() {
        guard.update_state.installing = true;
        guard.update_state.status_text = "Downloading update & verifying SHA-256...".into();
    }
    notify();

    let _ = thread::Builder::new()
        .name("update-install".to_string())
        .spawn(move || {
            let client = reqwest::blocking::Client::new();
            let use_backend = !api_url.trim().is_empty() && !bearer_token.trim().is_empty();
            let info_opt = cached_release.lock().unwrap().clone();
            let info_res = match info_opt {
                Some(i) => Ok(i),
                None => {
                    if use_backend {
                        updater::check_backend_update(&client, &api_url, &bearer_token, &device_id)
                    } else {
                        updater::check_latest_release(&client, &repo, &token)
                    }
                }
            };
            let result = info_res.and_then(|info| {
                if !updater::is_newer_version(&info.version, CURRENT_VERSION) {
                    return Err(format!("Already on latest v{CURRENT_VERSION}"));
                }
                let bytes = if use_backend {
                    updater::download_backend_binary(&client, &info, &bearer_token, &device_id)?
                } else {
                    updater::download_release_binary(&client, &info, &token)?
                };
                updater::apply_self_update_and_relaunch(&bytes)
            });

            {
                let mut guard = shared.lock().unwrap();
                guard.update_state.installing = false;
                match result {
                    Ok(exe_path) => {
                        guard.update_state.update_available = false;
                        guard.update_state.status_text =
                            "Update verified — restarting ValTrack...".to_string();
                        guard.relaunch_exe_path = Some(exe_path);
                    }
                    Err(e) => {
                        guard.update_state.status_text = e;
                    }
                }
            }
            *update_busy.lock().unwrap() = false;
            notify();
        });
}

#[allow(clippy::too_many_arguments)]
fn worker_loop(
    mut settings: AppSettings,
    shared: Arc<Mutex<SharedSnapshot>>,
    wake_tx: Sender<WorkerCmd>,
    cmd_rx: Receiver<WorkerCmd>,
    notify: Arc<dyn Fn() + Send + Sync>,
    mut encounter_db: EncounterDb,
    mut meta_index: Option<MetaIndex>,
    mut license: LicenseRuntime,
) {
    let mut riot = RiotClient::new();
    let mut henrik = HenrikFallback::new();
    let mut assets = {
        let guard = shared.lock().unwrap();
        Arc::clone(&guard.assets)
    };

    // Stage 02/04: Loading meta index & verifying local assets
    set_boot_stage(
        &shared,
        50,
        "02/04",
        "[02/04] LOADING AGENT META & MAP DATABASE...",
        false,
        notify.as_ref(),
    );

    // Spawn non-blocking background Tier-1 VLR meta refresh if missing/expired
    let (meta_tx, meta_rx) = mpsc::channel::<MetaIndex>();
    if meta_index.as_ref().is_none_or(|m| !m.is_fresh()) {
        let tx = meta_tx.clone();
        let _ = thread::Builder::new()
            .name("meta-sync".to_string())
            .spawn(move || {
                if let Ok(fresh) = crate::meta::refresh_meta_index() {
                    fresh.save();
                    let _ = tx.send(fresh);
                }
            });
    }

    let (asset_tx, asset_rx) = mpsc::channel::<AssetIndex>();
    if assets.is_stale() {
        let client_clone = riot.remote.clone();
        let tx = asset_tx.clone();
        let had_cache = !assets.agents.is_empty();
        {
            let mut guard = shared.lock().unwrap();
            guard.assets_ready = had_cache;
            if !had_cache {
                guard.asset_status = "Syncing VALORANT assets...".to_string();
            }
        }
        let _ = thread::Builder::new()
            .name("asset-sync".to_string())
            .spawn(move || {
                if let Ok(fresh) = AssetIndex::download(&client_clone) {
                    let icons_dir = AssetIndex::icons_dir();
                    prewarm_core_icons(&client_clone, &fresh, &icons_dir);
                    let _ = tx.send(fresh);
                }
            });
    } else {
        {
            let mut guard = shared.lock().unwrap();
            guard.assets_ready = true;
        }
        let client_clone = riot.remote.clone();
        let assets_clone = Arc::clone(&assets);
        let _ = thread::Builder::new()
            .name("icon-prewarm".to_string())
            .spawn(move || {
                prewarm_core_icons(&client_clone, &assets_clone, &AssetIndex::icons_dir());
            });
    }

    // Stage 03/04: Probing Riot Client lockfile & local API
    set_boot_stage(
        &shared,
        75,
        "03/04",
        "[03/04] PROBING RIOT CLIENT LOCKFILE...",
        false,
        notify.as_ref(),
    );
    let mut boot_latched = false;

    let mut match_ctx: Option<MatchContext> = None;
    let mut career = CareerCache::new();
    let mut my_account_xp_level: Option<u32> = None;
    let mut last_match_json: Option<(MatchPhaseKind, Value)> = None;
    let mut pregame_tracker: Option<PregameTracker> = None;
    let mut queue_hint: Option<(String, String, bool)> = None;
    let mut core_fetched_id: Option<String> = None;
    let mut last_core_view: Option<MatchViewModel> = None;
    let mut last_dodge: Option<DodgeEvent> = None;
    let mut dodge_history: Vec<DodgeEvent> = Vec::new();
    let mut alerted_pregame_id: Option<String> = None;

    let (revoke_tx, revoke_rx) = mpsc::channel::<String>();
    let (login_tx, login_rx) =
        mpsc::channel::<Result<(String, String, Option<String>), String>>();
    let (hb_tx, hb_rx) = mpsc::channel::<HeartbeatOutcome>();
    type HenrikCareerMsg = (
        String,
        Option<ExtendedStats>,
        String,
        Option<String>,
        Option<(String, SocketAddr)>,
    );
    let (henrik_tx, henrik_rx) = mpsc::channel::<HenrikCareerMsg>();
    let mut henrik_in_flight = false;
    let mut career_ext_disk = load_career_ext_cache();
    let mut last_hb_at: Option<Instant> = None;
    let mut hb_in_flight = false;

    let cached_release = Arc::new(Mutex::new(None::<ReleaseInfo>));
    let update_busy = Arc::new(Mutex::new(false));
    let mut startup_update_checked = false;

    let mut last_fingerprint: Option<String> = None;
    let mut last_state_tag: Option<String> = None;
    let mut backoff = 0.0_f64;
    let mut prev_valorant_running = crate::autostart::is_valorant_running();

    loop {
        while let Ok((puuid, ext_opt, status_str, revoked_opt, pref_addr)) = henrik_rx.try_recv() {
            henrik_in_flight = false;
            if let Some(rev) = revoked_opt {
                let _ = revoke_tx.send(rev);
            }
            if let Some(ref ext) = ext_opt
                && (ext.peak_tier > 0 || ext.games.unwrap_or(0) > 0)
            {
                let merged = merge_extended_stats(
                    Some(ext.clone()),
                    career_ext_disk.get(&puuid).cloned(),
                );
                if let Some(val) = merged {
                    career_ext_disk.insert(puuid.clone(), val);
                    save_career_ext_cache(&career_ext_disk);
                }
            }
            henrik.record_mmr_result(puuid, ext_opt, status_str, pref_addr);
        }

        while let Ok(rev_reason) = revoke_rx.try_recv() {
            license.logout(Some(&rev_reason));
            riot.reset();
            match_ctx = None;
            core_fetched_id = None;
            last_core_view = None;
            last_match_json = None;
            pregame_tracker = None;
            queue_hint = None;
            shared.lock().unwrap().auth_state = license.to_view(&settings.license_api_url);
        }

        while let Ok(login_res) = login_rx.try_recv() {
            license.checking = false;
            match login_res {
                Ok((api_url, tok, ip_hint)) => {
                    if let Err(e) = license.activate_raw_token(&tok, &api_url, ip_hint) {
                        license.status_text = e;
                    } else {
                        backoff = 0.0;
                        last_hb_at = Some(Instant::now());
                        if !api_url.is_empty() && settings.license_api_url != api_url {
                            settings.license_api_url = api_url;
                        }
                    }
                }
                Err(msg) => {
                    license.status_text = msg;
                }
            }
            let auth_view = license.to_view(&settings.license_api_url);
            let mut guard = shared.lock().unwrap_or_else(|e| e.into_inner());
            guard.auth_state = auth_view;
        }

        while let Ok(hb_out) = hb_rx.try_recv() {
            hb_in_flight = false;
            match hb_out {
                HeartbeatOutcome::Valid {
                    refreshed_token,
                    ip_hint,
                } => {
                    let api_url = license.effective_api_url(&settings.license_api_url);
                    if let Some(new_tok) = refreshed_token {
                        let _ = license.activate_raw_token(&new_tok, &api_url, ip_hint);
                    } else if let Some(ref mut sess) = license.session {
                        sess.last_verified_unix = unix_now();
                        if ip_hint.is_some() {
                            sess.ip_hint = ip_hint;
                        }
                        save_stored_session(sess);
                    }
                    shared.lock().unwrap().auth_state = license.to_view(&settings.license_api_url);
                }
                HeartbeatOutcome::Revoked(reason) => {
                    license.logout(Some(&reason));
                    riot.reset();
                    match_ctx = None;
                    core_fetched_id = None;
                    last_core_view = None;
                    last_match_json = None;
                    pregame_tracker = None;
                    queue_hint = None;
                    shared.lock().unwrap().auth_state = license.to_view(&settings.license_api_url);
                }
                HeartbeatOutcome::TransientError(err) => {
                    license.status_text = format!("Offline grace active ({err})");
                    shared.lock().unwrap().auth_state = license.to_view(&settings.license_api_url);
                }
            }
        }

        if license.revalidate_tick() {
            riot.reset();
            match_ctx = None;
            core_fetched_id = None;
            last_core_view = None;
            shared.lock().unwrap().auth_state = license.to_view(&settings.license_api_url);
        }

        if license.is_authenticated() && !hb_in_flight {
            let api_url = license.effective_api_url(&settings.license_api_url);
            if !api_url.is_empty()
                && last_hb_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(600))
                && let Some(ref sess) = license.session
            {
                hb_in_flight = true;
                last_hb_at = Some(Instant::now());
                let raw_tok = sess.raw_token.clone();
                let last_ver = sess.last_verified_unix;
                let dev_id = license.device_id.clone();
                let htx = hb_tx.clone();
                let notify_hb = Arc::clone(&notify);
                let _ = thread::Builder::new()
                    .name("auth-heartbeat".to_string())
                    .spawn(move || {
                        let client = reqwest::blocking::Client::new();
                        let res = server_heartbeat(&client, &api_url, &raw_tok, &dev_id, last_ver);
                        let _ = htx.send(res);
                        notify_hb();
                    });
            }
        }
        if let Ok(fresh_meta) = meta_rx.try_recv() {
            if let Ok(mut guard) = shared.lock() {
                guard.meta_status = fresh_meta.source_summary.clone();
                guard.meta_index = Some(fresh_meta.clone());
            }
            meta_index = Some(fresh_meta);
        }
        if let Ok(fresh_assets) = asset_rx.try_recv() {
            assets = Arc::new(fresh_assets);
            career.invalidate();
            core_fetched_id = None;
            last_core_view = None;
            last_fingerprint = None;
            let mut guard = shared.lock().unwrap();
            guard.assets = Arc::clone(&assets);
            guard.assets_ready = true;
            guard.asset_status = format!(
                "Synced ({} agents, {} skins)",
                assets.agents.len(),
                assets.weapons.skins.len()
            );
            drop(guard);
            notify();
        }
        let mut delay = POLL_IDLE_SECS;
        let mut mmr_status_note = "Ready".to_string();
        let active_sid = assets.active_season_id.clone();
        let mut queued_alerts: Vec<WorkerAlert> = Vec::new();
        let active_api_url = license.effective_api_url(&settings.license_api_url);
        let active_bearer_token = license
            .session
            .as_ref()
            .map(|s| s.raw_token.clone())
            .unwrap_or_default();
        let device_id_snap = license.device_id.clone();
        let henrik_auth = CloudHenrikAuth {
            api_url: active_api_url.clone(),
            bearer_token: active_bearer_token.clone(),
            device_id: device_id_snap.clone(),
        };

        let (new_state, observed_phase) = if !license.is_authenticated() {
            delay = 2.0;
            (
                AppState::AuthRequired(license.status_text.clone()),
                ClientPhase::NoClient,
            )
        } else {
            match (|| -> Result<(AppState, f64), RiotError> {
            if !riot.is_ready() {
                riot.refresh()?;
            }
            if my_account_xp_level.is_none()
                && let Ok(Some(lvl)) = riot.fetch_account_xp()
            {
                my_account_xp_level = Some(lvl);
            }

            let snap = riot.poll_with_refresh()?;
            backoff = 0.0;

            match snap {
                PollSnapshot::Pregame(match_json) => {
                    core_fetched_id = None;
                    last_core_view = None;
                    let mid = match_json
                        .get("ID")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();

                    let is_new_match = match_ctx
                        .as_ref()
                        .map(|c| c.match_id != mid || c.is_core_game)
                        .unwrap_or(true);
                    if is_new_match {
                        match_ctx = Some(MatchContext::new(mid.clone(), false));
                        if settings.capture_enabled {
                            save_capture(&mid, "pregame_match", &match_json);
                        }
                    }

                    let ctx = match_ctx.as_mut().expect("match_ctx initialized");
                    let ally_players = match_json
                        .get("AllyTeam")
                        .and_then(|a| a.get("Players"))
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let enemy_players = match_json
                        .get("EnemyTeam")
                        .and_then(|e| e.get("Players"))
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);
                    let mut all_players = Vec::with_capacity(ally_players.len() + enemy_players.len());
                    all_players.extend_from_slice(ally_players);
                    all_players.extend_from_slice(enemy_players);

                    if ctx.needs_identity_fetch(&all_players) {
                        ctx.fetch_identity(&riot, &all_players, settings.capture_enabled)?;
                    }

                    let all_puuids: Vec<String> = all_players
                        .iter()
                        .filter_map(|p| p.get("Subject").and_then(Value::as_str).map(str::to_string))
                        .collect();

                    let mut extended = if settings.extended_stats {
                        let match_sid = current_season_id(&all_players);
                        ctx.fetch_extended(
                            &riot,
                            &all_puuids,
                            match_sid.as_deref(),
                            active_sid.as_deref(),
                            settings.capture_enabled,
                        )?
                    } else {
                        HashMap::new()
                    };

                    if henrik_auth.is_enabled() {
                        let reg = riot.region.as_deref().unwrap_or("ap");
                        ctx.enrich_with_henrik(
                            &mut henrik,
                            &henrik_auth,
                            reg,
                            &all_players,
                            active_sid.as_deref(),
                        );
                        if let Some(rev) = henrik.take_revoked_reason() {
                            let _ = revoke_tx.send(rev);
                        }
                        if settings.extended_stats {
                            for p in &all_puuids {
                                if let Some((_, Some(ext))) = ctx.mmr_cache.get(p) {
                                    let prev = extended.remove(p);
                                    if let Some(merged) = merge_extended_stats(prev, Some(ext.clone())) {
                                        extended.insert(p.clone(), merged);
                                    }
                                }
                            }
                        }
                    }
                    mmr_status_note = ctx.last_mmr_status.clone();
                    if !henrik.last_status.is_empty() && !mmr_status_note.contains(&henrik.last_status) {
                        mmr_status_note = format!("{mmr_status_note} • {}", henrik.last_status);
                    }

                    if settings.loadouts_enabled && ctx.needs_loadout_fetch(&all_puuids) {
                        ctx.fetch_loadouts(
                            &riot,
                            &all_puuids,
                            &assets,
                            settings.capture_enabled,
                        )?;
                    }

                    let loadouts = if settings.loadouts_enabled {
                        &ctx.loadouts
                    } else {
                        &HashMap::new()
                    };

                    let my_puuid = riot.puuid.as_deref().unwrap_or("");
                    let extra = ExtraPlayerSources {
                        presences: Some(&ctx.presences),
                        my_account_xp_level,
                        henrik_levels: Some(&ctx.henrik_levels),
                        meta: meta_index.as_ref(),
                    };
                    let mut view = build_pregame_view_model(
                        &match_json,
                        my_puuid,
                        &ctx.names,
                        &ctx.parties,
                        &extended,
                        loadouts,
                        &assets,
                        &extra,
                        settings.swap_sides,
                    );
                    apply_encounters_to_match(&mut view, &encounter_db);
                    if alerted_pregame_id.as_deref() != Some(&view.match_id) && !view.match_id.is_empty() {
                        alerted_pregame_id = Some(view.match_id.clone());
                        queued_alerts.push(WorkerAlert::MatchFound {
                            match_id: view.match_id.clone(),
                            map_name: view.map_name.clone(),
                            queue_name: view.queue_name.clone(),
                            side_label: view.ally_side_label.clone(),
                        });
                    }

                    queue_hint = Some((
                        view.queue_id.clone(),
                        view.queue_name.clone(),
                        view.is_ranked,
                    ));
                    pregame_tracker = Some(PregameTracker {
                        match_id: view.match_id.clone(),
                        map_id: view.map_id.clone(),
                        map_name: view.map_name.clone(),
                        queue_name: view.queue_name.clone(),
                        side_label: view.ally_side_label.clone(),
                        locked: view.ally_summary.locked,
                        total: view.ally_summary.total,
                        phase_state: view.phase_state.clone(),
                        seconds_left: view.seconds_left.unwrap_or(0.0),
                        last_seen: Instant::now(),
                        transition_started: None,
                    });

                    last_match_json = Some((MatchPhaseKind::Pregame, match_json));
                    Ok((AppState::Match(Box::new(view)), POLL_PREGAME_SECS))
                }
                PollSnapshot::CoreGame(match_json) => {
                    pregame_tracker = None;
                    let mid = match_json
                        .get("MatchID")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();

                    let already_loaded = core_fetched_id.as_deref() == Some(&mid)
                        && last_core_view.is_some()
                        && match_ctx
                            .as_ref()
                            .is_some_and(|c| !settings.loadouts_enabled || !c.loadouts.is_empty() || c.loadout_attempts >= 2);

                    if already_loaded {
                        let mut cached_vm = last_core_view.clone().unwrap();
                        let my_puuid = riot.puuid.as_deref().unwrap_or("");
                        if let Some(bundle) = riot.fetch_local_presences() {
                            if let Some(ctx) = match_ctx.as_mut() {
                                ctx.presences.live_scores.extend(bundle.live_scores.clone());
                                ctx.presences
                                    .session_loop_states
                                    .extend(bundle.session_loop_states.clone());
                            }
                            apply_live_score_and_halftime(
                                &mut cached_vm,
                                &bundle,
                                my_puuid,
                                settings.swap_sides,
                            );
                            apply_encounters_to_match(&mut cached_vm, &encounter_db);
                            last_core_view = Some(cached_vm.clone());
                        }
                        if let Some(ctx) = &match_ctx {
                            mmr_status_note = ctx.last_mmr_status.clone();
                        }
                        return Ok((AppState::Match(Box::new(cached_vm)), POLL_INGAME_SCORE_SECS));
                    }

                    if let Some(ctx) = match_ctx.as_mut() {
                        if ctx.match_id != mid || !ctx.is_core_game {
                            ctx.carry_forward_for_core(mid.clone());
                        }
                    } else {
                        match_ctx = Some(MatchContext::new(mid.clone(), true));
                    }
                    if settings.capture_enabled {
                        save_capture(&mid, "core_match", &match_json);
                    }

                    let ctx = match_ctx.as_mut().expect("match_ctx initialized");
                    let players = match_json
                        .get("Players")
                        .and_then(Value::as_array)
                        .map(Vec::as_slice)
                        .unwrap_or(&[]);

                    ctx.fetch_identity(&riot, players, settings.capture_enabled)?;

                    let active_players: Vec<Value> = players
                        .iter()
                        .filter(|p| !p.get("IsCoach").and_then(Value::as_bool).unwrap_or(false))
                        .cloned()
                        .collect();
                    let all_puuids: Vec<String> = active_players
                        .iter()
                        .filter_map(|p| p.get("Subject").and_then(Value::as_str).map(str::to_string))
                        .collect();

                    let mut extended = if settings.extended_stats {
                        let match_sid = current_season_id(&active_players);
                        ctx.fetch_extended(
                            &riot,
                            &all_puuids,
                            match_sid.as_deref(),
                            active_sid.as_deref(),
                            settings.capture_enabled,
                        )?
                    } else {
                        HashMap::new()
                    };

                    if henrik_auth.is_enabled() {
                        let reg = riot.region.as_deref().unwrap_or("ap");
                        ctx.enrich_with_henrik(
                            &mut henrik,
                            &henrik_auth,
                            reg,
                            &active_players,
                            active_sid.as_deref(),
                        );
                        if let Some(rev) = henrik.take_revoked_reason() {
                            let _ = revoke_tx.send(rev);
                        }
                        if settings.extended_stats {
                            for p in &all_puuids {
                                if let Some((_, Some(ext))) = ctx.mmr_cache.get(p) {
                                    let prev = extended.remove(p);
                                    if let Some(merged) = merge_extended_stats(prev, Some(ext.clone())) {
                                        extended.insert(p.clone(), merged);
                                    }
                                }
                            }
                        }
                    }
                    mmr_status_note = ctx.last_mmr_status.clone();
                    if !henrik.last_status.is_empty() && !mmr_status_note.contains(&henrik.last_status) {
                        mmr_status_note = format!("{mmr_status_note} • {}", henrik.last_status);
                    }

                    if settings.loadouts_enabled && ctx.needs_loadout_fetch(&all_puuids) {
                        ctx.fetch_loadouts(
                            &riot,
                            &all_puuids,
                            &assets,
                            settings.capture_enabled,
                        )?;
                    }

                    let loadouts = if settings.loadouts_enabled {
                        &ctx.loadouts
                    } else {
                        &HashMap::new()
                    };

                    let q_hint = queue_hint
                        .as_ref()
                        .map(|(id, name, ranked)| (id.as_str(), name.as_str(), *ranked));
                    let my_puuid = riot.puuid.as_deref().unwrap_or("");
                    let extra = ExtraPlayerSources {
                        presences: Some(&ctx.presences),
                        my_account_xp_level,
                        henrik_levels: Some(&ctx.henrik_levels),
                        meta: meta_index.as_ref(),
                    };
                    let mut view = build_core_game_view_model(
                        &match_json,
                        my_puuid,
                        q_hint,
                        &ctx.names,
                        &ctx.parties,
                        &extended,
                        loadouts,
                        &assets,
                        &extra,
                        settings.swap_sides,
                    );
                    apply_encounters_to_match(&mut view, &encounter_db);

                    core_fetched_id = Some(mid);
                    last_core_view = Some(view.clone());
                    last_match_json = Some((MatchPhaseKind::LiveMatch, match_json));
                    let next_delay = if settings.loadouts_enabled
                        && ctx.loadouts.is_empty()
                        && ctx.loadout_attempts < 2
                    {
                        POLL_PREGAME_SECS
                    } else {
                        POLL_INGAME_SECS
                    };
                    Ok((AppState::Match(Box::new(view)), next_delay))
                }
                PollSnapshot::Menu => {
                    let returning_from_live = core_fetched_id.is_some();
                    if returning_from_live {
                        career.invalidate();
                    }
                    core_fetched_id = None;
                    last_core_view = None;
                    match_ctx = None;
                    last_match_json = None;
                    queue_hint = None;

                    if let Some(ref mut tr) = pregame_tracker {
                        let elapsed_since_seen = tr.last_seen.elapsed().as_secs_f64();
                        let remaining_est = (tr.seconds_left - elapsed_since_seen).max(0.0);
                        let near_end = tr.phase_state == "provisioned"
                            || (tr.total > 0 && tr.locked >= tr.total)
                            || remaining_est <= 4.5;

                        if near_end {
                            let started = *tr.transition_started.get_or_insert_with(Instant::now);
                            if started.elapsed() < Duration::from_secs(8) {
                                return Ok((
                                    AppState::Transitioning(format!(
                                        "Loading {} ({})...",
                                        tr.map_name, tr.side_label
                                    )),
                                    POLL_TRANSITION_SECS,
                                ));
                            }
                        }

                        let dodge = DodgeEvent {
                            match_id: tr.match_id.clone(),
                            map_id: tr.map_id.clone(),
                            map_name: tr.map_name.clone(),
                            queue_name: tr.queue_name.clone(),
                            side_label: tr.side_label.clone(),
                            locked_count: tr.locked,
                            total_count: tr.total,
                            seconds_remaining: Some(remaining_est.ceil() as u64),
                            detected_at_unix: unix_now(),
                        };
                        queued_alerts.push(WorkerAlert::DodgeDetected {
                            match_id: dodge.match_id.clone(),
                            map_name: dodge.map_name.clone(),
                            queue_name: dodge.queue_name.clone(),
                        });
                        last_dodge = Some(dodge.clone());
                        dodge_history.insert(0, dodge);
                        dodge_history.truncate(10);
                        pregame_tracker = None;
                        queue_hint = None;
                        career.invalidate();
                    }

                    career.refresh_if_needed(&riot)?;
                    if let Some(xp) = career.my_account_xp_level {
                        my_account_xp_level = Some(xp);
                    }
                    let my_puuid = riot.puuid.as_deref().unwrap_or("");
                    if !my_puuid.is_empty()
                        && let Some(riot_ext) = career
                            .my_mmr
                            .as_ref()
                            .and_then(|m| summarize_mmr(m, None, active_sid.as_deref()))
                        && (riot_ext.peak_tier > 0 || riot_ext.games.unwrap_or(0) > 0)
                    {
                        let merged = merge_extended_stats(
                            Some(riot_ext),
                            career_ext_disk.get(my_puuid).cloned(),
                        );
                        if let Some(val) = merged {
                            career_ext_disk.insert(my_puuid.to_string(), val);
                            save_career_ext_cache(&career_ext_disk);
                        }
                    }

                    if !my_puuid.is_empty()
                        && henrik_auth.is_enabled()
                        && !henrik_in_flight
                        && henrik.needs_refresh(my_puuid)
                        && let Some((name, tag)) = career.names.get(my_puuid).cloned()
                    {
                        henrik_in_flight = true;
                        let htx = henrik_tx.clone();
                        let wtx = wake_tx.clone();
                        let auth_c = henrik_auth.clone();
                        let reg_c = riot.region.as_deref().unwrap_or("ap").to_string();
                        let puuid_c = my_puuid.to_string();
                        let sid_c = active_sid.clone();
                        let pref_c = henrik.preferred_addr();
                        let _ = thread::Builder::new()
                            .name("henrik-career".to_string())
                            .spawn(move || {
                                let mut hf = HenrikFallback::new();
                                hf.set_preferred(pref_c);
                                let ext = hf.fetch_mmr(
                                    &auth_c,
                                    &reg_c,
                                    &name,
                                    &tag,
                                    &puuid_c,
                                    sid_c.as_deref(),
                                );
                                let rev = hf.take_revoked_reason();
                                let pref_out = hf.preferred_addr();
                                let status_out = hf.last_status.clone();
                                let _ = htx.send((puuid_c, ext, status_out, rev, pref_out));
                                let _ = wtx.send(WorkerCmd::RebuildSnapshot);
                            });
                    }

                    let my_henrik_ext = merge_extended_stats(
                        henrik.cached_mmr(my_puuid),
                        career_ext_disk.get(my_puuid).cloned(),
                    );
                    let mut status_bits: Vec<String> = Vec::new();
                    if !career.last_my_mmr_status.is_empty() {
                        status_bits.push(career.last_my_mmr_status.clone());
                    }
                    if henrik_in_flight {
                        status_bits.push("Henrik syncing...".to_string());
                    } else if !henrik.last_status.is_empty() {
                        status_bits.push(henrik.last_status.clone());
                    }
                    if !status_bits.is_empty() {
                        mmr_status_note = status_bits.join(" • ");
                    }
                    let hub = assemble_career_hub(
                        my_puuid,
                        &career,
                        my_henrik_ext.as_ref(),
                        my_account_xp_level,
                        &assets,
                        last_dodge.clone(),
                        dodge_history.clone(),
                        &mut encounter_db,
                    );
                    Ok((AppState::Menu(Box::new(hub)), POLL_MENU_SECS))
                }
                PollSnapshot::Error(detail) => {
                    last_match_json = None;
                    Ok((AppState::Error(detail), POLL_MENU_SECS))
                }
            }
        })() {
            Ok((st, d)) => {
                delay = d;
                let phase = match &st {
                    AppState::Match(_) => ClientPhase::InGame,
                    AppState::Menu(_) | AppState::Transitioning(_) => ClientPhase::ClientReady,
                    AppState::AuthRequired(_) => ClientPhase::NoClient,
                    AppState::Waiting(_) | AppState::Error(_) => {
                        if riot.local_api_connected {
                            ClientPhase::ClientReady
                        } else {
                            ClientPhase::NoClient
                        }
                    }
                };
                (st, phase)
            }
            Err(RiotError::Setup(msg)) => {
                let local_alive = riot.local_api_connected;
                riot.reset();
                match_ctx = None;
                my_account_xp_level = None;
                last_match_json = None;
                core_fetched_id = None;
                last_core_view = None;
                pregame_tracker = None;
                queue_hint = None;
                if local_alive {
                    (
                        AppState::Waiting(format!(
                            "Riot Client active — launch VALORANT to begin scouting. ({msg})"
                        )),
                        ClientPhase::ClientReady,
                    )
                } else {
                    (
                        AppState::Waiting(format!(
                            "Riot Client is not running. Launch Riot Client or VALORANT. ({msg})"
                        )),
                        ClientPhase::NoClient,
                    )
                }
            }
            Err(RiotError::RateLimited(secs)) => {
                delay = secs.max(POLL_MENU_SECS);
                (
                    AppState::Waiting(format!(
                        "Rate limited by Riot API (retrying in {:.0}s)...",
                        delay
                    )),
                    if riot.local_api_connected {
                        ClientPhase::ClientReady
                    } else {
                        ClientPhase::NoClient
                    },
                )
            }
            Err(RiotError::AuthExpired(msg) | RiotError::Network(msg)) => {
                riot.reset();
                backoff = (backoff * 2.0).max(1.0).min(BACKOFF_MAX_SECS);
                delay = backoff;
                (
                    AppState::Waiting(format!("Reconnecting to Riot Client ({msg})...")),
                    ClientPhase::NoClient,
                )
            }
        }
        };

        if !queued_alerts.is_empty() {
            let mut guard = shared.lock().unwrap();
            guard.pending_alerts.extend(queued_alerts);
        }
        let val_running_now = crate::autostart::is_valorant_running();
        let val_just_launched = !prev_valorant_running && val_running_now;
        prev_valorant_running = val_running_now;
        if settings.auto_launch_valorant && !val_running_now && delay > 2.0 {
            delay = 2.0;
        }
        {
            let mut guard = shared.lock().unwrap();
            guard.lockfile_present = RiotClient::lockfile_exists();
            guard.client_phase = observed_phase;
            if val_just_launched {
                guard.valorant_launch_wake = true;
            }
            if !boot_latched {
                guard.boot = BootProgress {
                    progress: 100,
                    step: "04/04".into(),
                    message: "[04/04] INITIALIZING IPC BRIDGE & HOTKEYS...".into(),
                    ready: true,
                };
                boot_latched = true;
            }
        }
        if val_just_launched {
            notify();
        }
        if !startup_update_checked && license.is_authenticated() {
            startup_update_checked = true;
            if settings.auto_update_enabled {
                spawn_update_check(
                    Arc::clone(&shared),
                    Arc::clone(&cached_release),
                    Arc::clone(&update_busy),
                    active_api_url.clone(),
                    active_bearer_token.clone(),
                    license.device_id.clone(),
                    settings.update_repo.clone(),
                    settings.github_token.clone(),
                    Arc::clone(&notify),
                );
            }
        }
        publish_state(
            &new_state,
            observed_phase,
            &mmr_status_note,
            &shared,
            &mut last_fingerprint,
            &mut last_state_tag,
            notify.as_ref(),
        );

        let mut rebuild_needed = false;
        let deadline = Instant::now() + Duration::from_secs_f64(delay);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match cmd_rx.recv_timeout(remaining) {
                Ok(WorkerCmd::Shutdown) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(WorkerCmd::PollNow) => {
                    career.invalidate();
                    henrik.invalidate();
                    henrik_in_flight = false;
                    core_fetched_id = None;
                    break;
                }
                Ok(WorkerCmd::RebuildSnapshot) => {
                    break;
                }
                Ok(WorkerCmd::DumpDiagnostics) => {
                    let msg = match riot.dump_redacted_diagnostics(active_sid.as_deref()) {
                        Ok(p) => format!("Saved {}", p.display()),
                        Err(e) => format!("Dump failed: {e}"),
                    };
                    let mut guard = shared.lock().unwrap();
                    guard.diag_status = Some(msg);
                    drop(guard);
                    notify();
                }
                Ok(WorkerCmd::DismissDodge) => {
                    last_dodge = None;
                    if let AppState::Menu(_) = &new_state {
                        let my_puuid = riot.puuid.as_deref().unwrap_or("");
                        let hub = assemble_career_hub(
                            my_puuid,
                            &career,
                            None,
                            my_account_xp_level,
                            &assets,
                            None,
                            dodge_history.clone(),
                            &mut encounter_db,
                        );
                        publish_state(
                            &AppState::Menu(Box::new(hub)),
                            ClientPhase::ClientReady,
                            &mmr_status_note,
                            &shared,
                            &mut last_fingerprint,
                            &mut last_state_tag,
                            notify.as_ref(),
                        );
                    }
                }
                Ok(WorkerCmd::UpdateSettings(new_settings)) => {
                    let prev_ext = settings.extended_stats;
                    let prev_load = settings.loadouts_enabled;
                    let prev_swap = settings.swap_sides;
                    let api_changed = settings.license_api_url != new_settings.license_api_url;
                    let server_added = settings.license_api_url.is_empty()
                        && !new_settings.license_api_url.is_empty();
                    settings = new_settings;
                    if api_changed {
                        shared.lock().unwrap_or_else(|e| e.into_inner()).auth_state =
                            license.to_view(&settings.license_api_url);
                        notify();
                    }
                    if server_added {
                        core_fetched_id = None;
                        break;
                    }
                    if (prev_ext != settings.extended_stats
                        || prev_load != settings.loadouts_enabled
                        || prev_swap != settings.swap_sides)
                        && last_match_json.is_some()
                    {
                        rebuild_needed = true;
                        break;
                    }
                }
                Ok(WorkerCmd::LoginWithServer {
                    api_url,
                    email,
                    secret_or_key,
                }) => {
                    let clean_url = if api_url.trim().is_empty() {
                        license.effective_api_url(&settings.license_api_url)
                    } else {
                        api_url.trim().trim_end_matches('/').to_string()
                    };
                    if clean_url.is_empty() || email.trim().is_empty() || secret_or_key.trim().is_empty() {
                        license.status_text =
                            "Enter Website License Server URL, account email, and license key.".into();
                        shared.lock().unwrap().auth_state =
                            license.to_view(&settings.license_api_url);
                        notify();
                    } else {
                        license.checking = true;
                        license.status_text = format!("Authenticating with {clean_url}...");
                        shared.lock().unwrap().auth_state =
                            license.to_view(&settings.license_api_url);
                        notify();
                        let ltx = login_tx.clone();
                        let dev_id = license.device_id.clone();
                        let notify_login = Arc::clone(&notify);
                        let _ = thread::Builder::new()
                            .name("auth-login".to_string())
                            .spawn(move || {
                                let client = reqwest::blocking::Client::new();
                                let res = server_login(
                                    &client,
                                    &clean_url,
                                    &email,
                                    &secret_or_key,
                                    &dev_id,
                                )
                                .map(|(tok, ip_hint)| (clean_url, tok, ip_hint));
                                let _ = ltx.send(res);
                                notify_login();
                            });
                    }
                }
                Ok(WorkerCmd::ActivateToken { api_url, raw_token }) => {
                    let clean_url = if api_url.trim().is_empty() {
                        license.effective_api_url(&settings.license_api_url)
                    } else {
                        api_url.trim().trim_end_matches('/').to_string()
                    };
                    match license.activate_raw_token(&raw_token, &clean_url, None) {
                        Ok(_) => {
                            backoff = 0.0;
                            if !clean_url.is_empty() && settings.license_api_url != clean_url {
                                settings.license_api_url = clean_url.clone();
                                crate::models::save_settings(&settings);
                            }
                            let av = license.to_view(&settings.license_api_url);
                            {
                                let mut g = shared.lock().unwrap_or_else(|e| e.into_inner());
                                g.auth_state = av;
                            }
                            break;
                        }
                        Err(e) => {
                            license.status_text = e.clone();
                            {
                                let mut g = shared.lock().unwrap();
                                g.auth_state = license.to_view(&settings.license_api_url);
                                g.state = AppState::AuthRequired(e);
                            }
                            notify();
                        }
                    }
                }
                Ok(WorkerCmd::Logout) => {
                    license.logout(None);
                    riot.reset();
                    match_ctx = None;
                    core_fetched_id = None;
                    last_core_view = None;
                    last_match_json = None;
                    pregame_tracker = None;
                    queue_hint = None;
                    {
                        let mut g = shared.lock().unwrap();
                        g.auth_state = license.to_view(&settings.license_api_url);
                        g.state = AppState::AuthRequired(license.status_text.clone());
                    }
                    break;
                }
                Ok(WorkerCmd::CheckUpdate) => {
                    if !license.is_authenticated() {
                        shared.lock().unwrap().update_state.status_text =
                            "Authenticate your ValTrack license to check updates.".into();
                        notify();
                        continue;
                    }
                    spawn_update_check(
                        Arc::clone(&shared),
                        Arc::clone(&cached_release),
                        Arc::clone(&update_busy),
                        active_api_url.clone(),
                        active_bearer_token.clone(),
                        license.device_id.clone(),
                        settings.update_repo.clone(),
                        settings.github_token.clone(),
                        Arc::clone(&notify),
                    );
                }
                Ok(WorkerCmd::InstallUpdate) => {
                    if !license.is_authenticated() {
                        shared.lock().unwrap().update_state.status_text =
                            "Authenticate your ValTrack license before installing updates.".into();
                        notify();
                        continue;
                    }
                    spawn_update_install(
                        Arc::clone(&shared),
                        Arc::clone(&cached_release),
                        Arc::clone(&update_busy),
                        active_api_url.clone(),
                        active_bearer_token.clone(),
                        license.device_id.clone(),
                        settings.update_repo.clone(),
                        settings.github_token.clone(),
                        Arc::clone(&notify),
                    );
                }
                Ok(WorkerCmd::RefreshAssets) => {
                    let mtx = meta_tx.clone();
                    let _ = thread::Builder::new()
                        .name("meta-refresh".to_string())
                        .spawn(move || {
                            if let Ok(fresh) = crate::meta::refresh_meta_index() {
                                fresh.save();
                                let _ = mtx.send(fresh);
                            }
                        });
                    let atx = asset_tx.clone();
                    let client_clone = riot.remote.clone();
                    let _ = thread::Builder::new()
                        .name("asset-refresh".to_string())
                        .spawn(move || {
                            if let Ok(fresh) = AssetIndex::download(&client_clone) {
                                prewarm_core_icons(&client_clone, &fresh, &AssetIndex::icons_dir());
                                let _ = atx.send(fresh);
                            }
                        });
                }
                Err(RecvTimeoutError::Timeout) => break,
            }
        }

        if rebuild_needed
            && let (Some((kind, match_json)), Some(ctx)) = (&last_match_json, &mut match_ctx)
        {
            let players: Vec<Value> = match kind {
                MatchPhaseKind::Pregame => {
                    let a = match_json
                        .get("AllyTeam")
                        .and_then(|x| x.get("Players"))
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    let e = match_json
                        .get("EnemyTeam")
                        .and_then(|x| x.get("Players"))
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    [a, e].concat()
                }
                MatchPhaseKind::LiveMatch => match_json
                    .get("Players")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default(),
            };
            let all_puuids: Vec<String> = players
                .iter()
                .filter_map(|p| p.get("Subject").and_then(Value::as_str).map(str::to_string))
                .collect();
            let extended = if settings.extended_stats {
                let mut map = HashMap::new();
                for p in &all_puuids {
                    if let Some((_, Some(ext))) = ctx.mmr_cache.get(p) {
                        map.insert(p.clone(), ext.clone());
                    }
                }
                map
            } else {
                HashMap::new()
            };
            let loadouts = if settings.loadouts_enabled {
                &ctx.loadouts
            } else {
                &HashMap::new()
            };
            let my_puuid = riot.puuid.as_deref().unwrap_or("");
            let extra = ExtraPlayerSources {
                presences: Some(&ctx.presences),
                my_account_xp_level,
                henrik_levels: Some(&ctx.henrik_levels),
                meta: meta_index.as_ref(),
            };
            let mut view = match kind {
                MatchPhaseKind::Pregame => build_pregame_view_model(
                    match_json,
                    my_puuid,
                    &ctx.names,
                    &ctx.parties,
                    &extended,
                    loadouts,
                    &assets,
                    &extra,
                    settings.swap_sides,
                ),
                MatchPhaseKind::LiveMatch => {
                    let q_hint = queue_hint
                        .as_ref()
                        .map(|(id, name, ranked)| (id.as_str(), name.as_str(), *ranked));
                    build_core_game_view_model(
                        match_json,
                        my_puuid,
                        q_hint,
                        &ctx.names,
                        &ctx.parties,
                        &extended,
                        loadouts,
                        &assets,
                        &extra,
                        settings.swap_sides,
                    )
                }
            };
            apply_encounters_to_match(&mut view, &encounter_db);
            if *kind == MatchPhaseKind::LiveMatch {
                last_core_view = Some(view.clone());
            }
            publish_state(
                &AppState::Match(Box::new(view)),
                ClientPhase::InGame,
                &ctx.last_mmr_status,
                &shared,
                &mut last_fingerprint,
                &mut last_state_tag,
                notify.as_ref(),
            );
        }
    }
}

fn publish_state(
    new_state: &AppState,
    client_phase: ClientPhase,
    mmr_status: &str,
    shared: &Arc<Mutex<SharedSnapshot>>,
    last_fingerprint: &mut Option<String>,
    last_state_tag: &mut Option<String>,
    notify: &(dyn Fn() + Send + Sync),
) {
    let phase_code = match client_phase {
        ClientPhase::NoClient => "NO_CLIENT",
        ClientPhase::ClientReady => "CLIENT_READY",
        ClientPhase::InGame => "IN_GAME",
    };
    let should_repaint = match new_state {
        AppState::Match(vm) => {
            let fp = vm.change_fingerprint();
            let tag = format!("{phase_code}:{}", new_state.state_tag());
            let changed =
                last_fingerprint.as_ref() != Some(&fp) || last_state_tag.as_ref() != Some(&tag);
            *last_fingerprint = Some(fp);
            *last_state_tag = Some(tag);
            changed
        }
        AppState::Menu(hub) => {
            let fp = serde_json::to_string(hub.as_ref()).unwrap_or_default();
            let tag = format!("{phase_code}:MENU");
            let changed =
                last_fingerprint.as_ref() != Some(&fp) || last_state_tag.as_ref() != Some(&tag);
            *last_fingerprint = Some(fp);
            *last_state_tag = Some(tag);
            changed
        }
        AppState::Waiting(msg) => {
            let tag = format!("{phase_code}:WAITING:{msg}");
            let changed = last_state_tag.as_ref() != Some(&tag);
            *last_fingerprint = None;
            *last_state_tag = Some(tag);
            changed
        }
        AppState::AuthRequired(msg) => {
            let tag = format!("{phase_code}:AUTH:{msg}");
            let changed = last_state_tag.as_ref() != Some(&tag);
            *last_fingerprint = None;
            *last_state_tag = Some(tag);
            changed
        }
        AppState::Transitioning(msg) => {
            let tag = format!("{phase_code}:TRANS:{msg}");
            let changed = last_state_tag.as_ref() != Some(&tag);
            *last_fingerprint = None;
            *last_state_tag = Some(tag);
            changed
        }
        AppState::Error(msg) => {
            let tag = format!("{phase_code}:ERROR:{msg}");
            let changed = last_state_tag.as_ref() != Some(&tag);
            *last_fingerprint = None;
            *last_state_tag = Some(tag);
            changed
        }
    };

    {
        let mut guard = shared.lock().unwrap();
        guard.state = new_state.clone();
        guard.client_phase = client_phase;
        guard.mmr_status = mmr_status.to_string();
        guard.last_updated = Instant::now();
    }

    if should_repaint {
        notify();
    }
}

#[allow(clippy::too_many_arguments)]
fn assemble_career_hub(
    my_puuid: &str,
    career: &CareerCache,
    my_henrik_ext: Option<&crate::models::ExtendedStats>,
    my_account_xp_level: Option<u32>,
    assets: &AssetIndex,
    last_dodge: Option<DodgeEvent>,
    dodge_history: Vec<DodgeEvent>,
    encounter_db: &mut EncounterDb,
) -> CareerHubView {
    let wallet = career
        .wallet_js
        .as_ref()
        .and_then(|w| parse_wallet(w, assets));
    let parsed_store = career
        .store_js
        .as_ref()
        .map(|s| parse_storefront_full(s, assets))
        .unwrap_or_default();
    let store_remaining_secs = career
        .effective_store_remaining_secs()
        .or(parsed_store.daily_remaining_secs);

    let mut hub = build_career_hub(
        my_puuid,
        &career.names,
        career.my_mmr.as_ref(),
        my_henrik_ext,
        my_account_xp_level,
        career.party_js.as_ref(),
        career.comp_updates.as_ref(),
        &career.match_details,
        &career.presences,
        wallet,
        parsed_store.daily,
        store_remaining_secs,
        assets,
        last_dodge,
        dodge_history,
    );
    hub.night_market = parsed_store.night_market;
    hub.night_market_remaining_secs = parsed_store.night_market_remaining_secs;

    let now = unix_now();
    let mut enc_dirty = false;
    for rm in &hub.recent_matches {
        if let Some(ref sb) = rm.scoreboard
            && encounter_db.ingest_match(&rm.match_id, my_puuid, rm.won, &sb.allies, &sb.enemies, now)
        {
            enc_dirty = true;
        }
    }
    if enc_dirty {
        encounter_db.save();
    }

    hub
}
