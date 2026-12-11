use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

pub const CLIENT_PLATFORM: &str = "ew0KCSJwbGF0Zm9ybVR5cGUiOiAiUEMiLA0KCSJwbGF0Zm9ybU9TIjogIldpbmRvd3MiLA0KCSJwbGF0Zm9ybU9TVmVyc2lvbiI6ICIxMC4wLjE5MDQyLjEuMjU2LjY0Yml0IiwNCgkicGxhdGZvcm1DaGlwc2V0IjogIlVua25vd24iDQp9";

pub const POLL_IDLE_SECS: f64 = 5.0;
pub const POLL_MENU_SECS: f64 = 3.0;
pub const POLL_PREGAME_SECS: f64 = 2.0;
pub const POLL_TRANSITION_SECS: f64 = 1.5;
pub const POLL_INGAME_SECS: f64 = 10.0;
pub const POLL_INGAME_SCORE_SECS: f64 = 4.0;
pub const BACKOFF_MAX_SECS: f64 = 15.0;
pub const MMR_TTL_SECS: u64 = 600;
pub const NAME_FETCH_ATTEMPTS: u32 = 5;
pub const LOADOUT_FETCH_ATTEMPTS: u32 = 4;
pub const CAREER_REFRESH_SECS: u64 = 45;
pub const CAPTURE_DIR: &str = "captures";

pub const CURRENCY_VP: &str = "85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741";
pub const CURRENCY_RADIANITE: &str = "e59aa87c-4cbf-517a-5983-6e81511be9b7";
pub const CURRENCY_KINGDOM_CREDITS: &str = "85ca954a-41f2-ce94-9b45-8ca3dd39a00d";

pub const WEAPON_VANDAL: &str = "9c82e19d-4575-0200-1a81-3eacf00cf872";
pub const WEAPON_PHANTOM: &str = "ee8e8d15-496b-07ac-e5f6-8fae5d4c7b1a";
pub const WEAPON_OPERATOR: &str = "a03b24d3-4319-996d-0f8c-94bbfba1dfc7";
pub const WEAPON_MELEE: &str = "2f59173c-4bed-b6c3-2191-dea9b58be9c7";

pub const WEAPON_ORDER: &[&str] = &[
    WEAPON_VANDAL,
    WEAPON_PHANTOM,
    WEAPON_OPERATOR,
    WEAPON_MELEE,
    "e336c6b8-418d-9340-d77f-7a9e4cfe0702", // Sheriff
    "1baa85b4-4c70-1284-64bb-6481dfc3bb4e", // Ghost
    "29a0cfab-485b-f5d5-779a-b59f85e204a8", // Classic
    "410b2e0b-4ceb-1321-1727-20858f7f3477", // Bandit
    "44d4e95c-4157-0037-81b2-17841bf2e8e3", // Frenzy
    "42da8ccc-40d5-affc-beec-15aa47b42eda", // Shorty
    "462080d1-4035-2937-7c09-27aa2a5c27a7", // Spectre
    "f7e1b454-4ad4-1063-ec0a-159e56b58941", // Stinger
    "ae3de142-4d85-2547-dd26-4e90bed35cf7", // Bulldog
    "4ade7faa-4cf1-8376-95ef-39884480959b", // Guardian
    "8db0a1bf-4a50-832a-4566-faaaa6d250ca", // Warden
    "5f0aaf7a-4289-3998-d5ff-eb9a5cf7ef5c", // Outlaw
    "c4883e50-4494-202c-3ec3-6b8a9284f00b", // Marshal
    "ec845bf4-4f79-ddda-a3da-0db3774b2794", // Judge
    "910be174-449b-c412-ab22-d0873436b21b", // Bucky
    "55d8a0f4-4274-ca67-fe2c-06ab45efdf58", // Ares
    "63e6c2b6-4a8e-869c-3d4c-e38355226584", // Odin
];

pub const DIVISIONS: [&str; 8] = [
    "Iron",
    "Bronze",
    "Silver",
    "Gold",
    "Platinum",
    "Diamond",
    "Ascendant",
    "Immortal",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AppSettings {
    pub extended_stats: bool,
    pub loadouts_enabled: bool,
    pub swap_sides: bool,
    pub always_on_top: bool,
    pub capture_enabled: bool,
    pub low_fx: bool,
    pub minimize_to_tray: bool,
    pub auto_minimize_ingame: bool,
    pub auto_launch_valorant: bool,
    pub alerts_enabled: bool,
    pub sound_alerts: bool,
    pub license_api_url: String,
    pub auto_update_enabled: bool,
    pub update_repo: String,
    pub github_token: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            extended_stats: true,
            loadouts_enabled: true,
            swap_sides: false,
            always_on_top: false,
            capture_enabled: false,
            low_fx: false,
            minimize_to_tray: true,
            auto_minimize_ingame: false,
            auto_launch_valorant: false,
            alerts_enabled: true,
            sound_alerts: true,
            license_api_url: option_env!("VALTRACK_API_URL")
                .unwrap_or("")
                .to_string(),
            auto_update_enabled: true,
            update_repo: option_env!("VALTRACK_UPDATE_REPO")
                .unwrap_or("xgoat-tbh/valtrack")
                .to_string(),
            github_token: String::new(),
        }
    }
}

pub fn app_data_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("ValTrack");
    if !dir.exists() {
        let legacy = base.join("ValorantPregame");
        if legacy.is_dir() {
            let _ = fs::create_dir_all(&dir);
            for file in ["settings.json", "encounters.json"] {
                let src = legacy.join(file);
                let dst = dir.join(file);
                if src.is_file() && !dst.exists() {
                    let _ = fs::copy(src, dst);
                }
            }
        }
    }
    dir
}

pub fn load_settings() -> AppSettings {
    let path = app_data_dir().join("settings.json");
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
        Err(_) => AppSettings::default(),
    }
}

pub fn save_settings(settings: &AppSettings) {
    let dir = app_data_dir();
    let _ = fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(dir.join("settings.json"), json);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LockState {
    None,
    Selecting,
    Locked,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RankView {
    pub tier: u32,
    pub name: String,
    pub division: String,
    pub ranked: bool,
    pub leaderboard: Option<u32>,
    pub color_hex: Option<String>,
}

impl Default for RankView {
    fn default() -> Self {
        Self {
            tier: 0,
            name: "Unranked".to_string(),
            division: "Unranked".to_string(),
            ranked: false,
            leaderboard: None,
            color_hex: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExtendedStats {
    pub current_tier: Option<u32>,
    pub rr: Option<i32>,
    pub peak_tier: u32,
    pub peak_name: String,
    pub games: Option<u32>,
    pub wins: Option<u32>,
    pub win_rate: Option<u32>,
    pub leaderboard: Option<u32>,
    pub win_streak: Option<u32>,
}

impl Default for ExtendedStats {
    fn default() -> Self {
        Self {
            current_tier: None,
            rr: None,
            peak_tier: 0,
            peak_name: "Unranked".to_string(),
            games: None,
            wins: None,
            win_rate: None,
            leaderboard: None,
            win_streak: None,
        }
    }
}

impl ExtendedStats {
    /// Positive tier gap when peak rank exceeds visible current rank by at least 3 divisions.
    pub fn peak_gap(&self, current_tier: u32) -> Option<u32> {
        if current_tier > 0 && self.peak_tier >= current_tier.saturating_add(3) {
            Some(self.peak_tier - current_tier)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct EquippedWeapon {
    pub weapon_uuid: String,
    pub weapon_name: String,
    pub category: String,
    pub skin_name: String,
    pub short_skin_name: String,
    pub icon_url: Option<String>,
    pub is_default: bool,
    pub is_key_inline: bool,
    pub rarity_name: Option<String>,
    pub rarity_color_hex: Option<String>,
}

impl Default for EquippedWeapon {
    fn default() -> Self {
        Self {
            weapon_uuid: String::new(),
            weapon_name: String::new(),
            category: String::new(),
            skin_name: String::new(),
            short_skin_name: String::new(),
            icon_url: None,
            is_default: false,
            is_key_inline: false,
            rarity_name: None,
            rarity_color_hex: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ThreatBadge {
    pub code: String,
    pub label: String,
    pub tone: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct EncounterSummary {
    pub times_with: u32,
    pub wins_with: u32,
    pub times_against: u32,
    pub wins_against: u32,
    pub last_seen_unix: u64,
    pub last_agent: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CompSuggestion {
    pub agent_id: String,
    pub agent_name: String,
    pub role: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlayerRowView {
    pub puuid: String,
    pub is_me: bool,
    pub is_captain: bool,
    pub name: Option<String>,
    pub tag: Option<String>,
    pub name_hidden: bool,
    pub level: Option<u32>,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub agent_role: Option<String>,
    pub agent_role_icon_url: Option<String>,
    pub card_wide_url: Option<String>,
    pub card_small_url: Option<String>,
    pub player_title: Option<String>,
    pub lock_state: LockState,
    pub rank: RankView,
    pub party: Option<String>,
    pub extended: Option<ExtendedStats>,
    pub win_streak: Option<u32>,
    pub threats: Vec<ThreatBadge>,
    pub encounter: Option<EncounterSummary>,
    pub loadout: Vec<EquippedWeapon>,
}

impl Default for PlayerRowView {
    fn default() -> Self {
        Self {
            puuid: String::new(),
            is_me: false,
            is_captain: false,
            name: None,
            tag: None,
            name_hidden: false,
            level: None,
            agent_id: None,
            agent_name: None,
            agent_role: None,
            agent_role_icon_url: None,
            card_wide_url: None,
            card_small_url: None,
            player_title: None,
            lock_state: LockState::None,
            rank: RankView::default(),
            party: None,
            extended: None,
            win_streak: None,
            threats: Vec::new(),
            encounter: None,
            loadout: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PartyStack {
    pub letter: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct TeamCompSummary {
    pub duelists: u8,
    pub initiators: u8,
    pub controllers: u8,
    pub sentinels: u8,
    pub missing_warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TeamSummary {
    pub locked: usize,
    pub total: usize,
    pub ranked_count: usize,
    pub avg_tier: Option<f64>,
    pub avg_rank: Option<String>,
    pub stacks: Vec<PartyStack>,
    pub comp: TeamCompSummary,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LiveScoreInfo {
    pub ally_score: i32,
    pub enemy_score: i32,
    pub total_rounds: i32,
    pub halftime_swapped: bool,
    pub is_overtime: bool,
    pub half_label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GameModeKind {
    ShootingRange,
    Deathmatch,
    TeamSkirmish,
    TacticalBomb,
    CustomSetup,
}

impl Default for GameModeKind {
    fn default() -> Self {
        Self::TacticalBomb
    }
}

pub fn classify_mode_kind(
    queue_id: &str,
    mode_id: &str,
    provisioning: &str,
    map_id: &str,
) -> GameModeKind {
    let q = queue_id.to_ascii_lowercase();
    let m = mode_id.to_ascii_lowercase();
    let p = provisioning.to_ascii_lowercase();
    let mp = map_id.to_ascii_lowercase();
    if p.contains("shootingrange")
        || q == "range"
        || m.contains("shootingrange")
        || mp.contains("poveglia")
        || mp.contains("/range")
    {
        return GameModeKind::ShootingRange;
    }
    if q == "deathmatch" || m.contains("deathmatch") {
        return GameModeKind::Deathmatch;
    }
    if matches!(q.as_str(), "hurm" | "ggteam" | "snowball" | "onefa")
        || m.contains("hurm")
        || m.contains("ggteam")
        || m.contains("snowball")
        || m.contains("oneforall")
    {
        return GameModeKind::TeamSkirmish;
    }
    if p == "customgame" && !m.contains("bomb") && !m.contains("swiftplay") {
        return GameModeKind::CustomSetup;
    }
    GameModeKind::TacticalBomb
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MatchPhaseKind {
    Pregame,
    LiveMatch,
}

#[derive(Debug, Clone)]
pub struct MatchViewModel {
    pub phase_kind: MatchPhaseKind,
    pub mode_kind: GameModeKind,
    pub match_id: String,
    pub map_id: String,
    pub map_name: String,
    pub map_splash_url: Option<String>,
    pub queue_id: String,
    pub queue_name: String,
    pub is_ranked: bool,
    pub ally_team_id: Option<String>,
    pub enemy_team_id: Option<String>,
    pub ally_side_label: String,
    pub enemy_side_label: String,
    pub phase_state: String,
    pub seconds_left: Option<f64>,
    pub captured_at: Instant,
    pub server_pod_id: Option<String>,
    pub server_city: Option<String>,
    pub live_score: Option<LiveScoreInfo>,
    pub allies: Vec<PlayerRowView>,
    pub enemies: Vec<PlayerRowView>,
    pub ally_summary: TeamSummary,
    pub enemy_summary: TeamSummary,
    pub comp_suggestions: Vec<CompSuggestion>,
    pub is_demo: bool,
}

impl MatchViewModel {
    pub fn current_seconds_left(&self) -> Option<u64> {
        if self.phase_kind != MatchPhaseKind::Pregame {
            return None;
        }
        self.seconds_left.map(|secs| {
            let elapsed = if self.is_demo {
                0.0
            } else {
                self.captured_at.elapsed().as_secs_f64()
            };
            (secs - elapsed).max(0.0).ceil() as u64
        })
    }

    pub fn change_fingerprint(&self) -> String {
        serde_json::to_string(&(
            (
                self.phase_kind,
                self.mode_kind,
                &self.match_id,
                &self.map_id,
                &self.map_splash_url,
                &self.queue_id,
                &self.ally_team_id,
                &self.enemy_team_id,
                &self.ally_side_label,
                &self.enemy_side_label,
                &self.phase_state,
                &self.server_pod_id,
                &self.live_score,
            ),
            (
                &self.allies,
                &self.enemies,
                &self.ally_summary,
                &self.enemy_summary,
                &self.comp_suggestions,
                self.is_demo,
            ),
        ))
        .unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PartyMemberView {
    pub puuid: String,
    pub name: Option<String>,
    pub tag: Option<String>,
    pub level: Option<u32>,
    pub rank_tier: u32,
    pub rank_name: String,
    pub is_ready: bool,
    pub is_owner: bool,
    pub is_me: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PostMatchPlayerStat {
    pub puuid: String,
    pub is_me: bool,
    pub name: String,
    pub tag: String,
    pub team_id: String,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub rank_tier: u32,
    pub rank_name: String,
    pub rank_color_hex: Option<String>,
    pub acs: u32,
    pub kills: u32,
    pub deaths: u32,
    pub assists: u32,
    pub hs_pct: u32,
    pub first_bloods: u32,
    pub adr: u32,
    pub kast_pct: u32,
    pub multikills: u32,
    pub best_multikill: u8,
    pub clutches: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RoundDetailView {
    pub round_num: u32,
    pub ally_won: bool,
    pub result_code: String,
    pub plant_site: Option<String>,
    pub ally_buy_tier: String,
    pub enemy_buy_tier: String,
    pub ally_loadout_val: u32,
    pub enemy_loadout_val: u32,
    pub my_kills: u32,
    pub my_died: bool,
    pub my_weapon_name: Option<String>,
    pub my_weapon_icon_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct KillPinView {
    pub round_num: u32,
    pub killer_puuid: String,
    pub killer_name: String,
    pub killer_is_ally: bool,
    pub killer_is_me: bool,
    pub killer_agent_id: Option<String>,
    pub victim_puuid: String,
    pub victim_name: String,
    pub victim_is_ally: bool,
    pub victim_is_me: bool,
    pub killer_uv: Option<[f32; 2]>,
    pub victim_uv: [f32; 2],
    pub killer_callout: Option<String>,
    pub victim_callout: Option<String>,
    pub round_time_secs: Option<u32>,
    pub weapon_name: String,
    pub is_first_blood: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PostMatchScoreboard {
    pub ally_rounds: i32,
    pub enemy_rounds: i32,
    pub allies: Vec<PostMatchPlayerStat>,
    pub enemies: Vec<PostMatchPlayerStat>,
    pub rounds: Vec<RoundDetailView>,
    pub kill_pins: Vec<KillPinView>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct RecentMatchView {
    pub match_id: String,
    pub map_id: String,
    pub map_name: String,
    pub queue_name: String,
    pub agent_id: Option<String>,
    pub agent_name: Option<String>,
    pub tier_after: u32,
    pub rank_after: String,
    pub rr_after: i32,
    pub rr_delta: i32,
    pub perf_bonus: i32,
    pub movement: String,
    pub score_text: Option<String>,
    pub kda_text: Option<String>,
    pub kills: Option<u32>,
    pub deaths: Option<u32>,
    pub assists: Option<u32>,
    pub acs: Option<u32>,
    pub hs_pct: Option<u32>,
    pub won: Option<bool>,
    pub start_time_ms: u64,
    pub scoreboard: Option<PostMatchScoreboard>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CareerFormSummary {
    pub streak_count: u32,
    pub streak_is_win: bool,
    pub recent_wins: Vec<bool>,
    pub avg_kd: f32,
    pub avg_acs: u32,
    pub avg_hs_pct: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ServerPingView {
    pub pod_id: String,
    pub city: String,
    pub ping_ms: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DailyOfferView {
    pub offer_id: String,
    pub weapon_name: String,
    pub skin_name: String,
    pub skin_uuid: Option<String>,
    pub icon_url: Option<String>,
    pub vp_cost: u32,
    pub rarity_name: Option<String>,
    pub rarity_color_hex: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NightMarketOfferView {
    pub offer_id: String,
    pub weapon_name: String,
    pub skin_name: String,
    pub skin_uuid: Option<String>,
    pub icon_url: Option<String>,
    pub base_vp: u32,
    pub discount_pct: u32,
    pub discount_vp: u32,
    pub rarity_name: Option<String>,
    pub rarity_color_hex: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SessionSummaryView {
    pub matches: u32,
    pub wins: u32,
    pub losses: u32,
    pub net_rr: i32,
    pub avg_acs: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ClientPhase {
    NoClient,
    ClientReady,
    InGame,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BootProgress {
    pub progress: u8,
    pub step: String,
    pub message: String,
    pub ready: bool,
}

impl Default for BootProgress {
    fn default() -> Self {
        Self {
            progress: 25,
            step: "01/04".into(),
            message: "[01/04] MOUNTING LOCAL PROTOCOL & ASSETS...".into(),
            ready: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AgentMasteryView {
    pub agent_id: String,
    pub agent_name: String,
    pub games: u32,
    pub wins: u32,
    pub avg_acs: u32,
    pub avg_kd: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateStateView {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub checking: bool,
    pub installing: bool,
    pub download_url: Option<String>,
    pub status_text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum WorkerAlert {
    MatchFound {
        match_id: String,
        map_name: String,
        queue_name: String,
        side_label: String,
    },
    DodgeDetected {
        match_id: String,
        map_name: String,
        queue_name: String,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WalletBalanceView {
    pub vp: u32,
    pub vp_icon_url: Option<String>,
    pub radianite: u32,
    pub rp_icon_url: Option<String>,
    pub kingdom_credits: u32,
    pub kc_icon_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DodgeEvent {
    pub match_id: String,
    pub map_id: String,
    pub map_name: String,
    pub queue_name: String,
    pub side_label: String,
    pub locked_count: usize,
    pub total_count: usize,
    pub seconds_remaining: Option<u64>,
    pub detected_at_unix: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CareerHubView {
    pub my_puuid: String,
    pub my_name: Option<String>,
    pub my_tag: Option<String>,
    pub my_level: Option<u32>,
    pub my_card_wide_url: Option<String>,
    pub my_title: Option<String>,
    pub current_tier: u32,
    pub current_rank_name: String,
    pub current_rank_color_hex: Option<String>,
    pub current_rr: Option<i32>,
    pub peak_tier: u32,
    pub peak_rank_name: String,
    pub games: Option<u32>,
    pub wins: Option<u32>,
    pub win_rate: Option<u32>,
    pub leaderboard: Option<u32>,
    pub party_state: String,
    pub party_queue_name: String,
    pub party_members: Vec<PartyMemberView>,
    pub recent_matches: Vec<RecentMatchView>,
    pub form: Option<CareerFormSummary>,
    pub pings: Vec<ServerPingView>,
    pub wallet: Option<WalletBalanceView>,
    pub daily_store: Vec<DailyOfferView>,
    pub store_remaining_secs: Option<u64>,
    pub night_market: Vec<NightMarketOfferView>,
    pub night_market_remaining_secs: Option<u64>,
    pub session: Option<SessionSummaryView>,
    pub top_agents: Vec<AgentMasteryView>,
    pub last_dodge: Option<DodgeEvent>,
    pub dodge_history: Vec<DodgeEvent>,
}

#[derive(Debug, Clone)]
pub enum AppState {
    AuthRequired(String),
    Waiting(String),
    Menu(Box<CareerHubView>),
    Transitioning(String),
    Match(Box<MatchViewModel>),
    Error(String),
}

impl AppState {
    pub fn state_tag(&self) -> &'static str {
        match self {
            AppState::AuthRequired(_) => "AUTH_REQUIRED",
            AppState::Waiting(_) => "WAITING",
            AppState::Menu(_) => "MENU",
            AppState::Transitioning(_) => "TRANSITIONING",
            AppState::Match(m) => match m.phase_kind {
                MatchPhaseKind::Pregame => "PREGAME",
                MatchPhaseKind::LiveMatch => "LIVE_MATCH",
            },
            AppState::Error(_) => "ERROR",
        }
    }
}

pub fn rank_name(tier: u32) -> String {
    if tier == 27 {
        return "Radiant".to_string();
    }
    if (3..=26).contains(&tier) {
        let div = DIVISIONS[((tier - 3) / 3) as usize];
        let sub = (tier - 3) % 3 + 1;
        return format!("{div} {sub}");
    }
    "Unranked".to_string()
}

pub fn rank_division(tier: u32) -> &'static str {
    if tier == 27 {
        return "Radiant";
    }
    if (3..=26).contains(&tier) {
        return DIVISIONS[((tier - 3) / 3) as usize];
    }
    "Unranked"
}

pub fn region_to_shard(region: &str) -> Option<&'static str> {
    match region.to_ascii_lowercase().as_str() {
        "na" | "latam" | "br" => Some("na"),
        "eu" => Some("eu"),
        "ap" => Some("ap"),
        "kr" => Some("kr"),
        "pbe" => Some("pbe"),
        _ => None,
    }
}

pub fn side_label(team_id: Option<&str>, swap_sides: bool) -> &'static str {
    match team_id {
        Some("Blue") => {
            if swap_sides {
                "ATTACK"
            } else {
                "DEFENSE"
            }
        }
        Some("Red") => {
            if swap_sides {
                "DEFENSE"
            } else {
                "ATTACK"
            }
        }
        _ => "N/A",
    }
}

pub fn opposite_side_label(ally_side: &str) -> &'static str {
    match ally_side {
        "ATTACK" => "DEFENSE",
        "DEFENSE" => "ATTACK",
        _ => "N/A",
    }
}

pub fn resolve_map_fallback(map_id: &str) -> String {
    if map_id.is_empty() {
        return "Unknown".to_string();
    }
    match map_id {
        "/Game/Maps/Ascent/Ascent" => "Ascent".to_string(),
        "/Game/Maps/Bonsai/Bonsai" => "Split".to_string(),
        "/Game/Maps/Canyon/Canyon" => "Fracture".to_string(),
        "/Game/Maps/Duality/Duality" => "Bind".to_string(),
        "/Game/Maps/Foxtrot/Foxtrot" => "Breeze".to_string(),
        "/Game/Maps/Port/Port" => "Icebox".to_string(),
        "/Game/Maps/Triad/Triad" => "Haven".to_string(),
        "/Game/Maps/Pitt/Pitt" => "Pearl".to_string(),
        "/Game/Maps/Jam/Jam" => "Lotus".to_string(),
        "/Game/Maps/Juliett/Juliett" => "Sunset".to_string(),
        "/Game/Maps/Infinity/Infinity" => "Abyss".to_string(),
        "/Game/Maps/Rook/Rook" => "Corrode".to_string(),
        "/Game/Maps/Plummet/Plummet" => "Summit".to_string(),
        "/Game/Maps/Poveglia/Range" | "/Game/Maps/PovegliaV2/RangeV2" => "The Range".to_string(),
        _ => map_id
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("Unknown")
            .to_string(),
    }
}

pub fn resolve_queue(queue_id: &str) -> String {
    match queue_id {
        "competitive" => "Competitive".to_string(),
        "unrated" => "Unrated".to_string(),
        "swiftplay" => "Swiftplay".to_string(),
        "spikerush" => "Spike Rush".to_string(),
        "deathmatch" => "Deathmatch".to_string(),
        "ggteam" => "Escalation".to_string(),
        "onefa" => "Replication".to_string(),
        "hurm" => "Team Deathmatch".to_string(),
        "snowball" => "Snowball Fight".to_string(),
        "premier" => "Premier".to_string(),
        "range" => "The Range".to_string(),
        "" => "Custom".to_string(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                None => String::new(),
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
            }
        }
    }
}

pub fn resolve_mode_fallback(mode_id: &str) -> String {
    if mode_id.contains("ShootingRange") {
        "The Range".to_string()
    } else if mode_id.contains("Deathmatch") {
        "Deathmatch".to_string()
    } else if mode_id.contains("QuickBomb") {
        "Spike Rush".to_string()
    } else if mode_id.contains("Swiftplay") {
        "Swiftplay".to_string()
    } else if mode_id.contains("HURM") {
        "Team Deathmatch".to_string()
    } else if mode_id.contains("GGTeam") {
        "Escalation".to_string()
    } else if mode_id.contains("Snowball") {
        "Snowball Fight".to_string()
    } else if mode_id.contains("OneForAll") {
        "Replication".to_string()
    } else if mode_id.contains("Bomb") {
        "Standard".to_string()
    } else {
        "Match".to_string()
    }
}

pub fn fallback_agent_name(uuid_lower: &str) -> Option<&'static str> {
    match uuid_lower {
        "5f8d3a7f-467b-97f3-062c-13acf203c006" => Some("Breach"),
        "f94c3b30-42be-e959-889c-5aa313dba261" => Some("Raze"),
        "22697a3d-45bf-8dd7-4fec-84a9e28c69d7" => Some("Chamber"),
        "601dbbe7-43ce-be57-2a40-4abd24953621" => Some("KAY/O"),
        "6f2a04ca-43e0-be17-7f36-b3908627744d" => Some("Skye"),
        "117ed9e3-49f3-6512-3ccf-0cada7e3823b" => Some("Cypher"),
        "320b2a48-4d9b-a075-30f1-1f93a9b638fa" => Some("Sova"),
        "ded3520f-4264-bfed-162d-b080e2abccf9" => Some("Sova"),
        "7c8a4701-4de6-9355-b254-e09bc2a34b72" => Some("Miks"),
        "ddd5a15c-4fbe-42fa-3789-11a55ca5ee04" => Some("Hush"),
        "1e58de9c-4950-5125-93e9-a0aee9f98746" => Some("Killjoy"),
        "95b78ed7-4637-86d9-7e41-71ba8c293152" => Some("Harbor"),
        "707eab51-4836-f488-046a-cda6bf494859" => Some("Viper"),
        "eb93336a-449b-9c1b-0a54-a891f7921d69" => Some("Phoenix"),
        "41fb69c1-4189-7b37-f117-bcaf1e96f1bf" => Some("Astra"),
        "9f0d8ba9-4140-b941-57d3-a7ad57c6b417" => Some("Brimstone"),
        "0e38b510-41a8-5780-5e8f-568b2a4f2d6c" => Some("Iso"),
        "1dbf2edd-4729-0984-3115-daa5eed44993" => Some("Clove"),
        "bb2a4828-46eb-8cd1-e765-15848195d751" => Some("Neon"),
        "7f94d92c-4234-0a36-9646-3a87eb8b5c89" => Some("Yoru"),
        "569fdd95-4d10-43ab-ca70-79becc718b46" => Some("Sage"),
        "a3bfb853-43b2-7238-a4f1-ad90e9e46bcc" => Some("Reyna"),
        "8e253930-4c05-31dd-1b6c-968525494517" => Some("Omen"),
        "add6443a-41bd-e414-f6ad-e58d267f4e95" => Some("Jett"),
        "cc8b64c8-4b25-4ff9-6e7f-37b4da43d235" => Some("Deadlock"),
        "e370fa57-4757-3604-3648-499e1f642d3f" => Some("Gekko"),
        "dade69b4-4f5a-8528-247b-219e5a1facd6" => Some("Fade"),
        "efba5359-4016-a1e5-7626-b1ae76895940" => Some("Vyse"),
        "b444168c-4e35-8076-db47-ef9bf368f384" => Some("Tejo"),
        "df1cb487-4902-002e-5c17-d28e83e78588" => Some("Waylay"),
        "92eeef5d-43b5-1d4a-8d03-b3927a09034b" => Some("Veto"),
        _ => None,
    }
}

pub fn is_key_inline_weapon(uuid_lower: &str) -> bool {
    matches!(
        uuid_lower,
        WEAPON_VANDAL | WEAPON_PHANTOM | WEAPON_OPERATOR | WEAPON_MELEE
    )
}

#[cfg(test)]
pub fn parse_rgba_hex(hex: &str) -> Option<[u8; 4]> {
    let trimmed = hex.trim().trim_start_matches('#');
    if trimmed.len() == 8 {
        let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
        let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
        let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
        let a = u8::from_str_radix(&trimmed[6..8], 16).ok()?;
        Some([r, g, b, a])
    } else if trimmed.len() == 6 {
        let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
        let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
        let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
        Some([r, g, b, 255])
    } else {
        None
    }
}

pub fn weapon_sort_rank(uuid_lower: &str) -> usize {
    WEAPON_ORDER
        .iter()
        .position(|&w| w == uuid_lower)
        .unwrap_or(WEAPON_ORDER.len())
}

pub fn weapon_category(uuid_lower: &str) -> &'static str {
    match uuid_lower {
        "29a0cfab-485b-f5d5-779a-b59f85e204a8" // Classic
        | "42da8ccc-40d5-affc-beec-15aa47b42eda" // Shorty
        | "44d4e95c-4157-0037-81b2-17841bf2e8e3" // Frenzy
        | "1baa85b4-4c70-1284-64bb-6481dfc3bb4e" // Ghost
        | "e336c6b8-418d-9340-d77f-7a9e4cfe0702" // Sheriff
        | "410b2e0b-4ceb-1321-1727-20858f7f3477" // Bandit
        => "Sidearms",
        "f7e1b454-4ad4-1063-ec0a-159e56b58941" // Stinger
        | "462080d1-4035-2937-7c09-27aa2a5c27a7" // Spectre
        | "910be174-449b-c412-ab22-d0873436b21b" // Bucky
        | "ec845bf4-4f79-ddda-a3da-0db3774b2794" // Judge
        => "SMGs & Shotguns",
        "ae3de142-4d85-2547-dd26-4e90bed35cf7" // Bulldog
        | "4ade7faa-4cf1-8376-95ef-39884480959b" // Guardian
        | WEAPON_PHANTOM
        | WEAPON_VANDAL
        | "8db0a1bf-4a50-832a-4566-faaaa6d250ca" // Warden
        => "Rifles",
        "c4883e50-4494-202c-3ec3-6b8a9284f00b" // Marshal
        | "5f0aaf7a-4289-3998-d5ff-eb9a5cf7ef5c" // Outlaw
        | WEAPON_OPERATOR
        | "55d8a0f4-4274-ca67-fe2c-06ab45efdf58" // Ares
        | "63e6c2b6-4a8e-869c-3d4c-e38355226584" // Odin
        => "Snipers & Heavy",
        WEAPON_MELEE => "Melee",
        _ => "Other",
    }
}

pub fn default_weapon_icon_url(uuid_lower: &str) -> String {
    format!("https://media.valorant-api.com/weapons/{uuid_lower}/displayicon.png")
}
