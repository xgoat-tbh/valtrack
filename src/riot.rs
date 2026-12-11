use crate::assets::AssetIndex;
use crate::models::{
    CAREER_REFRESH_SECS, CAPTURE_DIR, CLIENT_PLATFORM, EquippedWeapon, ExtendedStats,
    LOADOUT_FETCH_ATTEMPTS, MMR_TTL_SECS, NAME_FETCH_ATTEMPTS, rank_name, region_to_shard,
};
use crate::licensing::read_user_env_var;
use crate::parsers::{
    PresenceBundle, is_release_version, merge_extended_stats, normalize_client_version,
    parse_account_xp_level, parse_henrik_account_v2, parse_henrik_mmr_v3, parse_loadouts,
    parse_name_service, parse_participants, parse_presences_bundle, parse_shooter_log, redact_json,
    summarize_mmr,
};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use reqwest::blocking::{Client, Response};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue, USER_AGENT};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const RIOT_USER_AGENT: &str = "ShooterGame/13 Windows/10.0.19045.1.256.64bit";

#[derive(Debug, Clone)]
pub enum RiotError {
    Setup(String),
    AuthExpired(String),
    RateLimited(f64),
    Network(String),
}

impl std::fmt::Display for RiotError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RiotError::Setup(msg) => write!(f, "{msg}"),
            RiotError::AuthExpired(msg) => write!(f, "{msg}"),
            RiotError::RateLimited(secs) => write!(f, "HTTP 429 (retrying in {:.0}s)", secs),
            RiotError::Network(msg) => write!(f, "{msg}"),
        }
    }
}

pub enum PollSnapshot {
    Pregame(Value),
    CoreGame(Value),
    Menu,
    Error(String),
}

pub struct RiotClient {
    local: Client,
    pub remote: Client,
    port: Option<String>,
    local_auth: Option<String>,
    riot_headers: Option<HeaderMap>,
    pub puuid: Option<String>,
    pub region: Option<String>,
    shard: Option<String>,
    pub local_api_connected: bool,
}

pub fn build_ipv4_client(
    user_agent: &str,
    resolve_pair: Option<(&str, SocketAddr)>,
    connect_secs: u64,
    timeout_secs: u64,
) -> Client {
    let apply_common = |mut b: reqwest::blocking::ClientBuilder| {
        if !user_agent.is_empty() {
            b = b.user_agent(user_agent);
        }
        if let Some((host, addr)) = resolve_pair {
            b = b.resolve(host, addr);
        }
        b.connect_timeout(Duration::from_secs(connect_secs))
            .timeout(Duration::from_secs(timeout_secs))
    };

    let v4_builder = apply_common(
        Client::builder().local_address(IpAddr::V4(Ipv4Addr::UNSPECIFIED)),
    );
    if let Ok(c) = v4_builder.build() {
        return c;
    }
    apply_common(Client::builder())
        .build()
        .unwrap_or_else(|_| Client::new())
}

impl RiotClient {
    pub fn new() -> Self {
        let local = Client::builder()
            .danger_accept_invalid_certs(true)
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(4))
            .build()
            .expect("build local HTTP client");
        let remote = build_ipv4_client(RIOT_USER_AGENT, None, 4, 12);

        Self {
            local,
            remote,
            port: None,
            local_auth: None,
            riot_headers: None,
            puuid: None,
            region: None,
            shard: None,
            local_api_connected: false,
        }
    }

    pub fn reset(&mut self) {
        self.port = None;
        self.local_auth = None;
        self.riot_headers = None;
        self.puuid = None;
        self.region = None;
        self.shard = None;
        self.local_api_connected = false;
    }

    pub fn is_ready(&self) -> bool {
        self.riot_headers.is_some()
            && self.puuid.is_some()
            && self.region.is_some()
            && self.shard.is_some()
    }

    fn lockfile_path() -> Result<PathBuf, RiotError> {
        let local_app_data = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| RiotError::Setup("LOCALAPPDATA is not set on this system.".into()))?;
        Ok(PathBuf::from(local_app_data).join(r"Riot Games\Riot Client\Config\lockfile"))
    }

    pub fn lockfile_exists() -> bool {
        Self::lockfile_path().is_ok_and(|p| p.is_file())
    }

    fn shooter_log_path() -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA")
            .map(|p| PathBuf::from(p).join(r"VALORANT\Saved\Logs\ShooterGame.log"))
    }

    fn read_lockfile(&self) -> Result<(String, String), RiotError> {
        let path = Self::lockfile_path()?;
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(RiotError::Setup(
                    "Riot Client is not running (lockfile not found).".into(),
                ));
            }
            Err(e) => {
                return Err(RiotError::Setup(format!(
                    "Could not read the lockfile ({e})."
                )));
            }
        };
        let parts: Vec<&str> = raw.trim().split(':').collect();
        if parts.len() != 5 {
            return Err(RiotError::Setup(
                "Riot Client is still starting (lockfile not ready).".into(),
            ));
        }
        Ok((parts[2].to_string(), parts[3].to_string()))
    }

    pub fn local_get(&self, path: &str) -> Result<Response, RiotError> {
        let port = self
            .port
            .as_deref()
            .ok_or_else(|| RiotError::Setup("Local Riot port missing.".into()))?;
        let auth = self
            .local_auth
            .as_deref()
            .ok_or_else(|| RiotError::Setup("Local auth header missing.".into()))?;
        let url = format!("https://127.0.0.1:{port}{path}");
        self.local
            .get(url)
            .header(AUTHORIZATION, auth)
            .send()
            .map_err(|e| RiotError::Network(e.to_string()))
    }

    fn fetch_entitlements(&self) -> Result<(String, String, String), RiotError> {
        let resp = self.local_get("/entitlements/v1/token").map_err(|_| {
            RiotError::Setup("Riot Client local API is not reachable yet.".into())
        })?;
        let status = resp.status();
        if !status.is_success() {
            return Err(RiotError::Setup(format!(
                "Waiting for Riot login (entitlements HTTP {}).",
                status.as_u16()
            )));
        }
        let d: Value = resp.json().map_err(|_| {
            RiotError::Setup("Riot Client returned an unexpected token response.".into())
        })?;
        let access_token = d
            .get("accessToken")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| RiotError::Setup("Waiting for Riot access token.".into()))?;
        let ent_token = d
            .get("token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| RiotError::Setup("Waiting for Riot entitlements token.".into()))?;
        let subject = d
            .get("subject")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| RiotError::Setup("Waiting for Riot account subject.".into()))?;
        Ok((
            access_token.to_string(),
            ent_token.to_string(),
            subject.to_string(),
        ))
    }

    fn from_sessions(&self) -> (Option<String>, Option<String>) {
        let Ok(resp) = self.local_get("/product-session/v1/external-sessions") else {
            return (None, None);
        };
        if !resp.status().is_success() {
            return (None, None);
        }
        let Ok(val) = resp.json::<Value>() else {
            return (None, None);
        };
        let Some(map) = val.as_object() else {
            return (None, None);
        };
        for session in map.values() {
            if session.get("productId").and_then(Value::as_str) != Some("valorant") {
                continue;
            }
            let version = session
                .get("version")
                .and_then(Value::as_str)
                .filter(|v| is_release_version(v))
                .map(normalize_client_version);
            let region = session
                .get("launchConfiguration")
                .and_then(|lc| lc.get("arguments"))
                .and_then(Value::as_array)
                .and_then(|args| {
                    args.iter().find_map(|a| {
                        a.as_str()
                            .and_then(|s| s.strip_prefix("-ares-deployment="))
                            .filter(|r| !r.is_empty())
                            .map(str::to_string)
                    })
                });
            return (version, region);
        }
        (None, None)
    }

    fn version_from_valorant_api(&self) -> Option<String> {
        let resp = self
            .remote
            .get("https://valorant-api.com/v1/version")
            .send()
            .ok()?;
        let val: Value = resp.json().ok()?;
        let v = val.get("data")?.get("riotClientVersion")?.as_str()?;
        is_release_version(v).then(|| normalize_client_version(v))
    }

    pub fn refresh(&mut self) -> Result<(), RiotError> {
        self.local_api_connected = false;
        let (port, password) = self.read_lockfile()?;
        self.port = Some(port);
        let basic = STANDARD.encode(format!("riot:{password}"));
        self.local_auth = Some(format!("Basic {basic}"));

        let (access_token, ent_token, puuid) = self.fetch_entitlements()?;
        self.local_api_connected = true;

        let mut log_info = Self::shooter_log_path()
            .and_then(|p| fs::read(&p).ok())
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .map(|txt| parse_shooter_log(&txt))
            .unwrap_or_default();

        if log_info.version.is_none() || log_info.region.is_none() {
            let (sess_ver, sess_reg) = self.from_sessions();
            if log_info.version.is_none() {
                log_info.version = sess_ver;
            }
            if log_info.region.is_none() {
                log_info.region = sess_reg;
            }
        }
        if log_info.version.is_none() {
            log_info.version = self.version_from_valorant_api();
        }
        if let Some(reg) = log_info.region.as_deref()
            && log_info.shard.is_none()
        {
            log_info.shard = region_to_shard(reg).map(str::to_string);
        }

        let (Some(version), Some(region), Some(shard)) =
            (log_info.version, log_info.region, log_info.shard)
        else {
            return Err(RiotError::Setup(
                "VALORANT is starting (version / region not available yet).".into(),
            ));
        };

        let mut headers = HeaderMap::new();
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {access_token}"))
                .map_err(|_| RiotError::Setup("Invalid bearer token header.".into()))?,
        );
        headers.insert(
            "X-Riot-Entitlements-JWT",
            HeaderValue::from_str(&ent_token)
                .map_err(|_| RiotError::Setup("Invalid entitlements header.".into()))?,
        );
        headers.insert(
            "X-Riot-ClientVersion",
            HeaderValue::from_str(&version)
                .map_err(|_| RiotError::Setup("Invalid client version header.".into()))?,
        );
        headers.insert(
            "X-Riot-ClientPlatform",
            HeaderValue::from_static(CLIENT_PLATFORM),
        );
        headers.insert(USER_AGENT, HeaderValue::from_static(RIOT_USER_AGENT));

        self.puuid = Some(puuid);
        self.region = Some(region);
        self.shard = Some(shard);
        self.riot_headers = Some(headers);
        Ok(())
    }

    fn check_response(resp: Response, path: &str) -> Result<Response, RiotError> {
        let code = resp.status().as_u16();
        if code == 400 || code == 401 {
            return Err(RiotError::AuthExpired(format!("HTTP {code} on {path}")));
        }
        if code == 429 {
            let wait = resp
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<f64>().ok())
                .unwrap_or(5.0);
            return Err(RiotError::RateLimited(wait));
        }
        Ok(resp)
    }

    pub fn glz_get(&self, path: &str) -> Result<Response, RiotError> {
        let region = self
            .region
            .as_deref()
            .ok_or_else(|| RiotError::Setup("Region unavailable.".into()))?;
        let shard = self
            .shard
            .as_deref()
            .ok_or_else(|| RiotError::Setup("Shard unavailable.".into()))?;
        let headers = self
            .riot_headers
            .as_ref()
            .ok_or_else(|| RiotError::Setup("Riot headers unavailable.".into()))?;

        let url = format!("https://glz-{region}-1.{shard}.a.pvp.net{path}");
        let resp = self
            .remote
            .get(url)
            .headers(headers.clone())
            .send()
            .map_err(|e| RiotError::Network(e.to_string()))?;
        Self::check_response(resp, path)
    }

    pub fn pd_get(&self, path: &str) -> Result<Response, RiotError> {
        let shard = self
            .shard
            .as_deref()
            .ok_or_else(|| RiotError::Setup("Shard unavailable.".into()))?;
        let headers = self
            .riot_headers
            .as_ref()
            .ok_or_else(|| RiotError::Setup("Riot headers unavailable.".into()))?;

        let url = format!("https://pd.{shard}.a.pvp.net{path}");
        let resp = self
            .remote
            .get(url)
            .headers(headers.clone())
            .send()
            .map_err(|e| RiotError::Network(e.to_string()))?;
        Self::check_response(resp, path)
    }

    pub fn pd_post(&self, path: &str, body: &Value) -> Result<Response, RiotError> {
        let shard = self
            .shard
            .as_deref()
            .ok_or_else(|| RiotError::Setup("Shard unavailable.".into()))?;
        let headers = self
            .riot_headers
            .as_ref()
            .ok_or_else(|| RiotError::Setup("Riot headers unavailable.".into()))?;

        let url = format!("https://pd.{shard}.a.pvp.net{path}");
        let resp = self
            .remote
            .post(url)
            .headers(headers.clone())
            .json(body)
            .send()
            .map_err(|e| RiotError::Network(e.to_string()))?;
        Self::check_response(resp, path)
    }

    pub fn fetch_local_presences(&self) -> Option<PresenceBundle> {
        let resp = self.local_get("/chat/v4/presences").ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let js: Value = resp.json().ok()?;
        Some(parse_presences_bundle(&js))
    }

    pub fn pd_name_service(&self, puuids: &[String]) -> Result<HashMap<String, (String, String)>, RiotError> {
        if puuids.is_empty() {
            return Ok(HashMap::new());
        }
        let shard = self
            .shard
            .as_deref()
            .ok_or_else(|| RiotError::Setup("Shard unavailable.".into()))?;
        let headers = self
            .riot_headers
            .as_ref()
            .ok_or_else(|| RiotError::Setup("Riot headers unavailable.".into()))?;

        let path = "/name-service/v2/players";
        let url = format!("https://pd.{shard}.a.pvp.net{path}");
        let resp = self
            .remote
            .put(url)
            .headers(headers.clone())
            .json(puuids)
            .send()
            .map_err(|e| RiotError::Network(e.to_string()))?;
        let resp = Self::check_response(resp, path)?;
        if !resp.status().is_success() {
            return Ok(HashMap::new());
        }
        let js: Value = resp.json().unwrap_or(Value::Null);
        Ok(parse_name_service(&js))
    }

    pub fn poll_game_state(&self) -> Result<PollSnapshot, RiotError> {
        let puuid = self
            .puuid
            .as_deref()
            .ok_or_else(|| RiotError::Setup("PUUID missing.".into()))?;
        let pre = self.glz_get(&format!("/pregame/v1/players/{puuid}"))?;
        match pre.status().as_u16() {
            200 => {
                let js: Value = pre.json().unwrap_or(Value::Null);
                if let Some(match_id) = js.get("MatchID").and_then(Value::as_str)
                    && !match_id.is_empty()
                {
                    let m = self.glz_get(&format!("/pregame/v1/matches/{match_id}"))?;
                    return match m.status().as_u16() {
                        200 => Ok(PollSnapshot::Pregame(m.json().unwrap_or(Value::Null))),
                        404 => Ok(PollSnapshot::Menu),
                        code => Ok(PollSnapshot::Error(format!("pre-game match HTTP {code}"))),
                    };
                }
                Ok(PollSnapshot::Menu)
            }
            404 => {
                let core = self.glz_get(&format!("/core-game/v1/players/{puuid}"))?;
                match core.status().as_u16() {
                    200 => {
                        let js: Value = core.json().unwrap_or(Value::Null);
                        if let Some(match_id) = js.get("MatchID").and_then(Value::as_str)
                            && !match_id.is_empty()
                        {
                            let m = self.glz_get(&format!("/core-game/v1/matches/{match_id}"))?;
                            return match m.status().as_u16() {
                                200 => Ok(PollSnapshot::CoreGame(m.json().unwrap_or(Value::Null))),
                                404 => Ok(PollSnapshot::Menu),
                                code => Ok(PollSnapshot::Error(format!("core-game match HTTP {code}"))),
                            };
                        }
                        Ok(PollSnapshot::Menu)
                    }
                    404 => Ok(PollSnapshot::Menu),
                    code => Ok(PollSnapshot::Error(format!("core-game HTTP {code}"))),
                }
            }
            code => Ok(PollSnapshot::Error(format!("pre-game HTTP {code}"))),
        }
    }

    pub fn poll_with_refresh(&mut self) -> Result<PollSnapshot, RiotError> {
        match self.poll_game_state() {
            Err(RiotError::AuthExpired(_)) => {
                self.refresh()?;
                self.poll_game_state()
            }
            other => other,
        }
    }

    pub fn fetch_my_party(&self) -> Result<Option<Value>, RiotError> {
        let Some(puuid) = self.puuid.as_deref() else {
            return Ok(None);
        };
        let resp = self.glz_get(&format!("/parties/v1/players/{puuid}"))?;
        if !resp.status().is_success() {
            return Ok(None);
        }
        let js: Value = resp.json().unwrap_or(Value::Null);
        let Some(party_id) = js.get("CurrentPartyID").and_then(Value::as_str) else {
            return Ok(None);
        };
        if party_id.is_empty() {
            return Ok(None);
        }
        let party_resp = self.glz_get(&format!("/parties/v1/parties/{party_id}"))?;
        if !party_resp.status().is_success() {
            return Ok(None);
        }
        Ok(party_resp.json().ok())
    }

    pub fn fetch_my_competitive_updates(&self) -> Result<Option<Value>, RiotError> {
        let Some(puuid) = self.puuid.as_deref() else {
            return Ok(None);
        };
        let path = format!(
            "/mmr/v1/players/{puuid}/competitiveupdates?startIndex=0&endIndex=10&queue=competitive"
        );
        let resp = self.pd_get(&path)?;
        if resp.status().is_success() {
            return Ok(resp.json().ok());
        }
        Ok(None)
    }

    pub fn fetch_my_mmr_with_status(&self) -> Result<(Option<Value>, String), RiotError> {
        let Some(puuid) = self.puuid.as_deref() else {
            return Ok((None, "No PUUID".into()));
        };
        let resp = self.pd_get(&format!("/mmr/v1/players/{puuid}"))?;
        let code = resp.status().as_u16();
        if resp.status().is_success() {
            Ok((resp.json().ok(), format!("Riot MMR HTTP {code}")))
        } else {
            Ok((None, format!("Riot MMR HTTP {code}")))
        }
    }

    pub fn fetch_account_xp(&self) -> Result<Option<u32>, RiotError> {
        let Some(puuid) = self.puuid.as_deref() else {
            return Ok(None);
        };
        let resp = self.pd_get(&format!("/account-xp/v1/players/{puuid}"))?;
        if resp.status().is_success() {
            let js: Value = resp.json().unwrap_or(Value::Null);
            return Ok(parse_account_xp_level(&js));
        }
        Ok(None)
    }

    pub fn fetch_match_details(&self, match_id: &str) -> Result<Option<Value>, RiotError> {
        if match_id.is_empty() {
            return Ok(None);
        }
        let resp = self.pd_get(&format!("/match-details/v1/matches/{match_id}"))?;
        if resp.status().is_success() {
            return Ok(resp.json().ok());
        }
        Ok(None)
    }

    pub fn fetch_wallet(&self) -> Option<Value> {
        let puuid = self.puuid.as_deref()?;
        let resp = self.pd_get(&format!("/store/v1/wallet/{puuid}")).ok()?;
        if resp.status().is_success() {
            resp.json().ok()
        } else {
            None
        }
    }

    pub fn fetch_storefront(&self) -> Option<Value> {
        let puuid = self.puuid.as_deref()?;
        let resp = self
            .pd_post(&format!("/store/v3/storefront/{puuid}"), &json!({}))
            .ok()?;
        if resp.status().is_success() {
            resp.json().ok()
        } else {
            None
        }
    }

    pub fn dump_redacted_diagnostics(&self, active_season_id: Option<&str>) -> Result<PathBuf, String> {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dir = PathBuf::from(CAPTURE_DIR);
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("diag_{ts}.json"));

        let mut bundle = serde_json::Map::new();
        bundle.insert("timestamp_unix".into(), json!(ts));
        bundle.insert("region".into(), json!(self.region));
        bundle.insert("shard".into(), json!(self.shard));
        bundle.insert("active_season_id".into(), json!(active_season_id));

        if let Ok(r) = self.local_get("/chat/v4/presences") {
            let code = r.status().as_u16();
            let body = r.json::<Value>().unwrap_or(Value::Null);
            bundle.insert("presences".into(), json!({"status": code, "body": redact_json(&body)}));
        }
        if let Some(puuid) = self.puuid.as_deref() {
            for (key, is_glz, ep) in [
                ("pregame_player", true, format!("/pregame/v1/players/{puuid}")),
                ("coregame_player", true, format!("/core-game/v1/players/{puuid}")),
                ("mmr_me", false, format!("/mmr/v1/players/{puuid}")),
                ("account_xp_me", false, format!("/account-xp/v1/players/{puuid}")),
            ] {
                let res = if is_glz {
                    self.glz_get(&ep)
                } else {
                    self.pd_get(&ep)
                };
                match res {
                    Ok(r) => {
                        let code = r.status().as_u16();
                        let body = r.json::<Value>().unwrap_or(Value::Null);
                        bundle.insert(key.into(), json!({"status": code, "body": redact_json(&body)}));
                    }
                    Err(e) => {
                        bundle.insert(key.into(), json!({"error": e.to_string()}));
                    }
                }
            }
        }

        let pretty = serde_json::to_string_pretty(&Value::Object(bundle)).map_err(|e| e.to_string())?;
        fs::write(&path, pretty).map_err(|e| e.to_string())?;
        Ok(path)
    }
}

#[derive(Debug, Clone, Default)]
pub struct CloudHenrikAuth {
    pub api_url: String,
    pub bearer_token: String,
    pub device_id: String,
}

impl CloudHenrikAuth {
    pub fn has_cloud(&self) -> bool {
        !self.api_url.trim().is_empty() && !self.bearer_token.trim().is_empty()
    }

    pub fn is_enabled(&self) -> bool {
        self.has_cloud() || dev_henrik_key().is_some()
    }
}

pub fn dev_henrik_key() -> Option<String> {
    std::env::var("VALTRACK_DEV_HENRIK_KEY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| read_user_env_var("VALTRACK_DEV_HENRIK_KEY"))
}

const HENRIK_FAIL_RETRY_SECS: u64 = 15;

fn extract_host_port(url: &str) -> Option<(String, u16)> {
    let trimmed = url.trim();
    let (default_port, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (443u16, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (80u16, r)
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    if let Some((h, p_str)) = authority.rsplit_once(':')
        && !h.contains(']')
        && let Ok(p) = p_str.parse::<u16>()
    {
        return Some((h.to_string(), p));
    }
    Some((authority.to_string(), default_port))
}

fn resolve_ipv4_candidates(host: &str, port: u16, preferred: Option<SocketAddr>) -> Vec<SocketAddr> {
    let mut addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map(|it| it.filter(|a| a.is_ipv4()).collect())
        .unwrap_or_default();
    if let Some(pref) = preferred
        && pref.is_ipv4()
    {
        addrs.retain(|a| *a != pref);
        addrs.insert(0, pref);
    }
    addrs.truncate(4);
    addrs
}

pub struct HenrikFallback {
    default_client: Client,
    preferred_v4: Option<(String, SocketAddr, Client)>,
    mmr_cache: HashMap<String, (Instant, Option<ExtendedStats>)>,
    level_cache: HashMap<String, (Instant, Option<u32>)>,
    last_call: Option<Instant>,
    pub revoked_reason: Option<String>,
    pub last_status: String,
}

impl HenrikFallback {
    pub fn new() -> Self {
        Self {
            default_client: build_ipv4_client("valtrack-client/0.2", None, 4, 18),
            preferred_v4: None,
            mmr_cache: HashMap::new(),
            level_cache: HashMap::new(),
            last_call: None,
            revoked_reason: None,
            last_status: String::new(),
        }
    }

    pub fn invalidate(&mut self) {
        self.mmr_cache.clear();
        self.level_cache.clear();
    }

    pub fn cached_mmr(&self, puuid: &str) -> Option<ExtendedStats> {
        self.mmr_cache
            .get(puuid)
            .and_then(|(_, ext)| ext.clone())
    }

    pub fn needs_refresh(&self, puuid: &str) -> bool {
        let Some((ts, cached)) = self.mmr_cache.get(puuid) else {
            return true;
        };
        let ttl = Duration::from_secs(if cached.is_some() {
            MMR_TTL_SECS
        } else {
            HENRIK_FAIL_RETRY_SECS
        });
        ts.elapsed() >= ttl
    }

    pub fn preferred_addr(&self) -> Option<(String, SocketAddr)> {
        self.preferred_v4
            .as_ref()
            .map(|(h, addr, _)| (h.clone(), *addr))
    }

    pub fn set_preferred(&mut self, pref: Option<(String, SocketAddr)>) {
        let Some((host, addr)) = pref else {
            return;
        };
        if self
            .preferred_v4
            .as_ref()
            .is_some_and(|(h, a, _)| h == &host && *a == addr)
        {
            return;
        }
        let client = build_ipv4_client("valtrack-client/0.2", Some((&host, addr)), 4, 18);
        self.preferred_v4 = Some((host, addr, client));
    }

    pub fn record_mmr_result(
        &mut self,
        puuid: String,
        res: Option<ExtendedStats>,
        status: String,
        pref: Option<(String, SocketAddr)>,
    ) {
        self.mmr_cache.insert(puuid, (Instant::now(), res));
        if !status.is_empty() {
            self.last_status = status;
        }
        if pref.is_some() {
            self.set_preferred(pref);
        }
    }

    pub fn take_revoked_reason(&mut self) -> Option<String> {
        self.revoked_reason.take()
    }

    fn wait_polite(&mut self, cloud_mode: bool) {
        if let Some(prev) = self.last_call {
            let elapsed = prev.elapsed();
            let gap = Duration::from_millis(if cloud_mode { 120 } else { 2100 });
            if elapsed < gap {
                std::thread::sleep(gap - elapsed);
            }
        }
        self.last_call = Some(Instant::now());
    }

    fn send_with_ipv4_failover(
        &mut self,
        url: &str,
        bearer_token: Option<&str>,
        device_id: Option<&str>,
        direct_auth_key: Option<&str>,
        label: &str,
    ) -> Option<Value> {
        let host_port = extract_host_port(url);
        let candidates: Vec<(Option<SocketAddr>, Client)> = if let Some((ref host, port)) = host_port
        {
            let pref_addr = self
                .preferred_v4
                .as_ref()
                .filter(|(h, _, _)| h == host)
                .map(|(_, a, _)| *a);
            let addrs = resolve_ipv4_candidates(host, port, pref_addr);
            if addrs.is_empty() {
                vec![(None, self.default_client.clone())]
            } else {
                addrs
                    .into_iter()
                    .map(|addr| {
                        let c = if let Some((ph, pa, pc)) = &self.preferred_v4
                            && ph == host
                            && *pa == addr
                        {
                            pc.clone()
                        } else {
                            build_ipv4_client("valtrack-client/0.2", Some((host, addr)), 4, 18)
                        };
                        (Some(addr), c)
                    })
                    .collect()
            }
        } else {
            vec![(None, self.default_client.clone())]
        };

        for (addr_opt, client) in candidates {
            let mut req = client.get(url);
            if let Some(tok) = bearer_token {
                req = req.header(AUTHORIZATION, format!("Bearer {}", tok.trim()));
            } else if let Some(key) = direct_auth_key {
                req = req.header(AUTHORIZATION, key);
            }
            if let Some(dev) = device_id {
                req = req.header("X-ValTrack-Device", dev);
            }
            let resp = match req.send() {
                Ok(r) => r,
                Err(e) => {
                    self.last_status = format!("{label} Error: {e}");
                    continue;
                }
            };
            let code = resp.status().as_u16();
            if bearer_token.is_some() && (code == 401 || code == 403) {
                self.last_status = format!("{label} Revoked (HTTP {code})");
                self.revoked_reason = Some(format!(
                    "Cloud telemetry access revoked (HTTP {code}) — verify subscription & IP."
                ));
                return None;
            }
            if !resp.status().is_success() {
                self.last_status = format!("{label} HTTP {code}");
                if matches!(code, 400 | 401 | 403 | 404 | 429) {
                    return None;
                }
                continue;
            }
            match resp.json::<Value>() {
                Ok(js) => {
                    if let (Some((host, _)), Some(addr)) = (&host_port, addr_opt) {
                        self.preferred_v4 = Some((host.clone(), addr, client));
                    }
                    self.last_status = format!("{label} OK");
                    return Some(js);
                }
                Err(e) => {
                    self.last_status = format!("{label} JSON Error: {e}");
                    continue;
                }
            }
        }
        None
    }

    fn fetch_json(
        &mut self,
        auth: &CloudHenrikAuth,
        cloud_url: String,
        direct_url: String,
    ) -> Option<Value> {
        if auth.has_cloud() {
            self.wait_polite(true);
            return self.send_with_ipv4_failover(
                &cloud_url,
                Some(&auth.bearer_token),
                Some(&auth.device_id),
                None,
                "Cloud Henrik",
            );
        }

        if let Some(dev_key) = dev_henrik_key() {
            self.wait_polite(false);
            return self.send_with_ipv4_failover(
                &direct_url,
                None,
                None,
                Some(&dev_key),
                "Henrik Dev",
            );
        }
        self.last_status = "Henrik Unconfigured".to_string();
        None
    }

    pub fn fetch_mmr(
        &mut self,
        auth: &CloudHenrikAuth,
        region: &str,
        name: &str,
        tag: &str,
        puuid: &str,
        active_season_id: Option<&str>,
    ) -> Option<ExtendedStats> {
        if !auth.is_enabled() || name.is_empty() || tag.is_empty() {
            return None;
        }
        if let Some((ts, cached)) = self.mmr_cache.get(puuid) {
            let ttl = Duration::from_secs(if cached.is_some() {
                MMR_TTL_SECS
            } else {
                HENRIK_FAIL_RETRY_SECS
            });
            if ts.elapsed() < ttl {
                return cached.clone();
            }
        }
        let hreg = henrik_region(region);
        let en = percent_encode(name);
        let et = percent_encode(tag);
        let base = auth.api_url.trim().trim_end_matches('/');
        let cloud_url = format!("{base}/v1/henrik/mmr?region={hreg}&name={en}&tag={et}");
        let direct_url = format!("https://api.henrikdev.xyz/valorant/v3/mmr/{hreg}/pc/{en}/{et}");
        let res = self
            .fetch_json(auth, cloud_url, direct_url)
            .and_then(|js| parse_henrik_mmr_v3(&js, active_season_id));
        self.mmr_cache
            .insert(puuid.to_string(), (Instant::now(), res.clone()));
        res
    }

    pub fn fetch_account_level(
        &mut self,
        auth: &CloudHenrikAuth,
        name: &str,
        tag: &str,
        puuid: &str,
    ) -> Option<u32> {
        if !auth.is_enabled() || name.is_empty() || tag.is_empty() {
            return None;
        }
        if let Some((ts, cached)) = self.level_cache.get(puuid) {
            let ttl = Duration::from_secs(if cached.is_some() {
                MMR_TTL_SECS
            } else {
                HENRIK_FAIL_RETRY_SECS
            });
            if ts.elapsed() < ttl {
                return *cached;
            }
        }
        let en = percent_encode(name);
        let et = percent_encode(tag);
        let base = auth.api_url.trim().trim_end_matches('/');
        let cloud_url = format!("{base}/v1/henrik/account?name={en}&tag={et}");
        let direct_url = format!("https://api.henrikdev.xyz/valorant/v2/account/{en}/{et}");
        let res = self
            .fetch_json(auth, cloud_url, direct_url)
            .and_then(|js| parse_henrik_account_v2(&js));
        self.level_cache
            .insert(puuid.to_string(), (Instant::now(), res));
        res
    }
}

fn henrik_region(region: &str) -> &str {
    match region.to_ascii_lowercase().as_str() {
        "na" | "eu" | "ap" | "kr" | "latam" | "br" => match region.to_ascii_lowercase().as_str() {
            "latam" => "latam",
            "br" => "br",
            "eu" => "eu",
            "ap" => "ap",
            "kr" => "kr",
            _ => "na",
        },
        _ => "ap",
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub struct MatchContext {
    pub match_id: String,
    pub is_core_game: bool,
    pub names: HashMap<String, (String, String)>,
    pub parties: HashMap<String, String>,
    pub presences: PresenceBundle,
    pub name_attempts: u32,
    pub mmr_cache: HashMap<String, (Instant, Option<ExtendedStats>)>,
    pub henrik_levels: HashMap<String, u32>,
    pub loadouts: HashMap<String, Vec<EquippedWeapon>>,
    pub loadout_attempts: u32,
    pub last_mmr_status: String,
}

impl MatchContext {
    pub fn new(match_id: String, is_core_game: bool) -> Self {
        Self {
            match_id,
            is_core_game,
            names: HashMap::new(),
            parties: HashMap::new(),
            presences: PresenceBundle::default(),
            name_attempts: 0,
            mmr_cache: HashMap::new(),
            henrik_levels: HashMap::new(),
            loadouts: HashMap::new(),
            loadout_attempts: 0,
            last_mmr_status: "Pending".to_string(),
        }
    }

    pub fn carry_forward_for_core(&mut self, core_match_id: String) {
        self.match_id = core_match_id;
        self.is_core_game = true;
        self.name_attempts = 0;
        self.loadout_attempts = 0;
    }

    pub fn needs_identity_fetch(&self, players: &[Value]) -> bool {
        if self.name_attempts >= NAME_FETCH_ATTEMPTS {
            return false;
        }
        for p in players {
            let incog = p
                .get("PlayerIdentity")
                .and_then(|i| i.get("Incognito"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if incog {
                continue;
            }
            if let Some(subj) = p.get("Subject").and_then(Value::as_str)
                && !self.names.contains_key(subj)
            {
                return true;
            }
        }
        self.parties.is_empty()
    }

    pub fn fetch_identity(
        &mut self,
        riot: &RiotClient,
        players: &[Value],
        capture: bool,
    ) -> Result<(), RiotError> {
        self.name_attempts += 1;

        if let Ok(resp) = riot.local_get("/chat/v5/participants")
            && resp.status().is_success()
            && let Ok(js) = resp.json::<Value>()
        {
            if capture {
                save_capture(&self.match_id, "participants", &js);
            }
            self.names.extend(parse_participants(&js));
        }

        if let Ok(resp) = riot.local_get("/chat/v4/presences")
            && resp.status().is_success()
            && let Ok(js) = resp.json::<Value>()
        {
            if capture {
                save_capture(&self.match_id, "presences", &js);
            }
            let bundle = parse_presences_bundle(&js);
            for (k, v) in &bundle.names {
                self.names.entry(k.clone()).or_insert_with(|| v.clone());
            }
            self.parties.extend(bundle.parties.clone());
            self.presences.names.extend(bundle.names);
            self.presences.parties.extend(bundle.parties);
            self.presences.levels.extend(bundle.levels);
            self.presences.tiers.extend(bundle.tiers);
            self.presences.live_scores.extend(bundle.live_scores);
            self.presences
                .session_loop_states
                .extend(bundle.session_loop_states);
        }

        let missing: Vec<String> = players
            .iter()
            .filter_map(|p| {
                let incog = p
                    .get("PlayerIdentity")
                    .and_then(|i| i.get("Incognito"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if incog {
                    return None;
                }
                let subj = p.get("Subject").and_then(Value::as_str)?;
                (!self.names.contains_key(subj)).then(|| subj.to_string())
            })
            .collect();

        if !missing.is_empty() {
            let resolved = riot.pd_name_service(&missing)?;
            for (k, v) in resolved {
                self.names.entry(k).or_insert(v);
            }
        }
        Ok(())
    }

    pub fn fetch_extended(
        &mut self,
        riot: &RiotClient,
        puuids: &[String],
        match_season_id: Option<&str>,
        active_season_id: Option<&str>,
        capture: bool,
    ) -> Result<HashMap<String, ExtendedStats>, RiotError> {
        let now = Instant::now();
        let ttl = Duration::from_secs(MMR_TTL_SECS);
        let todo: Vec<String> = puuids
            .iter()
            .filter(|p| {
                self.mmr_cache
                    .get(*p)
                    .map(|(ts, _)| now.duration_since(*ts) > ttl)
                    .unwrap_or(true)
            })
            .cloned()
            .collect();

        if !todo.is_empty() {
            let match_id = &self.match_id;
            let results: Vec<(String, Result<(Option<ExtendedStats>, u16), RiotError>)> =
                std::thread::scope(|s| {
                    let handles: Vec<_> = todo
                        .iter()
                        .map(|puuid| {
                            s.spawn(move || {
                                let res = match riot.pd_get(&format!("/mmr/v1/players/{puuid}")) {
                                    Ok(resp) => {
                                        let code = resp.status().as_u16();
                                        if resp.status().is_success() {
                                            if let Ok(js) = resp.json::<Value>() {
                                                if capture {
                                                    let prefix: String =
                                                        puuid.chars().take(8).collect();
                                                    save_capture(
                                                        match_id,
                                                        &format!("mmr_{prefix}"),
                                                        &js,
                                                    );
                                                }
                                                let mut ext = summarize_mmr(
                                                    &js,
                                                    match_season_id,
                                                    active_season_id,
                                                );
                                                if ext
                                                    .as_ref()
                                                    .and_then(|e| e.rr)
                                                    .is_none()
                                                    && let Ok(cu_resp) = riot.pd_get(&format!(
                                                        "/mmr/v1/players/{puuid}/competitiveupdates?startIndex=0&endIndex=5&queue=competitive"
                                                    ))
                                                    && cu_resp.status().is_success()
                                                    && let Ok(cu_js) = cu_resp.json::<Value>()
                                                {
                                                    let matches_arr = cu_js.get("Matches").and_then(Value::as_array);
                                                    let streak = matches_arr.map(|arr| {
                                                        arr.iter()
                                                            .take_while(|m| {
                                                                m.get("RankedRatingEarned")
                                                                    .and_then(Value::as_i64)
                                                                    .unwrap_or(0)
                                                                    > 0
                                                            })
                                                            .count() as u32
                                                    });
                                                    if let Some(latest) = matches_arr.and_then(|a| a.first()) {
                                                        let rr = latest
                                                            .get("RankedRatingAfterUpdate")
                                                            .and_then(Value::as_i64)
                                                            .map(|v| v as i32);
                                                        let tier = latest
                                                            .get("TierAfterUpdate")
                                                            .and_then(Value::as_u64)
                                                            .unwrap_or(0)
                                                            as u32;
                                                        if let Some(ref mut e) = ext {
                                                            if e.current_tier.is_none() && tier >= 3 {
                                                                e.current_tier = Some(tier);
                                                            }
                                                            if e.rr.is_none() {
                                                                e.rr = rr;
                                                            }
                                                            if tier > e.peak_tier {
                                                                e.peak_tier = tier;
                                                                e.peak_name = rank_name(tier);
                                                            }
                                                            if e.win_streak.is_none() {
                                                                e.win_streak = streak.filter(|&s| s > 0);
                                                            }
                                                        } else if rr.is_some() || tier > 0 {
                                                            ext = Some(ExtendedStats {
                                                                current_tier: (tier >= 3).then_some(tier),
                                                                rr,
                                                                peak_tier: tier,
                                                                peak_name: rank_name(tier),
                                                                games: None,
                                                                wins: None,
                                                                win_rate: None,
                                                                leaderboard: None,
                                                                win_streak: streak.filter(|&s| s > 0),
                                                            });
                                                        }
                                                    }
                                                }
                                                Ok((ext, code))
                                            } else {
                                                Ok((None, code))
                                            }
                                        } else {
                                            Ok((None, code))
                                        }
                                    }
                                    Err(e @ (RiotError::AuthExpired(_) | RiotError::RateLimited(_))) => {
                                        Err(e)
                                    }
                                    Err(_) => Ok((None, 0)),
                                };
                                (puuid.clone(), res)
                            })
                        })
                        .collect();

                    handles
                        .into_iter()
                        .map(|h| h.join().expect("mmr fetch thread panicked"))
                        .collect()
                });

            let mut ok_count = 0usize;
            let mut last_err_code = 0u16;
            for (puuid, res) in results {
                match res {
                    Ok((ext, code)) => {
                        if code == 200 {
                            ok_count += 1;
                        } else if code != 0 {
                            last_err_code = code;
                        }
                        self.mmr_cache.insert(puuid, (now, ext));
                    }
                    Err(e) => return Err(e),
                }
            }
            self.last_mmr_status = if ok_count > 0 {
                format!("MMR OK ({ok_count}/{})", puuids.len())
            } else if last_err_code != 0 {
                format!("MMR HTTP {last_err_code}")
            } else {
                "MMR Unavailable".to_string()
            };
        }

        let mut out = HashMap::new();
        for p in puuids {
            if let Some((_, Some(ext))) = self.mmr_cache.get(p) {
                out.insert(p.clone(), ext.clone());
            }
        }
        Ok(out)
    }

    pub fn enrich_with_henrik(
        &mut self,
        henrik: &mut HenrikFallback,
        auth: &CloudHenrikAuth,
        region: &str,
        players: &[Value],
        active_season_id: Option<&str>,
    ) {
        if !auth.is_enabled() {
            return;
        }
        for p in players {
            let Some(subj) = p.get("Subject").and_then(Value::as_str) else {
                continue;
            };
            let ident = p.get("PlayerIdentity").unwrap_or(&Value::Null);
            let incog = ident
                .get("Incognito")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if incog {
                continue;
            }
            let Some((name, tag)) = self.names.get(subj).cloned() else {
                continue;
            };

            let raw_tier = p
                .get("CompetitiveTier")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;
            let cached_ext = self.mmr_cache.get(subj).and_then(|(_, e)| e.as_ref());
            let missing_rank = raw_tier < 3
                && cached_ext
                    .and_then(|e| e.current_tier)
                    .unwrap_or(0)
                    < 3;
            let missing_ext = cached_ext.is_none();
            let missing_details = cached_ext.is_some_and(|e| e.peak_tier == 0 || e.games.unwrap_or(0) == 0);

            if (missing_rank || missing_ext || missing_details)
                && let Some(h_ext) =
                    henrik.fetch_mmr(auth, region, &name, &tag, subj, active_season_id)
            {
                let merged = merge_extended_stats(cached_ext.cloned(), Some(h_ext));
                self.mmr_cache
                    .insert(subj.to_string(), (Instant::now(), merged));
                if !self.last_mmr_status.contains("Cloud") {
                    self.last_mmr_status = format!("{} + Cloud", self.last_mmr_status);
                }
            }

            let hide_lvl = ident
                .get("HideAccountLevel")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let raw_lvl = ident
                .get("AccountLevel")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32;
            if !hide_lvl
                && raw_lvl == 0
                && !self.presences.levels.contains_key(subj)
                && !self.henrik_levels.contains_key(subj)
                && let Some(lvl) = henrik.fetch_account_level(auth, &name, &tag, subj)
            {
                self.henrik_levels.insert(subj.to_string(), lvl);
            }
        }
    }

    pub fn needs_loadout_fetch(&self, target_puuids: &[String]) -> bool {
        if self.loadout_attempts >= LOADOUT_FETCH_ATTEMPTS {
            return false;
        }
        target_puuids.iter().any(|p| !self.loadouts.contains_key(p))
    }

    pub fn fetch_loadouts(
        &mut self,
        riot: &RiotClient,
        target_puuids: &[String],
        assets: &AssetIndex,
        capture: bool,
    ) -> Result<(), RiotError> {
        self.loadout_attempts += 1;
        let path = if self.is_core_game {
            format!("/core-game/v1/matches/{}/loadouts", self.match_id)
        } else {
            format!("/pregame/v1/matches/{}/loadouts", self.match_id)
        };
        let resp = match riot.glz_get(&path) {
            Ok(r) => r,
            Err(e @ (RiotError::AuthExpired(_) | RiotError::RateLimited(_))) => return Err(e),
            Err(_) => return Ok(()),
        };
        if !resp.status().is_success() {
            return Ok(());
        }
        let Ok(js) = resp.json::<Value>() else {
            return Ok(());
        };
        if capture {
            let tag = if self.is_core_game {
                "core_loadouts"
            } else {
                "pregame_loadouts"
            };
            save_capture(&self.match_id, tag, &js);
        }
        let allowed_set: HashSet<String> = target_puuids.iter().cloned().collect();
        let parsed = parse_loadouts(&js, &allowed_set, assets);
        self.loadouts.extend(parsed);
        Ok(())
    }
}

pub struct CareerCache {
    pub last_fetch: Option<Instant>,
    pub my_mmr: Option<Value>,
    pub last_my_mmr_status: String,
    pub my_account_xp_level: Option<u32>,
    pub comp_updates: Option<Value>,
    pub match_details: HashMap<String, Value>,
    pub party_js: Option<Value>,
    pub wallet_js: Option<Value>,
    pub store_js: Option<Value>,
    pub store_fetched_at: Option<Instant>,
    pub store_ttl_secs: u64,
    pub presences: PresenceBundle,
    pub names: HashMap<String, (String, String)>,
}

impl CareerCache {
    pub fn new() -> Self {
        Self {
            last_fetch: None,
            my_mmr: None,
            last_my_mmr_status: String::new(),
            my_account_xp_level: None,
            comp_updates: None,
            match_details: HashMap::new(),
            party_js: None,
            wallet_js: None,
            store_js: None,
            store_fetched_at: None,
            store_ttl_secs: 0,
            presences: PresenceBundle::default(),
            names: HashMap::new(),
        }
    }

    pub fn invalidate(&mut self) {
        self.last_fetch = None;
        self.store_fetched_at = None;
    }

    pub fn effective_store_remaining_secs(&self) -> Option<u64> {
        let fetched = self.store_fetched_at?;
        if self.store_ttl_secs == 0 {
            return None;
        }
        Some(self.store_ttl_secs.saturating_sub(fetched.elapsed().as_secs()))
    }

    pub fn refresh_if_needed(&mut self, riot: &RiotClient) -> Result<(), RiotError> {
        let should_fetch_heavy = self
            .last_fetch
            .map(|t| t.elapsed() > Duration::from_secs(CAREER_REFRESH_SECS))
            .unwrap_or(true);

        self.party_js = riot.fetch_my_party()?;
        if let Some(bundle) = riot.fetch_local_presences() {
            for (k, v) in &bundle.names {
                self.names.entry(k.clone()).or_insert_with(|| v.clone());
            }
            self.presences = bundle;
        }

        if should_fetch_heavy {
            let (mmr_val, mmr_diag) = riot.fetch_my_mmr_with_status()?;
            self.my_mmr = mmr_val;
            self.last_my_mmr_status = mmr_diag;
            if let Ok(xp) = riot.fetch_account_xp()
                && xp.is_some()
            {
                self.my_account_xp_level = xp;
            }
            self.comp_updates = riot.fetch_my_competitive_updates()?;

            if let Some(w) = riot.fetch_wallet() {
                self.wallet_js = Some(w);
            }
            let store_expired = self
                .store_fetched_at
                .map(|t| self.store_ttl_secs == 0 || t.elapsed().as_secs() >= self.store_ttl_secs)
                .unwrap_or(true);
            if (self.store_js.is_none() || store_expired)
                && let Some(s) = riot.fetch_storefront()
            {
                self.store_ttl_secs = s
                    .get("SkinsPanelLayout")
                    .and_then(|p| p.get("SingleItemOffersRemainingDurationInSeconds"))
                    .and_then(Value::as_u64)
                    .unwrap_or(3600);
                self.store_fetched_at = Some(Instant::now());
                self.store_js = Some(s);
            }

            // Enrich top 5 recent matches with agent, score, KDA, ACS, HS%, FB, and 10-player scoreboard.
            if let Some(matches) = self
                .comp_updates
                .as_ref()
                .and_then(|cu| cu.get("Matches"))
                .and_then(Value::as_array)
            {
                for m in matches.iter().take(5) {
                    if let Some(mid) = m.get("MatchID").and_then(Value::as_str)
                        && !self.match_details.contains_key(mid)
                        && let Ok(Some(det)) = riot.fetch_match_details(mid)
                    {
                        self.match_details.insert(mid.to_string(), det);
                    }
                }
            }

            self.last_fetch = Some(Instant::now());
        }

        let mut need_names: Vec<String> = Vec::new();
        if let Some(puuid) = riot.puuid.as_ref()
            && !self.names.contains_key(puuid)
        {
            need_names.push(puuid.clone());
        }
        if let Some(pjs) = &self.party_js
            && let Some(members) = pjs.get("Members").and_then(Value::as_array)
        {
            for m in members {
                if let Some(sub) = m.get("Subject").and_then(Value::as_str)
                    && !self.names.contains_key(sub)
                    && !need_names.iter().any(|x| x == sub)
                {
                    need_names.push(sub.to_string());
                }
            }
        }
        if !need_names.is_empty() {
            let resolved = riot.pd_name_service(&need_names)?;
            self.names.extend(resolved);
        }
        Ok(())
    }
}

pub fn save_capture(match_id: &str, name: &str, obj: &Value) {
    let prefix: String = match_id.chars().take(8).collect();
    let dir = PathBuf::from(CAPTURE_DIR);
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(format!("{prefix}_{name}.json"));
    if let Ok(pretty) = serde_json::to_string_pretty(&redact_json(obj)) {
        let _ = fs::write(path, pretty);
    }
}
